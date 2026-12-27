import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AiConfig,
  AdbDevice,
  FileEntry,
  HostConfig,
  McpStatus,
  McpTokenIssued,
  Metrics,
  RecordingInfo,
  SessionInfo,
  SessionStatus,
  Settings,
  QuickConnect,
  TunnelInfo,
  TunnelSpec,
} from "./types";

export interface PasswordState {
  hasPassword: boolean;
  locked: boolean;
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  testConnection: (host: HostConfig) => invoke<string>("test_connection", { host }),
  /** Remove the known_hosts entries of host:port (user confirmed key change). */
  clearKnownHost: (host: string, port: number) =>
    invoke<number>("clear_known_host", { host, port }),

  listHosts: () => invoke<HostConfig[]>("list_hosts"),
  saveHost: (host: HostConfig) => invoke<HostConfig>("save_host", { host }),
  deleteHost: (id: string) => invoke<boolean>("delete_host", { id }),
  importHosts: (json: string) => invoke<number>("import_hosts", { json }),
  exportHosts: () => invoke<string>("export_hosts"),

  sessionStart: (hostId: string, cols: number, rows: number) =>
    invoke<SessionInfo>("session_start", { hostId, cols, rows }),
  sessionStartRaw: (host: HostConfig, cols: number, rows: number) =>
    invoke<SessionInfo>("session_start_raw", { host, cols, rows }),
  sessionWrite: (id: string, data: Uint8Array) =>
    invoke<boolean>("session_write", { id, data: Array.from(data) }),
  sessionResize: (id: string, cols: number, rows: number) =>
    invoke<boolean>("session_resize", { id, cols, rows }),
  sessionClose: (id: string) => invoke<void>("session_close", { id }),
  listSessions: () => invoke<SessionInfo[]>("list_sessions"),
  sessionHost: (id: string) => invoke<HostConfig | null>("session_host", { id }),

  sftpList: (id: string, path: string) => invoke<FileEntry[]>("sftp_list", { id, path }),
  sftpRead: (id: string, path: string) => invoke<string>("sftp_read", { id, path }),
  sftpWrite: (id: string, path: string, data: string) =>
    invoke<void>("sftp_write", { id, path, data }),
  /** Stream a remote file straight to a local path. */
  sftpDownload: (id: string, path: string, localPath: string) =>
    invoke<void>("sftp_download", { id, path, localPath }),
  /** Chunked upload: begin → chunk* → finish (or abort on failure). */
  sftpUploadBegin: (id: string, path: string) =>
    invoke<string>("sftp_upload_begin", { id, path }),
  sftpUploadChunk: (uploadId: string, data: string) =>
    invoke<void>("sftp_upload_chunk", { uploadId, data }),
  sftpUploadFinish: (uploadId: string) =>
    invoke<void>("sftp_upload_finish", { uploadId }),
  sftpUploadAbort: (uploadId: string) =>
    invoke<void>("sftp_upload_abort", { uploadId }),
  sftpDelete: (id: string, path: string, isDir: boolean) =>
    invoke<void>("sftp_delete", { id, path, isDir }),
  sftpRename: (id: string, from: string, to: string) =>
    invoke<void>("sftp_rename", { id, from, to }),
  sftpMkdir: (id: string, path: string) => invoke<void>("sftp_mkdir", { id, path }),
  sessionMetrics: (id: string) => invoke<Metrics>("session_metrics", { id }),
  listSerialPorts: () => invoke<string[]>("list_serial_ports"),
  appVersion: () => invoke<string>("app_version"),
  saveRecording: (content: string, name: string) =>
    invoke<string>("save_recording", { content, name }),
  listRecordings: () => invoke<RecordingInfo[]>("list_recordings"),
  readRecording: (path: string) => invoke<string>("read_recording", { path }),
  listAdbDevices: () => invoke<AdbDevice[]>("list_adb_devices"),
  /** 重启 ADB 设备：mode 为空 = 普通重启，或 recovery / bootloader。 */
  adbReboot: (serial: string, mode?: string) =>
    invoke<void>("adb_reboot", { serial, mode: mode ?? null }),

