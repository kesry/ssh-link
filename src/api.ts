import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { HostConfig, SessionInfo, SessionStatus } from "./types";

export const api = {
  listHosts: () => invoke<HostConfig[]>("list_hosts"),
  saveHost: (host: HostConfig) => invoke<HostConfig>("save_host", { host }),
  deleteHost: (id: string) => invoke<boolean>("delete_host", { id }),
  importHosts: (json: string) => invoke<number>("import_hosts", { json }),
  exportHosts: () => invoke<string>("export_hosts"),
  sessionStart: (hostId: string, cols: number, rows: number) =>
    invoke<SessionInfo>("session_start", { hostId, cols, rows }),
  sessionWrite: (id: string, data: Uint8Array) =>
    invoke<boolean>("session_write", { id, data: Array.from(data) }),
  sessionResize: (id: string, cols: number, rows: number) =>
    invoke<boolean>("session_resize", { id, cols, rows }),
  sessionClose: (id: string) => invoke<void>("session_close", { id }),
  listSessions: () => invoke<SessionInfo[]>("list_sessions"),
};

export function onSessionData(cb: (id: string, b64: string) => void): Promise<UnlistenFn> {
  return listen<{ id: string; data: string }>("session:data", (e) =>
    cb(e.payload.id, e.payload.data),
  );
}

export function onSessionExit(cb: (id: string, code: number | null) => void): Promise<UnlistenFn> {
  return listen<{ id: string; code: number | null }>("session:exit", (e) =>
    cb(e.payload.id, e.payload.code),
  );
}

export function onSessionStatus(
  cb: (id: string, status: SessionStatus, message: string) => void,
): Promise<UnlistenFn> {
  return listen<{ id: string; status: SessionStatus; message: string }>(
    "session:status",
    (e) => cb(e.payload.id, e.payload.status, e.payload.message),
  );
}
