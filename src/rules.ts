/**
 * Rule-based dangerous-command detection.
 *
 * This is the always-on baseline: no network, no configuration. When an AI
 * model is configured in settings, `aiGuard` additionally asks the model and
 * keeps whichever verdict is stricter.
 */

export type RiskLevel = "safe" | "confirm" | "block";

export interface RiskResult {
  level: RiskLevel;
  reason: string;
  /** Which engine produced the final verdict. */
  source: "rule" | "ai";
}

const safe = (): RiskResult => ({ level: "safe", reason: "", source: "rule" });

/** Collapse whitespace so `rm  -rf   /` matches too. */
function normalize(cmd: string): string {
  return cmd.toLowerCase().split(/\s+/).filter(Boolean).join(" ");
}

function rmHitsRoot(cmd: string): boolean {
  const pos = cmd.indexOf("rm ");
  if (pos < 0) return false;
  const rest = cmd.slice(pos);
  const recursive =
    rest.includes("-rf") ||
    rest.includes("-fr") ||
    (rest.includes("-r") && rest.includes("-f")) ||
    (rest.includes("--recursive") && rest.includes("--force"));
  if (!recursive) return false;
  const targets = rest
    .split(/\s+/)
    .slice(1)
    .map((t) => t.replace(/^["']|["']$/g, ""));
  const critical = new Set([
    "/", "/*", "//", "/.", "/..",
    "/etc", "/etc/", "/usr", "/var", "/boot", "/home", "/root",
    "/opt", "/lib", "/bin",
  ]);
  return targets.some((t) => critical.has(t));
}

/** Classify a command with the built-in rules only. */
export function ruleAnalyze(raw: string): RiskResult {
  const cmd = normalize(raw);
  if (!cmd) return safe();

  const block = (reason: string): RiskResult => ({ level: "block", reason, source: "rule" });
  const confirm = (reason: string): RiskResult => ({ level: "confirm", reason, source: "rule" });

  if (rmHitsRoot(cmd)) {
    return block("命令会删除系统根目录或其关键子目录（rm -rf /），已拒绝执行");
  }
  if (cmd.includes(":(){:|:&};:")) return block("检测到 fork 炸弹，已拒绝执行");
  if (cmd.includes("mkfs")) return block("命令会格式化文件系统（mkfs），已拒绝执行");
  if (cmd.includes("wipefs")) return block("命令会擦除磁盘分区表（wipefs），已拒绝执行");
  if (
    cmd.includes("dd ") &&
    /of=\/dev\/(sd|nvme|vd|hd)/.test(cmd)
  ) {
    return block("命令会直接覆写磁盘设备（dd of=/dev/…），已拒绝执行");
  }
  if (/(^|\s)>\s*\/dev\/(sd|nvme|vd|hd)/.test(cmd)) {
    return block("命令会直接覆写磁盘设备，已拒绝执行");
  }

  if (cmd.includes("rm ") && (cmd.includes("-rf") || cmd.includes("-fr") || (cmd.includes("-r") && cmd.includes("-f")))) {
    return confirm("这是一个递归强制删除命令（rm -rf），删除后无法恢复");
  }
  if (/(^|\s|&&|;|\|)rm\s/.test(cmd)) {
    return confirm("包含删除文件的命令（rm），请确认目标无误");
  }
  if (cmd.includes("dd ")) return confirm("dd 会直接写入块设备/文件，操作不可撤销");
  if (/(^|\s|&&|;)(shutdown|reboot|poweroff|halt)(\s|$)/.test(cmd)) {
    return confirm("命令会关机或重启远程主机");
  }
  if (cmd.includes("chmod -r 777") || cmd.includes("chmod 777 -r")) {
    return confirm("命令会递归开放全部权限（chmod -R 777）");
  }
  if (cmd.includes("chown -r")) return confirm("命令会递归变更文件所有者（chown -R）");
  if (/(^|\s)>{1,2}\s*\/etc\//.test(cmd)) {
    return confirm("命令会覆盖系统配置目录（/etc）中的文件");
  }
  if (cmd.includes("truncate")) return confirm("truncate 会截断文件内容，数据将丢失");
  if (cmd.includes("fdisk") || cmd.includes("parted") || cmd.includes("sgdisk")) {
    return confirm("命令会修改磁盘分区表");
  }
  if (cmd.includes("docker system prune") || cmd.includes("docker volume rm")) {
    return confirm("命令会清理容器数据，可能不可恢复");
  }

  return safe();
}