  deleteRecording: (path: string) => invoke<void>("delete_recording", { path }),

  mcpStatus: () => invoke<McpStatus>("mcp_status"),
  mcpAuthorize: (minutes: number, port?: number) =>
    invoke<McpTokenIssued>("mcp_authorize", { minutes, port }),
  mcpStart: (enabled?: boolean) => invoke<McpStatus>("mcp_start", { enabled }),
  mcpStop: () => invoke<McpStatus>("mcp_stop"),
  mcpRevoke: () => invoke<McpStatus>("mcp_revoke"),

  /** 安装 ssh-link 命令行（shim 脚本）。返回安装后的路径。 */
  cliInstall: () => invoke<string>("cli_install"),

  /** Open a http(s) URL in the system browser. */
  openExternal: (url: string) => invoke<void>("open_external_url", { url }),

  quickRequest: () => invoke<QuickConnect | null>("quick_request"),
  quickConnect: (req: QuickConnect) => invoke<SessionInfo>("quick_connect", { req }),

  tunnelList: (sessionId?: string) => invoke<TunnelInfo[]>("tunnel_list", { sessionId }),
  tunnelStart: (sessionId: string, spec: TunnelSpec) =>
    invoke<TunnelInfo>("tunnel_start", { sessionId, spec }),
  tunnelStop: (id: string) => invoke<boolean>("tunnel_stop", { id }),

  passwordState: () => invoke<PasswordState>("password_state"),
  setPassword: (password: string) => invoke<void>("set_password", { password }),
  unlockHosts: (password: string) => invoke<boolean>("unlock_hosts", { password }),
  /** Forget the unlocked key: the master password is needed again. */
  lockHosts: () => invoke<void>("lock_hosts"),

  /** Encrypted local UI data (history, snippets, send pages); null if none. */
  getLocalData: () => invoke<string | null>("get_local_data"),
  saveLocalData: (data: string) => invoke<void>("save_local_data", { data }),

  /** AI screening model settings; the API key is stored encrypted on disk. */
  getAiConfig: () => invoke<AiConfig>("get_ai_config"),
  saveAiConfig: (config: AiConfig) => invoke<void>("save_ai_config", { config }),

  /** Answer the dialog raised for a risky command an AI client wants to run. */
  mcpAnswer: (id: string, approved: boolean) =>
    invoke<boolean>("mcp_answer", { id, approved }),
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

export function onSessionCwd(cb: (id: string, cwd: string) => void): Promise<UnlistenFn> {
  return listen<{ id: string; cwd: string }>("session:cwd", (e) =>
    cb(e.payload.id, e.payload.cwd),
  );
}

/** User-visible notices emitted while a session is being established. */
export function onSessionNotice(cb: (text: string) => void): Promise<UnlistenFn> {
  return listen<{ text: string }>("session:notice", (e) => cb(e.payload.text));
}

/** A command an AI client wants to run is waiting for the user's decision. */
export interface McpConfirmRequest {
  id: string;
  host: string;
  command: string;
  reason: string;
}

/** Fires when an AI client asks to run a command that needs the user's approval. */
export function onMcpConfirm(cb: (req: McpConfirmRequest) => void): Promise<UnlistenFn> {
  return listen<McpConfirmRequest>("mcp:confirm", (e) => cb(e.payload));
}

/** Push-based ADB device list (the core watches the adb server socket). */
export function onAdbDevices(cb: (devices: AdbDevice[]) => void): Promise<UnlistenFn> {
  return listen<AdbDevice[]>("adb:devices", (e) => cb(e.payload ?? []));
}

/** Fires when a USB / device change is detected (serial adapter, phone, …). */
export function onUsbChanged(cb: () => void): Promise<UnlistenFn> {
  return listen("usb:changed", () => cb());
}

/** Fires when an external page hands us a ssh:// URL while the app is running. */
export function onQuickConnect(cb: (req: QuickConnect) => void): Promise<UnlistenFn> {
  return listen<QuickConnect>("quick:connect", (e) => cb(e.payload));
}
