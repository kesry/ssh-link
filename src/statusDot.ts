import type { HostConfig, SessionInfo } from "./types";

/**
 * Visual state of the host indicator in the hosts panel.
 *
 *  - `busy` 呼吸灯：该主机正在连接，或已经连接成功（有活动会话）
 *  - `""`   灰色：未连接 / 连接失败 / 已断开
 *
 * There is no separate "static green" state: as soon as a connection is
 * established the dot breathes, which is what "连接成功后显示呼吸灯" means.
 */
export type DotState = "" | "busy";

/** Does this session belong to the given host profile? */
function belongsTo(session: SessionInfo, host: HostConfig): boolean {
  if (session.hostId === host.id) return true;

  // Fallback: a session can carry a synthetic host id (quick connect from a URL)
  // while still pointing at the same endpoint as a saved host.
  if (host.kind === "serial" || host.kind === "adb") {
    const key = (host.adbSerial || host.serialPort || "").trim();
    return Boolean(key) && (session.host === key || session.name === host.name);
  }
  if (!host.host) return false;
  if (session.host !== host.host || session.port !== host.port) return false;
  return !host.username || session.user === host.username;
}

/** Aggregate indicator for a host that may own several sessions. */
export function hostDotState(sessions: SessionInfo[], host: HostConfig): DotState {
  const mine = sessions.filter((s) => belongsTo(s, host));
  if (mine.length === 0) return "";
  // Connecting counts as "in progress" too, so the dot never looks idle while
  // the handshake is running.
  if (mine.some((s) => s.status === "connected" || s.status === "connecting")) return "busy";
  return "";
}

/** Tooltip text for the indicator. */
export function hostDotLabel(sessions: SessionInfo[], host: HostConfig): string {
  const mine = sessions.filter((s) => belongsTo(s, host));
  if (mine.some((s) => s.status === "connected")) return "已连接";
  if (mine.some((s) => s.status === "connecting")) return "正在连接";
  if (mine.some((s) => s.status === "error")) return "连接失败";
  if (mine.length > 0) return "已断开";
  return "未连接";
}
