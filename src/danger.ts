/**
 * Shared dangerous-command gate for every path that can send a command
 * (command bar, batch sender, terminal Enter key).
 *
 * Rules always run; an AI model is consulted only when configured. Blocked
 * commands never reach the remote host, confirmable ones need an explicit yes.
 */
import { analyzeCommand } from "./aiGuard";
import { themedAlert, themedConfirm } from "./dialog";
import type { RiskLevel } from "./rules";

/** Screen one command; returns the verdict so callers can batch-check. */
export async function screenCommand(cmd: string): Promise<RiskLevel> {
  if (!cmd.trim()) return "safe";
  return (await analyzeCommand(cmd)).level;
}

export interface GuardOutcome {
  /** False when the caller must not send anything. */
  proceed: boolean;
  /** True when the user dismissed/cancelled, so callers can stay silent. */
  cancelled: boolean;
}

/** Screen a batch of commands, showing at most one dialog per problem. */
export async function guardCommands(cmds: string[]): Promise<GuardOutcome> {
  const list = cmds.filter((c) => c.trim() !== "");
  // Nothing to screen → nothing to block. Returning "cancelled" here made the
  // batch sender refuse to send after the first click (all lines were already
  // approved, so the pending list was empty).
  if (list.length === 0) return { proceed: true, cancelled: false };

  // Every command that needs a confirmation is listed in the dialog: approving
  // one line must not silently approve the others.
  const needsConfirm: { cmd: string; reason: string }[] = [];

  for (const cmd of list) {
    const risk = await analyzeCommand(cmd);
    if (risk.level === "safe") continue;
    if (risk.level === "block") {
      await themedAlert(
        "已拒绝执行",
        `命令：${cmd}\n\n${risk.reason}\n\n该命令可能摧毁系统或数据，已被安全策略拦截。`,
      );
      return { proceed: false, cancelled: true };
    }
    needsConfirm.push({ cmd, reason: risk.reason });
  }

  if (needsConfirm.length > 0) {
    const reasons = [...new Set(needsConfirm.map((c) => c.reason))].join("\n");
    const listed = needsConfirm.map((c) => `  ${c.cmd}`).join("\n");
    const ok = await themedConfirm(
      "危险命令确认",
      `命令：\n${listed}\n\n${reasons}\n\n确定要执行这 ${needsConfirm.length} 条命令吗？`,
    );
    if (!ok) return { proceed: false, cancelled: true };
  }
  return { proceed: true, cancelled: false };
}
