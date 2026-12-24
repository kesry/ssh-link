/**
 * Client-side secret redaction.
 *
 * Anything we hand to a remote AI model passes through here first: passwords,
 * tokens, keys and private keys are masked so credentials do not leave the
 * machine. Mirror of `ssh_link_core::guard::redact` (crates/core/src/guard.rs).
 *
 * Best effort: it covers the common shapes (key/value pairs, connection
 * strings, password flags of common tools, well-known token formats), not
 * every possible way a secret can appear.
 */

const SECRET_KEYS = [
  "password",
  "passwd",
  "pwd",
  "pass",
  "secret",
  "token",
  "api_key",
  "apikey",
  "api-key",
  "access_key",
  "secret_key",
  "private_key",
  "passphrase",
  "credential",
  "authorization",
  "cookie",
];

const MASK = "***[已脱敏]";

/** Mask everything after the first `key=value` / `key: value` on the line. */
function maskAssignment(line: string, lower: string): string | null {
  let earliest = -1;
  for (const key of SECRET_KEYS) {
    let from = 0;
    for (;;) {
      const pos = lower.indexOf(key, from);
      if (pos < 0) break;
      const after = lower.slice(pos + key.length);
      const skipped = after.length - after.trimStart().length;
      const rest = after.slice(skipped);
      if (rest[0] === "=" || rest[0] === ":") {
        const value = rest.slice(1);
        const valueStart =
          pos + key.length + skipped + 1 + (value.length - value.trimStart().length);
        if (value.trim() !== "" && (earliest < 0 || pos < earliest)) earliest = valueStart;
      }
      from = pos + key.length;
    }
  }
  return earliest < 0 ? null : `${line.slice(0, earliest)}${MASK}`;
}

