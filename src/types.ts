export type AuthMethod =
  | { type: "agent" }
  | { type: "password"; password: string }
  | { type: "privateKey"; keyPath: string; passphrase: string | null };

export interface HostConfig {
  id: string;
  name: string;
  group: string;
  host: string;
  port: number;
  username: string;
  auth: AuthMethod;
  terminal: string;
  keepaliveInterval: number;
  notes: string;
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
  netIface: string;
  rxRate: number;
  txRate: number;
  disks: DiskInfo[];
}

export function emptyHost(): HostConfig {
  return {
    id: "",
    name: "",
    group: "",
    host: "",
    port: 22,
    username: "",
    auth: { type: "agent" },
    terminal: "xterm-256color",
    keepaliveInterval: 30,
    notes: "",
  };
}
