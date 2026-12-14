import type { SessionInfo } from "./types";

/**
 * Visual state of the host indicator in the hosts panel.
 *
 *  - `busy` 呼吸灯：该主机的终端正在连接，或正是当前打开的那一个（使用中）
 *  - `on`   绿灯常亮：连接正常，但该主机的终端没有被打开
 *  - `""`   灰色：未连接 / 连接失败 / 已断开
 */
export type DotState = "" | "on" | "busy";

/** Aggregate indicator for a host that may own several sessions. */
export function hostDotState(
  sessions: SessionInfo[],
  activeId: string | null,
  hostId: string,
): DotState {
  const mine = sessions.filter((s) => s.hostId === hostId);
  if (mine.length === 0) return "";
  // "In use" wins over merely connected.
  if (mine.some((s) => s.id === activeId && s.status === "connected")) return "busy";
  if (mine.some((s) => s.status === "connecting")) return "busy";
  if (mine.some((s) => s.status === "connected")) return "on";
  return "";
}
