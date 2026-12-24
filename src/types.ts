export type AuthMethod =
  | { type: "agent" }
  | { type: "password"; password: string }
  | { type: "privateKey"; keyPath: string; passphrase: string | null };

export type ConnectionKind = "ssh" | "serial" | "adb";

export interface HostConfig {
  id: string;
  name: string;
  group: string;
  kind: ConnectionKind;
  host: string;
  port: number;
  username: string;
  auth: AuthMethod;
  terminal: string;
  keepaliveInterval: number;
  notes: string;
  serialPort: string;
  /** adb device serial (used when kind === "adb"). */
  adbSerial?: string;
  baudRate: number;
  dataBits: number;
  parity: string;
  stopBits: number;
}

export type SessionStatus = "connecting" | "connected" | "error" | "closed";

export interface SessionInfo {
  id: string;
  hostId: string;
  name: string;
  user: string;
  host: string;
  port: number;
  status: SessionStatus;
  message: string;
  /** Stable tab identity; survives disconnect/reconnect (id changes). */
  tabKey: string;
}

export interface FileEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modified: number;
  permissions: string;
}

export interface DiskInfo {
  mount: string;
  used: number;
  total: number;
  percent: number;
}

export interface NetIf {
  name: string;
  rxRate: number;
  txRate: number;
}

export interface ProcInfo {
  pid: number;
  name: string;
  cpu: number;
  mem: number;
}

export interface DiskPart {
  name: string;
  mountpoint: string | null;
  used: number;
  total: number;
  percent: number;
}

export interface PhysicalDisk {
  name: string;
  model: string;
  size: number;
  parts: DiskPart[];
}

export interface LsblkRow {
  name: string;
  size: number;
  mountpoint: string | null;
  depth: number;
}

/** One recorded session file (asciicast v2). */
export interface RecordingInfo {
  name: string;
  path: string;
  size: number;
  modified: number;
}

export interface Metrics {
  hostname: string;
  os: string;
  arch: string;
  kernel: string;
  uptime: number;
  cpuCount: number;
  cpuPercent: number;
  userPercent: number;
  sysPercent: number;
  iowaitPercent: number;
  memTotal: number;
  memUsed: number;
  memPercent: number;
  swapTotal: number;
  swapUsed: number;
  swapPercent: number;
  net: NetIf[];
  rxRate: number;
  txRate: number;
  processes: ProcInfo[];
  cwd: string;
  disks: DiskInfo[];
  disksTree: PhysicalDisk[];
  lsblk: LsblkRow[];
}

/** One device reported by `adb devices`. */
export interface AdbDevice {
  serial: string;
  state: string;
  model: string;
}

/** A connection request from an external page / URL (never persisted). */
export interface QuickConnect {
  /** `url`: came from a ssh:// link — the user is asked before connecting. */
  source?: "url" | "args";
  host: string;
  port: number;
  username: string;
  password?: string;
  title?: string;
  terminal: string;
}

/** SSH tunnel direction. */
export type TunnelKind = "local" | "dynamic";

/** What to start. */
export interface TunnelSpec {
  kind: TunnelKind;
  listenHost: string;
  listenPort: number;
  targetHost: string;
  targetPort: number;
}

/** A running tunnel. */
export interface TunnelInfo extends TunnelSpec {
  id: string;
  sessionId: string;
  activeConnections: number;
}

export interface Settings {
  dataDir: string | null;
  theme: string;
  fontFamily: string;
  fontSize: number;
  /** Terminal line height multiplier (100 = 1.0). */
  lineHeight: number;
  /** Terminal letter spacing in pixels. */
  letterSpacing: number;
  keepaliveInterval: number;
  mcpEnabled: boolean;
  mcpPort: number;
  mcpAuthorizedUntil: number;
  /** Optional AI screening model (see `aiGuard.ts`). */
  aiEnabled: boolean;
  aiEndpoint: string;
  aiModel: string;
  /** 是否写入诊断日志（数据目录下 adb.log）。 */
  logEnabled: boolean;
  /** 日志等级：off / error / info / debug。 */
  logLevel: string;
  /** 空闲多少分钟后重新锁上主密码，0 表示关闭。 */
  autoLockMinutes: number;
}

/** AI screening model settings (the API key is stored encrypted on disk). */
export interface AiConfig {
  enabled: boolean;
  endpoint: string;
  model: string;
  /** Left out when the stored key should stay as it is. */
  apiKey?: string;
}

/** MCP server state reported by the backend. */
export interface McpStatus {
  running: boolean;
  port: number;
  enabled: boolean;
  authorizedUntil: number;
  /** A token has been issued and is still valid. */
  hasToken: boolean;
}

/** Result of issuing a token; `token` is shown exactly once. */
export interface McpTokenIssued extends McpStatus {
  token: string;
}

export function emptyHost(): HostConfig {
  return {
    id: "",
    name: "",
    group: "",
    kind: "ssh",
    host: "",
    port: 22,
    username: "",
    auth: { type: "agent" },
    terminal: "xterm-256color",
    keepaliveInterval: 30,
    notes: "",
    serialPort: "",
    adbSerial: "",
    baudRate: 115200,
    dataBits: 8,
    parity: "none",
    stopBits: 1,
  };
}