/** Mask passwords embedded in URLs: `postgres://user:<password>@host/db`. */
function maskUrlPasswords(line: string): string {
  let out = "";
  let copied = 0;
  let from = 0;
  for (;;) {
    const rel = line.indexOf("://", from);
    if (rel < 0) break;
    const authorityStart = rel + 3;
    const rest = line.slice(authorityStart);
    const stop = rest.search(/[\s/?#]/);
    const authorityEnd = stop < 0 ? line.length : authorityStart + stop;
    const authority = line.slice(authorityStart, authorityEnd);
    from = authorityEnd;
    const at = authority.lastIndexOf("@");
    const colon = at < 0 ? -1 : authority.slice(0, at).indexOf(":");
    if (at < 0 || colon < 0 || colon + 1 === at) continue;
    out += line.slice(copied, authorityStart + colon + 1) + MASK;
    copied = authorityStart + at;
  }
  return out + line.slice(copied);
}

interface Word {
  value: string;
  start: number;
}

function wordsOf(line: string): Word[] {
  const out: Word[] = [];
  for (const m of line.matchAll(/\S+/g)) out.push({ value: m[0], start: m.index });
  return out;
}

/** Range of a password passed as a command-line flag, if any. */
function passwordValueRange(line: string): [number, number] | null {
  const words = wordsOf(line);
  for (let idx = 0; idx < words.length; idx++) {
    const { value: word, start } = words[idx];
    const lower = word.toLowerCase();
    // `--password=…`, `--pass=…`, `-Ddb.password=…`
    const eq = lower.indexOf("=");
    if (eq >= 0) {
      const name = lower.slice(0, eq);
      if (name.startsWith("-") && lower.length - eq > 1 && SECRET_KEYS.some((k) => name.includes(k))) {
        return [start + eq + 1, start + word.length];
      }
    }
    // `curl -u user:pass` / `--user user:pass` / `--user=user:pass`
    if (lower === "-u" || lower === "--user" || lower.startsWith("--user=")) {
      let valueWord: Word;
      let skip: number;
      if (lower.startsWith("--user=")) {
        valueWord = words[idx];
        skip = "--user=".length;
      } else {
        const next = words[idx + 1];
        if (!next || next.value.startsWith("-")) continue;
        valueWord = next;
        skip = 0;
      }
      const colon = valueWord.value.indexOf(":", skip);
      if (colon >= 0 && colon + 1 < valueWord.value.length) {
        return [valueWord.start + colon + 1, valueWord.start + valueWord.value.length];
      }
    }
    // `sshpass -pX`, `mysql -pX`, `redis-cli -aX`; the tool name may be
    // separated from the flag by other flags.
    let tool: string | null = null;
    for (let p = idx - 1; p >= 0; p--) {
      const base = words[p].value.toLowerCase().split("/").pop() ?? "";
      if (!base.startsWith("-")) {
        tool = base;
        break;
      }
    }
    const flag =
      tool === "redis-cli"
        ? "-a"
        : ["sshpass", "mysql", "mysqldump", "mariadb", "mongosh", "mongo"].includes(tool ?? "")
          ? "-p"
          : null;
    if (!flag) continue;
    if (lower.startsWith(flag) && lower.length > flag.length) {
      return [start + flag.length, start + word.length];
    }
    const next = words[idx + 1];
    if (lower === flag && next && !next.value.startsWith("-") && next.value !== "") {
      return [next.start, next.start + next.value.length];
    }
  }
  return null;
}

function replaceRange(text: string, start: number, end: number): string {
  return text.slice(0, start) + MASK + text.slice(end);
}

/** Whether the line carries a token in a well-known shape anywhere. */
function hasTokenShape(lower: string): boolean {
  if (
    lower.includes("bearer ") ||
    lower.includes("ghp_") ||
    lower.includes("ssh-rsa aaaa") ||
    lower.includes("ssh-ed25519 aaaa")
  ) {
    return true;
  }
  // `AKIA` + 16 alphanumerics (upper case was lost, digits remain).
  for (const m of lower.matchAll(/akia[0-9a-z]{16}/g)) {
    if (/[0-9]/.test(m[0])) return true;
  }
  // OpenAI-style `sk-…`: a long run that mixes letters and digits, so that
  // ordinary words such as `task-1` or `risk-assessment` are left alone.
  let from = 0;
  for (;;) {
    const at = lower.indexOf("sk-", from);
    if (at < 0) break;
    const start = at + 3;
    const run = lower.slice(start).match(/^[a-z0-9_-]*/)?.[0] ?? "";
    const alnum = run.replace(/[^a-z0-9]/g, "");
    if (alnum.length >= 16 && /[0-9]/.test(alnum) && /[a-z]/.test(alnum)) return true;
    from = start;
  }
  return false;
}

/** Mask the hash field of a `/etc/shadow` line (`root:$6$…:…`). */
function maskShadowHash(line: string): string | null {
  const colon = line.indexOf(":");
  if (colon < 0) return null;
  const hash = line.slice(colon + 1);
  const m = /^\$([a-z0-9]+)\$/.exec(hash);
  if (!m) return null;
  const end = hash.indexOf(":");
  if (end < 0) return null;
  return replaceRange(line, colon + 1, colon + 1 + end);
}

function maskLine(line: string): string {
  const lower = line.toLowerCase();
  const assigned = maskAssignment(line, lower);
  if (assigned !== null) return assigned;

  let masked = maskUrlPasswords(line);
  const range = passwordValueRange(masked);
  if (range) masked = replaceRange(masked, range[0], range[1]);
  if (hasTokenShape(lower)) return "[已脱敏: 密钥/令牌]";
  const shadow = maskShadowHash(line);
  if (shadow !== null) return shadow;
  return masked;
}

export function redact(text: string): string {
  let inKeyBlock = false;
  const out: string[] = [];
  for (const line of text.split("\n")) {
    const lower = line.toLowerCase();
    // Private keys: drop the whole block.
    if (lower.includes("-----begin ") && lower.includes("private key")) {
      inKeyBlock = true;
      out.push("[已脱敏: 私钥内容]");
      continue;
    }
    if (inKeyBlock) {
      if (lower.includes("-----end ")) inKeyBlock = false;
      continue;
    }
    out.push(maskLine(line));
  }
  return out.join("\n");
}
