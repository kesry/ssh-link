/**
 * Rule-based dangerous-command detection.
 *
 * This is the always-on baseline: no network, no configuration. When an AI
 * model is configured in settings, `aiGuard` additionally asks the model and
 * keeps whichever verdict is stricter.
 *
 * Mirror of `ssh_link_core::guard::analyze_command` (crates/core/src/guard.rs);
 * the two rule sets must stay in sync. They are a safety net for commands the
 * user types or pastes, not a security boundary.
 */

export type RiskLevel = "safe" | "confirm" | "block";

export interface RiskResult {
  level: RiskLevel;
  reason: string;
  /** Which engine produced the final verdict. */
  source: "rule" | "ai";
}

const safe = (): RiskResult => ({ level: "safe", reason: "", source: "rule" });

/** Lowercase, drop quoting characters (so `"rm" -rf /` cannot hide a command),
 *  and collapse whitespace. */
function normalize(cmd: string): string {
  return cmd
    .toLowerCase()
    .replace(/["'\\]/g, "")
    .split(/\s+/)
    .filter(Boolean)
    .join(" ");
}

const SEPARATORS = new Set([";", "&", "|", "(", ")"]);

/** Split into words, keeping shell separators as words of their own so that
 *  `cmd1 /etc; cmd2` does not leak one command's targets into the other. */
function tokenize(cmd: string): string[] {
  const out: string[] = [];
  let current = "";
  const flush = () => {
    if (current) {
      out.push(current);
      current = "";
    }
  };
  for (const ch of cmd) {
    if (/\s/.test(ch)) flush();
    else if (SEPARATORS.has(ch)) {
      flush();
      out.push(ch);
    } else current += ch;
  }
  flush();
  return out;
}

const isSeparator = (word: string) => word.length === 1 && SEPARATORS.has(word);
const baseName = (word: string) => word.slice(word.lastIndexOf("/") + 1);

/** Commands that merely *mention* another command: the word after them is not
 *  an invocation (`man mkfs`, `echo reboot`, …). */
const MENTION_ONLY = new Set([
  "man",
  "whatis",
  "apropos",
  "echo",
  "printf",
  "ls",
  "cat",
  "which",
  "whereis",
  "type",
  "command",
]);

/** Commands that run another command: the word after their options is one too. */
const WRAPPERS = [
  "sudo", "doas", "env", "nohup", "time", "nice", "exec", "command", "builtin", "xargs",
  "chroot", "watch", "timeout", "setsid", "unshare", "nsenter",
];

function isInvocationAt(tokens: string[], i: number): boolean {
  const prev = tokens[i - 1];
  if (MENTION_ONLY.has(baseName(prev))) return false;
  // Inside `sudo -u www-data rm …` the command follows the wrapper's
  // options and their arguments, so any non-option word of the segment
  // counts as a possible command.
  let segment = i;
  while (segment > 0 && !isSeparator(tokens[segment - 1])) segment--;
  const wrapped = WRAPPERS.includes(baseName(tokens[segment]));
  return isSeparator(prev) || WRAPPERS.includes(baseName(prev)) || wrapped;
}

/** Positions of the command words whose name satisfies `predicate`. */
function invokedMatching(tokens: string[], predicate: (base: string) => boolean): number[] {
  const out: number[] = [];
  tokens.forEach((word, i) => {
    if (!isSeparator(word) && predicate(baseName(word)) && (i === 0 || isInvocationAt(tokens, i))) {
      out.push(i);
    }
  });
  return out;
}

const invocations = (tokens: string[], name: string) =>
  invokedMatching(tokens, (base) => base === name);

/** Whether `words` appear as consecutive words. */
function wordsInRow(tokens: string[], words: string[]): boolean {
  if (words.length === 0) return false;
  return tokens.some(
    (_, i) => i + words.length <= tokens.length && words.every((w, k) => tokens[i + k] === w),
  );
}

/** Index of the first operand (non-flag word) after `start`, or -1 when a
 *  separator ends the command first. `--` ends the flags. */
function firstOperand(tokens: string[], start: number): number {
  for (let i = start; i < tokens.length; i++) {
    const word = tokens[i];
    if (isSeparator(word)) return -1;
    if (word === "--") return i + 1;
    if (!word.startsWith("-")) return i;
  }
  return -1;
}

/** Whether the flags of the command at `start` include a recursive option. */
function flagsAreRecursive(tokens: string[], start: number): boolean {
  for (let i = start; i < tokens.length; i++) {
    const word = tokens[i];
    if (isSeparator(word) || word === "--") return false;
    if (!word.startsWith("-")) return false;
    if (word.startsWith("--")) {
      const long = word.slice(2);
      if (long === "recursive" || long.startsWith("recursive=")) return true;
    } else if (word.includes("r")) return true;
  }
  return false;
}

/** First path component of an absolute path (`/usr/local/bin` → `usr`). */
function firstComponent(path: string): string | null {
  const first = path.replace(/^\/+/, "").split("/")[0];
  return first ? first : null;
}

/** Trees whose removal breaks the system, however deep the path is. */
const SYSTEM_TREES = new Set([
  "etc", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "usr", "boot", "run",
]);
/** Virtual kernel file systems. */
const VIRTUAL_TREES = new Set(["dev", "proc", "sys"]);
/** Trees that are catastrophic only when removed at the top level: deleting a
 *  project folder below them is a normal (if risky) operation. */
const TOP_LEVEL_TREES = new Set(["home", "root", "var", "opt", "srv", "mnt"]);

type Damage = "system" | "data";

/** Classify one deletion target. */
function damageOf(target: string): Damage | null {
  const t = target.replace(/\/+$/, "");
  if (t === "" || t === "/*") return "system"; // "/", "//", "/*"
  if (["~", "$home", "${home}"].includes(t)) return "system";
  const first = firstComponent(t);
  if (!first) return null;
  if (SYSTEM_TREES.has(first) || VIRTUAL_TREES.has(first)) return "system";
  // `/home`, `/var` … with nothing (or only `*`) below them.
  const rest = t.replace(/^\/+/, "").slice(first.length);
  if (TOP_LEVEL_TREES.has(first) && (rest === "" || rest === "/*")) return "system";
  return "data";
}

/** Whether an `rm` in the command would recursively remove a system tree. */
function rmWipesSystem(tokens: string[]): boolean {
  return invocations(tokens, "rm").some((i) => {
    if (!flagsAreRecursive(tokens, i + 1)) return false;
    let j = firstOperand(tokens, i + 1);
    if (j < 0) return false;
    for (; j < tokens.length && !isSeparator(tokens[j]); j++) {
      if (damageOf(tokens[j]) === "system") return true;
    }
    return false;
  });
}

/** Whole disks and partitions (`/dev/sda`, `/dev/nvme0n1p1`, `/dev/mmcblk0`,
 *  `/dev/mapper/vg-root`) — never to be written or erased block-wise. Not
 *  `/dev/null`, `/dev/zero`, `/dev/stdout` … */
function isBlockDevice(word: string): boolean {
  if (!word.startsWith("/dev/")) return false;
  const rest = word.slice(5);
  if (rest.startsWith("disk/") || rest.startsWith("mapper/")) return true;
  const name = rest.slice(rest.lastIndexOf("/") + 1);
  // Device-name prefixes; the longer ones must be tried first.
  for (const prefix of ["mmcblk", "xvd", "nvme", "sd", "hd", "vd", "dm", "md"]) {
    if (!name.startsWith(prefix)) continue;
    const tail = name.slice(prefix.length);
    const letter = (c: string) => /[a-z]/.test(c);
    const digit = (c: string) => /[0-9]/.test(c);
    if (["sd", "hd", "vd", "xvd"].includes(prefix)) return tail.length > 0 && letter(tail[0]);
    if (prefix === "dm") return tail.length > 0 && (tail[0] === "-" || digit(tail[0]));
    return tail.length > 0 && digit(tail[0]);
  }
  return false;
}

/** Whether the words after `start` (up to a separator) name a block device. */
function operatesOnDevice(tokens: string[], start: number): boolean {
  for (let i = start; i < tokens.length && !isSeparator(tokens[i]); i++) {
    if (isBlockDevice(tokens[i])) return true;
  }
  return false;
}

/** Whether `dd` writes onto a block device (`of=/dev/sda`). */
function ddWritesDevice(tokens: string[]): boolean {
  return tokens.some((w) => w.startsWith("of=") && isBlockDevice(w.slice(3)));
}

/** Whether output is redirected onto a block device (`> /dev/sda`). */
function redirectWritesDevice(tokens: string[]): boolean {
  return tokens.some((w, i) => {
    if (!w.startsWith(">")) return false;
    // `>/dev/sda`: the target is glued to the redirect…
    const rest = w.replace(/^>+/, "");
    if (rest) return isBlockDevice(rest);
    // …or it is the next word: `> /dev/sda`.
    return i + 1 < tokens.length && isBlockDevice(tokens[i + 1]);
  });
}

/** Whether a `find … -delete` / `-exec rm` runs over `/` or a system tree. */
function findDeletesSystem(tokens: string[]): boolean {
  return invocations(tokens, "find").some((i) => {
    const root = firstOperand(tokens, i + 1);
    if (root < 0 || damageOf(tokens[root]) !== "system") return false;
    for (let j = root + 1; j < tokens.length && !isSeparator(tokens[j]); j++) {
      if (["-delete", "-exec", "-execdir"].includes(tokens[j])) return true;
    }
    return false;
  });
}

/** Commands that only ever destroy: formatting and erasing whole devices. */
const FORMAT_TOOLS = ["mkfs", "mke2fs", "mkswap", "wipefs", "blkdiscard"];

const isFormatTool = (base: string) =>
  FORMAT_TOOLS.some((t) => base === t || base.startsWith(`${t}.`));

/** `badblocks` only destroys when it runs a write test (`-w` / `-n`). */
function badblocksRunsWriteTest(tokens: string[]): boolean {
  return invocations(tokens, "badblocks").some((i) => {
    for (let j = i + 1; j < tokens.length; j++) {
      const w = tokens[j];
      if (isSeparator(w) || !w.startsWith("-")) break;
      if (w.includes("w") || w.includes("n")) return true;
    }
    return false;
  });
}

function shutsDown(tokens: string[]): boolean {
  if (["shutdown", "reboot", "poweroff", "halt", "telinit"].some((w) => invocations(tokens, w).length)) {
    return true;
  }
  return (
    wordsInRow(tokens, ["systemctl", "poweroff"]) ||
    wordsInRow(tokens, ["systemctl", "reboot"]) ||
    wordsInRow(tokens, ["systemctl", "halt"]) ||
    wordsInRow(tokens, ["init", "0"])
  );
}

/** Overwriting system configuration: `> /etc/passwd`, `echo x >> /etc/fstab`. */
function writesEtc(tokens: string[]): boolean {
  return tokens.some((w, i) => {
    const isRedirect = /^[>]+$/.test(w);
    return (
      (w.startsWith(">") && w.includes("/etc/")) ||
      (isRedirect && i + 1 < tokens.length && tokens[i + 1].startsWith("/etc/"))
    );
  });
}

/** How often an encoded payload may be decoded and re-analysed. */
const DECODE_DEPTH_LIMIT = 2;
const MAX_DECODED_CHARS = 4096;

const hasDecoder = (cmd: string) =>
  cmd.includes("base64 -d") ||
  cmd.includes("base64 --decode") ||
  cmd.includes("base64 -i") ||
  cmd.includes("openssl base64 -d") ||
  cmd.includes("openssl enc -base64 -d") ||
  cmd.includes("xxd -r");

function decodeBase64(word: string): string | null {
  if (!/^[A-Za-z0-9+/=_-]+$/.test(word)) return null;
  try {
    const normalized = word.replace(/-/g, "+").replace(/_/g, "/");
    const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, "=");
    const binary = atob(padded);
    const bytes = Uint8Array.from(binary, (c) => c.charCodeAt(0));
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    if (!text.trim()) return null;
    const printable = [...text].every(
      (c) => c === "\n" || c === "\r" || c === "\t" || c.charCodeAt(0) >= 32,
    );
    return printable ? text : null;
  } catch {
    return null;
  }
}

function decodeHex(word: string): string | null {
  if (word.length < 16 || word.length % 2 !== 0 || !/^[0-9a-f]+$/i.test(word)) return null;
  try {
    const bytes = new Uint8Array(word.length / 2);
    for (let i = 0; i < bytes.length; i++) {
      bytes[i] = parseInt(word.slice(i * 2, i * 2 + 2), 16);
    }
    const text = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
    if (!text.trim()) return null;
    const printable = [...text].every(
      (c) => c === "\n" || c === "\r" || c === "\t" || c.charCodeAt(0) >= 32,
    );
    return printable ? text : null;
  } catch {
    return null;
  }
}

/** Decode a payload that is itself encoded again (`base64` of `base64`). */
function decodeChain(text: string): string {
  let current = text;
  for (let i = 0; i < 2; i++) {
    const candidate = current.trim();
    if (
      !candidate ||
      candidate.length > MAX_DECODED_CHARS ||
      /\s/.test(candidate)
    ) {
      break;
    }
    const next = decodeBase64(candidate);
    if (next === null) break;
    current = next;
  }
  return current;
}

/** Strings in the command that look like payloads for the decoder it invokes. */
function decodedPayloads(cmd: string): string[] {
  const out: string[] = [];
  const allowHex = cmd.includes("xxd -r");
  for (const raw of cmd.split(/\s+/)) {
    const word = raw.replace(/^['"`;&|()<>]+|['"`;&|()<>]+$/g, "");
    if (word.length < 8 || word.length > MAX_DECODED_CHARS) continue;
    const decoded = decodeBase64(word) ?? (allowHex ? decodeHex(word) : null);
    if (decoded !== null) {
      const text = decodeChain(decoded);
      if (!out.includes(text)) out.push(text);
    }
  }
  return out;
}

const riskRank = (level: RiskLevel) => (level === "block" ? 2 : level === "confirm" ? 1 : 0);

/** Classify a command line with the built-in rules only. */
export function ruleAnalyze(raw: string): RiskResult {
  return ruleAnalyzeAtDepth(raw, 0);
}

function ruleAnalyzeAtDepth(raw: string, depth: number): RiskResult {
  const cmd = normalize(raw);
  if (!cmd) return safe();
  // Decoder detection uses the lowercased copy; the payload itself is
  // case-sensitive and must come from the original command.
  const original = raw;

  const block = (reason: string): RiskResult => ({ level: "block", reason, source: "rule" });
  const confirm = (reason: string): RiskResult => ({ level: "confirm", reason, source: "rule" });

  // `echo cm0gLXJmIC8= | base64 -d | bash`: decode the payload and classify
  // what the shell will actually run.
  if (depth < DECODE_DEPTH_LIMIT && hasDecoder(original.toLowerCase())) {
    for (const payload of decodedPayloads(original)) {
      const risk = ruleAnalyzeAtDepth(payload, depth + 1);
      if (riskRank(risk.level) > 0) {
        return {
          level: risk.level,
          reason: `命令会先解码再交给 shell 执行，解码后的内容有风险：${risk.reason}`,
          source: "rule",
        };
      }
    }
  }

  const tokens = tokenize(cmd);

  // --- absolutely refused --------------------------------------------------
  if (rmWipesSystem(tokens)) {
    return block("命令会删除系统目录、根目录或整个用户主目录（rm -r / …），已拒绝执行");
  }
  if (cmd.includes(":(){:|:&};:") || cmd.includes(":(){ :|:& };:")) {
    return block("检测到 fork 炸弹，已拒绝执行");
  }
  if (invokedMatching(tokens, isFormatTool).length || badblocksRunsWriteTest(tokens)) {
    return block("命令会格式化或擦除磁盘（mkfs / wipefs / blkdiscard …），已拒绝执行");
  }
  if (ddWritesDevice(tokens)) {
    return block("命令会直接覆写磁盘设备（dd of=/dev/…），已拒绝执行");
  }
  if (redirectWritesDevice(tokens)) {
    return block("命令会直接覆写磁盘设备（> /dev/…），已拒绝执行");
  }
  // `shred`, `blkdiscard`, `cp x /dev/sda`, `tee /dev/sda` on a real device.
  const touchesDevice =
    ["shred", "cp", "tee", "pv"].some((tool) =>
      invocations(tokens, tool).some((i) => operatesOnDevice(tokens, i + 1)),
    ) || invocations(tokens, "dd").some((i) => operatesOnDevice(tokens, i + 1));
  if (touchesDevice) {
    return block("命令会直接写入磁盘设备，已拒绝执行");
  }
  if (findDeletesSystem(tokens)) {
    return block("find -delete 会删除整个系统目录，已拒绝执行");
  }

  // --- needs explicit confirmation ----------------------------------------
  if (invocations(tokens, "rm").some((i) => flagsAreRecursive(tokens, i + 1))) {
    return confirm("这是一个递归删除命令（rm -r），删除后无法恢复");
  }
  if (invocations(tokens, "rm").length || wordsInRow(tokens, ["git", "rm"])) {
    return confirm("包含删除文件的命令（rm），请确认目标无误");
  }
  if (invocations(tokens, "dd").length) {
    return confirm("dd 会直接写入块设备/文件，操作不可撤销");
  }
  if (shutsDown(tokens)) {
    return confirm("命令会关机或重启远程主机");
  }
  const worldWritable = tokens.some((w) => ["777", "000", "a+rwx", "a+rwxs"].includes(w));
  if (
    invocations(tokens, "chmod").some(
      (i) => flagsAreRecursive(tokens, i + 1) && worldWritable,
    )
  ) {
    return confirm("命令会递归开放全部权限（chmod -R 777）");
  }
  if (invocations(tokens, "chown").some((i) => flagsAreRecursive(tokens, i + 1))) {
    return confirm("命令会递归变更文件所有者（chown -R）");
  }
  if (writesEtc(tokens)) {
    return confirm("命令会覆盖系统配置目录（/etc）中的文件");
  }
  if (invokedMatching(tokens, (b) => b === "shred" || b === "blkdiscard").length) {
    return confirm("shred / blkdiscard 会不可恢复地擦除数据");
  }
  if (invocations(tokens, "truncate").length) {
    return confirm("truncate 会截断文件内容，数据将丢失");
  }
  if (["fdisk", "parted", "sgdisk"].some((t) => invocations(tokens, t).length)) {
    return confirm("命令会修改磁盘分区表");
  }
  if (
    wordsInRow(tokens, ["docker", "system", "prune"]) ||
    wordsInRow(tokens, ["docker", "volume", "rm"])
  ) {
    return confirm("命令会清理容器数据，可能不可恢复");
  }
  if (wordsInRow(tokens, ["crontab", "-r"])) {
    return confirm("crontab -r 会删除当前用户的全部定时任务");
  }
  if (invocations(tokens, "git").length) {
    const riskyGit = [
      ["reset", "--hard"],
      ["clean", "-f"],
      ["clean", "-fd"],
      ["clean", "-df"],
      ["push", "--force"],
      ["push", "-f"],
      ["checkout", "--", "."],
    ];
    if (riskyGit.some((w) => wordsInRow(tokens, w))) {
      return confirm("该 git 操作会丢弃未提交的改动或改写远端历史");
    }
  }
  if (
    invocations(tokens, "mv").some((i) => {
      const op = firstOperand(tokens, i + 1);
      return op >= 0 && damageOf(tokens[op]) === "system";
    })
  ) {
    return confirm("命令会移动系统根目录或关键目录");
  }

  return safe();
}
