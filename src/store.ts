import { create } from "zustand";
import { api } from "./api";
import {
  cachedLocalData,
  ensureLocalData,
  flushLocalData,
  resetLocalData,
  updateLocalData,
  type SendPageData,
} from "./localData";
import { emptyHost } from "./types";
import type {
  AdbDevice,
  FileEntry,
  HostConfig,
  Metrics,
  QuickConnect,
  SessionInfo,
  SessionStatus,
  Settings,
} from "./types";

export type Theme = "dark" | "light";

export type SettingsTab = "storage" | "general" | "host" | "ai" | "about";

/** Prevents overlapping metrics polls from stacking up on a slow connection. */
let metricsRequestInFlight = false;
/** Session ids for which the host-key prompt is already open. */
const hostKeyPrompts = new Set<string>();

export interface TransferState {
  active: boolean;
  label: string;
  done: number;
  total: number;
  /** Optional extra text, e.g. "12 MB / 400 MB". */
  detail?: string;
}

interface ConnectionForm {
  host: string;
  port: number;
  user: string;
  password: string;
}

interface HostDialogState {
  open: boolean;
  host?: HostConfig;
  /** Preset group (used by the group "+" button). */
  presetGroup?: string;
  /** Preset connection kind (used by the serial-group "+" button). */
  presetKind?: "ssh" | "serial" | "adb";
}

/** Theme-aware modal payload; ask() resolves with user's answer. */
export interface ModalRequest {
  kind: "prompt" | "confirm" | "alert" | "busy";
  title: string;
  message?: string;
  label?: string;
  defaultValue?: string;
}

/** One saved quick command. */
export interface Snippet {
  id: string;
  name: string;
  command: string;
}

/** One recorded terminal event (asciicast v2). */
export interface RecEvent {
  /** Seconds since recording start. */
  time: number;
  /** "i" = user input, "o" = terminal output. */
  type: "i" | "o";
  /** For "i" plain text; for "o" base64 of raw bytes. */
  data: string;
}

interface AppState {
  hosts: HostConfig[];
  sessions: SessionInfo[];
  activeId: string | null;
  ready: boolean;

  settings: Settings;
  settingsOpen: boolean;
  settingsTab: SettingsTab;

  dirCache: Record<string, FileEntry[]>;
  expanded: Record<string, boolean>;
  currentPath: string;
  loadingDir: boolean;
  /** Last shell-reported cwd; only changes tu terminal `cd` syncs the browser. */
  shellCwd: string;

  metrics: Metrics | null;
  latencyMs: number;
  transfer: TransferState | null;
  connection: ConnectionForm;
  hostDialog: HostDialogState;

  theme: Theme;
  /** Global accent color (hex). Applied to CSS variables + persisted. */
  accent: string;
  leftWidth: number;
  rightWidth: number;
  hostsHeight: number;
  sendHeight: number;
  notices: string[];
  seenPorts: string[];
  /**
   * Devices discovered from the live USB state (serial ports + adb devices).
   * They are NEVER written to the hosts file — they exist only while attached.
   */
  detectedHosts: HostConfig[];

  /** Bumped whenever a page is appended out-of-band (e.g. from a paste). */
  sendPagesVersion: number;
  /** Append a page to the bottom send panel. */
  addSendPage: (name: string, content: string) => void;

  /** Command history (most recent first). */
  history: string[];
  /** Saved quick commands ("快捷"). */
  snippets: Snippet[];
  /** Bumped when history / snippets are loaded or cleared (see localData.ts). */
  localDataVersion: number;

  /** Current themed modal (prompt/confirm/alert). */
  modal: ModalRequest | null;

  /** 录屏状态 (asciicast v2 events). */
  recording: {
    active: boolean;
    startedAt: number;
    events: RecEvent[];
  };

  init: () => Promise<void>;
  refreshHosts: () => Promise<void>;
  upsertHost: (host: HostConfig) => Promise<void>;
  removeHost: (id: string) => Promise<void>;
  importHosts: (json: string) => Promise<void>;
  exportHosts: () => Promise<string>;
  testHost: (host: HostConfig) => Promise<string>;

  connectHost: (hostId: string) => Promise<void>;
  connectForm: () => Promise<void>;
  saveForm: () => Promise<void>;
  closeSession: (id: string) => Promise<void>;
  setActive: (id: string | null) => void;
  updateSessionStatus: (id: string, status: SessionStatus, message: string) => void;
  /** After a host-key mismatch, offer to forget the old key and reconnect. */
  offerHostKeyReset: (id: string, message: string) => Promise<void>;
  removeSession: (id: string) => void;
  /** Close the backend session but keep the tab (shows as disconnected). */
  disconnectSession: (id: string) => Promise<void>;
  /** Reconnect a disconnected tab in place (keeps the terminal buffer). */
  reconnectSession: (id: string) => Promise<void>;

  loadDir: (path: string) => Promise<void>;
  toggleExpand: (path: string) => Promise<void>;
  navigate: (path: string) => Promise<void>;
  refreshDir: () => Promise<void>;
  deleteEntry: (entry: FileEntry) => Promise<void>;
  renameEntry: (entry: FileEntry, newName: string) => Promise<void>;
  mkdir: (name: string) => Promise<void>;

  refreshMetrics: () => Promise<void>;
  setTransfer: (t: TransferState | null) => void;
  setConnection: (patch: Partial<ConnectionForm>) => void;
  syncConnectionFromActive: () => Promise<void>;

  loadSettings: () => Promise<void>;
  saveSettings: (s: Settings) => Promise<void>;
  openSettings: (tab?: SettingsTab) => void;
  closeSettings: () => void;

  setTheme: (theme: Theme) => void;
  toggleTheme: () => void;
  setAccent: (color: string) => void;
  addHistory: (cmd: string) => void;
  clearHistory: () => void;
  saveSnippet: (snippet: Snippet) => void;
  removeSnippet: (id: string) => void;
  setLeftWidth: (w: number) => void;
  setRightWidth: (w: number) => void;
  setHostsHeight: (h: number) => void;
  setSendHeight: (h: number) => void;

  openHostDialog: (host?: HostConfig, preset?: { group?: string; kind?: "ssh" | "serial" | "adb" }) => void;
  closeHostDialog: () => void;
  moveHostToGroup: (hostId: string, group: string) => Promise<void>;
  createGroup: (name: string) => Promise<void>;
  scanSerialPorts: () => Promise<void>;
  /** Append a timestamped notification (shown in the bell dropdown). */
  pushNotice: (text: string) => void;
  /** Reload hosts from disk and rescan serial + ADB devices. */
  reloadHosts: () => Promise<void>;
  /** Delete device entries that earlier versions auto-saved to the hosts file. */
  pruneAutoSavedHosts: () => Promise<void>;
  /** Detect adb devices once (used on startup). */
  scanAdbDevices: () => Promise<void>;
  /** Apply a pushed device list from the backend watcher. */
  applyAdbDevices: (devices: AdbDevice[]) => Promise<void>;
  clearNotices: () => void;

  /** Show a themed modal; resolves with the user's answer. */
  ask: (req: ModalRequest) => Promise<string | boolean | null>;
  answerModal: (value: string | boolean | null) => void;
  /**
   * Ask before acting on a connection request that arrived through a link.
   * Resolves `true` straight away for requests typed on the command line.
   */
  confirmExternalRequest: (req: QuickConnect) => Promise<boolean>;
  /** Show a non-interactive "working…" modal. */
  showBusy: (title: string, message: string) => void;
  hideBusy: () => void;

  /** 录屏控制。 */
  startRecording: () => void;
  stopRecording: () => void;
  recordOutput: (b64: string) => void;
  saveRecording: () => Promise<string | null>;

  /** 主密码锁：null 表示已解锁/无需密码。 */
  lock: { kind: "unlock" } | { kind: "setup" } | null;
  /** A master password protects the saved hosts. */
  hasMasterPassword: boolean;
  unlock: (password: string) => Promise<boolean>;
  setMasterPassword: (password: string) => Promise<void>;
  /** Forget the unlocked key and show the lock screen again. */
  lockHosts: () => Promise<void>;

  /** 全局唯一的打开菜单标识（同一时刻只允许一个右键菜单/弹层）。 */
  activeMenu: string | null;
  setActiveMenu: (id: string | null) => void;

  /**
   * Quick-connect profiles keyed by their synthetic host id. They exist only in
   * memory: a URL-launched terminal is never written to the hosts file.
   */
  quickHosts: Record<string, QuickConnect>;
  /** Open an ephemeral terminal from an external request. */
  quickConnect: (req: QuickConnect) => Promise<void>;

  /** 「从链接快速连接」窗口是否打开。 */
  quickDialogOpen: boolean;
  openQuickDialog: () => void;
  closeQuickDialog: () => void;

  /** 已打开隧道窗口的会话 id（null 表示关闭）。 */
  tunnelSessionId: string | null;
  openTunnel: (sessionId: string) => void;
  closeTunnel: () => void;

  /** 终端内搜索框是否打开。 */
  searchOpen: boolean;
  setSearchOpen: (open: boolean) => void;

  /** 录屏回放选择器是否打开。 */
  recordingPlayerOpen: boolean;
  openRecordingPlayer: () => void;
  closeRecordingPlayer: () => void;
}

const savedTheme = (localStorage.getItem("ssh-link-theme") as Theme) || "dark";
if (typeof document !== "undefined") {
  document.documentElement.setAttribute("data-theme", savedTheme);
}

/** Default accent colors per theme. */
const DEFAULT_ACCENT: Record<Theme, string> = {
  dark: "#2f81f7",
  light: "#0969da",
};

/** Accent colors are stored per theme so dark/light keep their own look. */
function accentKey(theme: Theme) {
  return `ssh-link-accent-${theme}`;
}

function savedAccent(theme: Theme): string {
  const v = localStorage.getItem(accentKey(theme));
  if (v && /^#[0-9a-fA-F]{6}$/.test(v)) return v;
  return DEFAULT_ACCENT[theme];
}

function persistAccent(theme: Theme, color: string) {
  localStorage.setItem(accentKey(theme), color);
}

/** Apply the accent color to the theme CSS variables. */
function applyAccent(color: string) {
  const root = document.documentElement;
  root.style.setProperty("--accent", color);
  root.style.setProperty("--accent-soft", hexToRgba(color, 0.12));
  root.style.setProperty("--accent-hover", lighten(color, 0.12));
}

function hexToRgba(hex: string, alpha: number): string {
  const n = parseInt(hex.replace("#", ""), 16);
  const r = (n >> 16) & 255;
  const g = (n >> 8) & 255;
  const b = n & 255;
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

/** Lighten a hex color by `amount` (0..1). */
function lighten(hex: string, amount: number): string {
  const n = parseInt(hex.replace("#", ""), 16);
  const mix = (c: number) => Math.min(255, Math.round(c + (255 - c) * amount));
  const r = mix((n >> 16) & 255);
  const g = mix((n >> 8) & 255);
  const b = mix(n & 255);
  return `#${((r << 16) | (g << 8) | b).toString(16).padStart(6, "0")}`;
}

interface LayoutPrefs {
  leftWidth: number;
  rightWidth: number;
  hostsHeight: number;
  sendHeight: number;
}

function readLayout(): Partial<LayoutPrefs> {
  try {
    return JSON.parse(localStorage.getItem("ssh-link-layout") || "null") ?? {};
  } catch {
    return {};
  }
}

function writeLayout(p: LayoutPrefs) {
  localStorage.setItem("ssh-link-layout", JSON.stringify(p));
}

const savedLayout = readLayout();
// Default left splitter ratio is 4:6 (hosts : directory).
const defaultHostsHeight =
  typeof window !== "undefined"
    ? Math.max(140, Math.round((window.innerHeight - 110) * 0.4))
    : 220;
const defaultSendHeight =
  typeof window !== "undefined" ? Math.max(150, Math.round(window.innerHeight * 0.17)) : 170;

/** Resolver for the currently open themed modal. */
let modalResolver: ((v: string | boolean | null) => void) | null = null;
/**
 * Modals are shown one at a time. Requests made while another modal is open
 * wait in line; without the queue a second request would overwrite the first
 * one's resolver and leave its promise pending forever.
 */
let modalQueue: Promise<unknown> = Promise.resolve();

export const useStore = create<AppState>()((set, get) => ({
  hosts: [],
  sessions: [],
  activeId: null,
  ready: false,

  settings: {
    dataDir: null,
    theme: savedTheme,
    fontFamily: "'JetBrains Mono', Menlo, Consolas, monospace",
    fontSize: 13,
    lineHeight: 100,
    letterSpacing: 0,
    keepaliveInterval: 30,
    mcpEnabled: false,
    mcpPort: 8642,
    mcpAuthorizedUntil: 0,
    aiEnabled: false,
    aiEndpoint: "",
    aiModel: "",
    logEnabled: true,
    logLevel: "info",
    autoLockMinutes: 15,
  },
  settingsOpen: false,
  settingsTab: "storage",

  dirCache: {},
  expanded: { "/": true },
  currentPath: "/",
  loadingDir: false,
  shellCwd: "",

  metrics: null,
  latencyMs: 0,
  transfer: null,
  connection: { host: "", port: 22, user: "", password: "" },
  hostDialog: { open: false },

  theme: savedTheme,
  accent: savedAccent(savedTheme),
  leftWidth: savedLayout.leftWidth ?? 300,
  rightWidth: savedLayout.rightWidth ?? 300,
  hostsHeight: savedLayout.hostsHeight ?? defaultHostsHeight,
  sendHeight: savedLayout.sendHeight ?? defaultSendHeight,
  notices: [],
  seenPorts: [],
  detectedHosts: [],
  history: [],
  sendPagesVersion: 0,
  snippets: [],
  localDataVersion: 0,
  modal: null,
  recording: { active: false, startedAt: 0, events: [] },
  lock: null,
  hasMasterPassword: false,
  recordingPlayerOpen: false,
  searchOpen: false,
  tunnelSessionId: null,
  quickDialogOpen: false,
  quickHosts: {},
  activeMenu: null,

  init: async () => {
    const [settings, sessions, password] = await Promise.all([
      api.getSettings(),
      api.listSessions(),
      api.passwordState().catch(() => ({ hasPassword: false, locked: false })),
    ]);
    const theme = (settings.theme as Theme) || "dark";
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("ssh-link-theme", theme);
    const accent = savedAccent(theme);
    applyAccent(accent);
    set({ accent });

    // PuTTY-style launch: when the app was opened from a ssh:// URL or the
    // command line, go straight to a terminal. Nothing is read from (or written
    // to) the hosts file, so the storage setup and master password are irrelevant.
    const pending = await api.quickRequest().catch(() => null);
    if (pending) {
      set({
        settings,
        sessions,
        theme,
        ready: true,
        lock: null,
        hosts: [],
        hasMasterPassword: password.hasPassword,
      });
      // A link can be triggered by any web page: ask before following it.
      if (await get().confirmExternalRequest(pending)) {
        await get().quickConnect(pending).catch(() => undefined);
      }
      return;
    }

    // Master-password gate: hosts.enc can only be read once unlocked.
    const state = password;
    if (state.locked) {
      set({
        settings,
        sessions,
        theme,
        ready: false,
        lock: { kind: "unlock" },
        hasMasterPassword: state.hasPassword,
      });
      return;
    }
    // First run (or upgrade from a version without a password): force setup.
    if (!state.hasPassword) {
      set({ settings, sessions, theme, ready: false, lock: { kind: "setup" } });
      return;
    }
    const hosts = await api.listHosts().catch(() => []);
    const local = await ensureLocalData().catch(() => null);
    set({
      settings,
      hosts,
      sessions,
      ready: true,
      theme,
      lock: null,
      hasMasterPassword: true,
      history: local?.history ?? [],
      snippets: local?.snippets ?? [],
      localDataVersion: get().localDataVersion + 1,
    });
    // Older versions saved auto-detected devices into the hosts file; drop them
    // so the list always reflects the live USB state.
    void get().pruneAutoSavedHosts();
  },

  unlock: async (password) => {
    const ok = await api.unlockHosts(password);
    if (!ok) return false;
    const hosts = await api.listHosts().catch(() => []);
    const local = await ensureLocalData().catch(() => null);
    set({
      hosts,
      ready: true,
      lock: null,
      history: local?.history ?? [],
      snippets: local?.snippets ?? [],
      localDataVersion: get().localDataVersion + 1,
    });
    return true;
  },

  setMasterPassword: async (password) => {
    await api.setPassword(password);
    const hosts = await api.listHosts().catch(() => []);
    const local = await ensureLocalData().catch(() => null);
    set({
      hosts,
      ready: true,
      lock: null,
      hasMasterPassword: true,
      history: local?.history ?? [],
      snippets: local?.snippets ?? [],
      localDataVersion: get().localDataVersion + 1,
    });
  },

  lockHosts: async () => {
    // Persist any pending edit before the key goes away.
    await flushLocalData().catch(() => undefined);
    await api.lockHosts();
    // Saved hosts must disappear along with the key; open sessions stay.
    resetLocalData();
    set({
      lock: { kind: "unlock" },
      hosts: [],
      detectedHosts: [],
      seenPorts: [],
      hostDialog: { open: false },
      history: [],
      snippets: [],
      localDataVersion: get().localDataVersion + 1,
    });
  },

  confirmExternalRequest: async (req) => {
    if (req.source !== "url") return true;
    const target = `${req.username}@${req.host}:${req.port}`;
    const label = req.title
      ? `链接里给出的名称「${req.title}」只是一个标签，不代表真实连接目标。\n\n`
      : "";
    const answer = await get().ask({
      kind: "confirm",
      title: "外部连接请求",
      message:
        `有页面或程序请求 ssh-link 连接到：\n\n${target}\n\n${label}` +
        "只在你确认认识这台主机时才连接。要连接吗？",
    });
    return answer === true;
  },

  setActiveMenu: (id) => set({ activeMenu: id }),

  setSearchOpen: (open) => set({ searchOpen: open }),

  quickConnect: async (req) => {
    const info = await api.quickConnect(req);
    set((s) => ({
      sessions: [...s.sessions, { ...info, tabKey: crypto.randomUUID() }],
      activeId: info.id,
      metrics: null,
      dirCache: {},
      currentPath: "/",
      shellCwd: "",
      quickHosts: { ...s.quickHosts, [info.hostId]: req },
    }));
  },

  openQuickDialog: () => set({ quickDialogOpen: true }),
  closeQuickDialog: () => set({ quickDialogOpen: false }),

  openTunnel: (sessionId) => set({ tunnelSessionId: sessionId }),
  closeTunnel: () => set({ tunnelSessionId: null }),

  openRecordingPlayer: () => set({ recordingPlayerOpen: true }),
  closeRecordingPlayer: () => set({ recordingPlayerOpen: false }),

  refreshHosts: async () => set({ hosts: await api.listHosts() }),

  upsertHost: async (host) => {
    await api.saveHost(host);
    await get().refreshHosts();
  },

  removeHost: async (id) => {
    await api.deleteHost(id);
    await get().refreshHosts();
  },

  importHosts: async (json) => {
    await api.importHosts(json);
    await get().refreshHosts();
  },

  exportHosts: () => api.exportHosts(),

  testHost: (host) =>
    Promise.race([
      api.testConnection(host),
      new Promise<string>((_, reject) =>
        setTimeout(() => reject(new Error("连接超时（12 秒）")), 12_000),
      ),
    ]),

  connectHost: async (hostId) => {
    // Auto-detected devices are not saved, so start them from memory.
    const detected = get().detectedHosts.find((h) => h.id === hostId);
    const info = detected
      ? await api.sessionStartRaw(detected, 120, 30)
      : await api.sessionStart(hostId, 120, 30);
    set((s) => ({
      sessions: [...s.sessions, { ...info, tabKey: crypto.randomUUID() }],
      activeId: info.id,
      metrics: null,
      dirCache: {},
      currentPath: "/",
    }));
  },

  connectForm: async () => {
    const c = get().connection;
    if (!c.host.trim() || !c.user.trim()) return;
    const host: HostConfig = {
      id: "",
      name: `${c.user}@${c.host}`,
      group: "",
      kind: "ssh",
      host: c.host.trim(),
      port: c.port,
      username: c.user.trim(),
      auth: c.password ? { type: "password", password: c.password } : { type: "agent" },
      terminal: "xterm-256color",
      keepaliveInterval: get().settings.keepaliveInterval,
      notes: "",
      serialPort: "",
      baudRate: 115200,
      dataBits: 8,
      parity: "none",
      stopBits: 1,
    };
    const info = await api.sessionStartRaw(host, 120, 30);
    set((s) => ({
      sessions: [...s.sessions, { ...info, tabKey: crypto.randomUUID() }],
      activeId: info.id,
      metrics: null,
      dirCache: {},
      currentPath: "/",
    }));
  },

  saveForm: async () => {
    const c = get().connection;
    if (!c.host.trim() || !c.user.trim()) return;
    await get().upsertHost({
      id: crypto.randomUUID(),
      name: c.host.trim(),
      group: "",
      kind: "ssh",
      host: c.host.trim(),
      port: c.port,
      username: c.user.trim(),
      auth: c.password ? { type: "password", password: c.password } : { type: "agent" },
      terminal: "xterm-256color",
      keepaliveInterval: get().settings.keepaliveInterval,
      notes: "",
      serialPort: "",
      baudRate: 115200,
      dataBits: 8,
      parity: "none",
      stopBits: 1,
    });
  },

  closeSession: async (id) => {
    await api.sessionClose(id);
    set((s) => {
      const sessions = s.sessions.filter((x) => x.id !== id);
      const activeId = s.activeId === id ? (sessions.at(-1)?.id ?? null) : s.activeId;
      // Last session closed → reset directory + system panel to idle state.
      return activeId === null
        ? {
            sessions,
            activeId,
            metrics: null,
            latencyMs: 0,
            currentPath: "/",
            dirCache: {},
            shellCwd: "",
          }
        : { sessions, activeId };
    });
  },

  setActive: (id) => set({ activeId: id }),

  updateSessionStatus: (id, status, message) =>
    set((s) => {
      const sessions = s.sessions.map((x) => (x.id === id ? { ...x, status, message } : x));
      // A dead session must not leave stale system/directory data behind —
      // but only when it is the one being shown; a background tab closing
      // must not reset the active tab's panels.
      if ((status === "closed" || status === "error") && s.activeId === id) {
        return {
          sessions,
          metrics: null,
          latencyMs: 0,
          dirCache: {},
          currentPath: "/",
          shellCwd: "",
        };
      }
      return { sessions };
    }),

  offerHostKeyReset: async (id, message) => {
    if (!message.includes("主机密钥校验失败") || !message.includes("不一致")) return;
    if (hostKeyPrompts.has(id)) return;
    const session = get().sessions.find((s) => s.id === id);
    if (!session) return;
    hostKeyPrompts.add(id);
    try {
      const ok = await get().ask({
        kind: "confirm",
        title: "主机密钥已变化",
        message:
          `${message}\n\n` +
          "如果确认这台服务器重装过系统或更换了密钥，可以删除 known_hosts 中的旧记录并重新连接。\n" +
          "注意：如果无法确认，可能是中间人攻击，继续连接可能泄露凭据。\n\n删除旧记录并重新连接吗？",
      });
      if (!ok) return;
      await api.clearKnownHost(session.host, session.port);
      await get().reconnectSession(id);
    } catch (e) {
      void get().ask({
        kind: "alert",
        title: "清除主机密钥失败",
        message: e instanceof Error ? e.message : String(e),
      });
    } finally {
      hostKeyPrompts.delete(id);
    }
  },

  removeSession: (id) =>
    set((s) => {
      const sessions = s.sessions.filter((x) => x.id !== id);
      const activeId = s.activeId === id ? (sessions.at(-1)?.id ?? null) : s.activeId;
      // Last session gone → reset directory + system panel to idle state.
      return activeId === null
        ? {
            sessions,
            activeId,
            metrics: null,
            latencyMs: 0,
            currentPath: "/",
            dirCache: {},
            shellCwd: "",
          }
        : { sessions, activeId };
    }),

  disconnectSession: async (id) => {
    await api.sessionClose(id).catch(() => undefined);
    set((s) => ({
      sessions: s.sessions.map((x) =>
        x.id === id ? { ...x, status: "closed" as SessionStatus, message: "已断开" } : x,
      ),
      metrics: null,
      latencyMs: 0,
    }));
  },

  reconnectSession: async (id) => {
    const target = get().sessions.find((x) => x.id === id);
    if (!target) return;
    try {
      const detected = get().detectedHosts.find((h) => h.id === target.hostId);
      const quick = get().quickHosts[target.hostId];
      const info = quick
        ? await api.quickConnect(quick)
        : detected
          ? await api.sessionStartRaw(detected, 120, 30)
          : await api.sessionStart(target.hostId, 120, 30);
      // Replace in place so the tab (and its terminal) stays where it is.
      set((s) => {
        // A quick-connect profile gets a fresh host id each time, so move the
        // in-memory profile across or the next reconnect would look it up in
        // the (non-existent) saved host list.
        let quickHosts = s.quickHosts;
        if (quick) {
          const { [target.hostId]: _old, ...rest } = s.quickHosts;
          quickHosts = { ...rest, [info.hostId]: quick };
        }
        return {
          sessions: s.sessions.map((x) => (x.id === id ? { ...info, tabKey: x.tabKey } : x)),
          activeId: get().activeId === id ? info.id : get().activeId,
          metrics: null,
          dirCache: {},
          currentPath: "/",
          shellCwd: "",
          quickHosts,
        };
      });
    } catch (e) {
      set((s) => ({
        sessions: s.sessions.map((x) =>
          x.id === id
            ? { ...x, status: "error" as SessionStatus, message: String(e) }
            : x,
        ),
      }));
    }
  },

  loadDir: async (path) => {
    const { activeId, dirCache } = get();
    if (!activeId || dirCache[path]) return;
    // The SFTP subsystem may not be ready right after the shell connects.
    for (let attempt = 0; attempt < 4; attempt++) {
      try {
        const entries = await api.sftpList(activeId, path);
        set((s) => ({ dirCache: { ...s.dirCache, [path]: entries } }));
        return;
      } catch {
        await new Promise((r) => setTimeout(r, 600));
      }
    }
    set((s) => ({ dirCache: { ...s.dirCache, [path]: [] } }));
  },

  toggleExpand: async (path) => {
    const expanded = get().expanded[path];
    set((s) => ({ expanded: { ...s.expanded, [path]: !expanded } }));
    if (!expanded) await get().loadDir(path);
  },

  navigate: async (path) => {
    set({ currentPath: path });
    await get().loadDir(path);
  },

  refreshDir: async () => {
    const { activeId, currentPath } = get();
    if (!activeId) return;
    set({ loadingDir: true });
    try {
      for (let attempt = 0; attempt < 4; attempt++) {
        try {
          const entries = await api.sftpList(activeId, currentPath);
          set((s) => ({ dirCache: { ...s.dirCache, [currentPath]: entries } }));
          return;
        } catch {
          await new Promise((r) => setTimeout(r, 600));
        }
      }
    } finally {
      set({ loadingDir: false });
    }
  },

  deleteEntry: async (entry) => {
    const { activeId, refreshDir } = get();
    if (!activeId) return;
    await api.sftpDelete(activeId, entry.path, entry.isDir);
    await refreshDir();
  },

  renameEntry: async (entry, newName) => {
    const { activeId, refreshDir } = get();
    if (!activeId || !newName.trim()) return;
    const parent = entry.path.replace(/\/[^/]+$/, "");
    await api.sftpRename(activeId, entry.path, `${parent}/${newName.trim()}`);
    await refreshDir();
  },

  mkdir: async (name) => {
    const { activeId, currentPath, refreshDir } = get();
    if (!activeId || !name.trim()) return;
    const base = currentPath.replace(/\/$/, "");
    await api.sftpMkdir(activeId, `${base}/${name.trim()}`);
    await refreshDir();
  },

  refreshMetrics: async () => {
    const { activeId, sessions, metrics } = get();
    if (!activeId) {
      if (metrics) set({ metrics: null, latencyMs: 0 });
      return;
    }
    // Disconnected/closed tabs keep their id — never leave stale numbers on
    // the right-hand panel.
    const active = sessions.find((x) => x.id === activeId);
    if (!active || active.status !== "connected") {
      if (metrics) set({ metrics: null, latencyMs: 0 });
      return;
    }
    if (metricsRequestInFlight) return;
    metricsRequestInFlight = true;
    try {
      const t0 = performance.now();
      const m = await api.sessionMetrics(activeId);
      // A poll that started before a tab switch must not paint over the new tab.
      if (get().activeId !== activeId) return;
      set({ metrics: m, latencyMs: Math.round(performance.now() - t0) });
      // Directory sync: only follow real shell `cd` changes, never fight the
      // user's own UI navigation (上一级 / 目录树点击).
      const prev = get().shellCwd;
      if (m.cwd && prev !== m.cwd) {
        set({ shellCwd: m.cwd });
        if (get().currentPath !== m.cwd) await get().navigate(m.cwd);
      }
    } catch {
      /* not ready */
    } finally {
      metricsRequestInFlight = false;
    }
  },

  setConnection: (patch) => set((s) => ({ connection: { ...s.connection, ...patch } })),

  setTransfer: (t) => set({ transfer: t }),

  syncConnectionFromActive: async () => {
    const { activeId } = get();
    if (!activeId) return;
    const host = await api.sessionHost(activeId).catch(() => null);
    if (host) {
      set({
        connection: {
          host: host.host,
          port: host.port,
          user: host.username,
          password: host.auth.type === "password" ? host.auth.password : "",
        },
      });
    }
  },

  loadSettings: async () => {
    const settings = await api.getSettings();
    const theme = (settings.theme as Theme) || "dark";
    document.documentElement.setAttribute("data-theme", theme);
    set({ settings, theme });
  },

  saveSettings: async (s) => {
    const saved = await api.saveSettings(s);
    const theme = (saved.theme as Theme) || "dark";
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("ssh-link-theme", theme);
    set({ settings: saved, theme });
    // Selecting a data folder may auto-import hosts from an older release.
    const hosts = await api.listHosts();
    set({ hosts });
  },

  openSettings: (tab) => set({ settingsOpen: true, settingsTab: tab ?? "storage" }),
  closeSettings: () => set({ settingsOpen: false }),

  setTheme: (theme) => {
    localStorage.setItem("ssh-link-theme", theme);
    document.documentElement.setAttribute("data-theme", theme);
    // Without a user-picked accent, each theme falls back to its own default.
    const accent = savedAccent(theme);
    applyAccent(accent);
    set({ theme, accent });
    void get().saveSettings({ ...get().settings, theme });
  },
  toggleTheme: () => get().setTheme(get().theme === "dark" ? "light" : "dark"),

  setAccent: (color) => {
    if (!/^#[0-9a-fA-F]{6}$/.test(color)) return;
    persistAccent(get().theme, color);
    applyAccent(color);
    set({ accent: color });
  },

  addSendPage: (name, content) => {
    const data = cachedLocalData();
    if (!data) return; // locked: no place to keep the page
    const page: SendPageData = { id: crypto.randomUUID(), name, content };
    const pages: SendPageData[] = [...(data.send?.pages ?? []), page];
    updateLocalData({
      send: {
        pages,
        activeIndex: pages.length - 1,
        mode: data.send?.mode ?? "text",
        intervalSec: data.send?.intervalSec ?? 1,
      },
    });
    set((st) => ({ sendPagesVersion: st.sendPagesVersion + 1 }));
  },

  addHistory: (cmd) => {
    const v = cmd.trim();
    if (!v) return;
    const next = [v, ...get().history.filter((h) => h !== v)].slice(0, 200);
    updateLocalData({ history: next });
    set({ history: next });
  },

  clearHistory: () => {
    updateLocalData({ history: [] });
    set({ history: [] });
  },

  saveSnippet: (snippet) => {
    const list = get().snippets;
    const idx = list.findIndex((s) => s.id === snippet.id);
    const next = idx >= 0 ? list.map((s) => (s.id === snippet.id ? snippet : s)) : [...list, snippet];
    updateLocalData({ snippets: next });
    set({ snippets: next });
  },

  removeSnippet: (id) => {
    const next = get().snippets.filter((s) => s.id !== id);
    updateLocalData({ snippets: next });
    set({ snippets: next });
  },

  setLeftWidth: (w) => {
    const v = Math.max(220, Math.min(600, w));
    set({ leftWidth: v });
    persistLayout(get());
  },
  setRightWidth: (w) => {
    const v = Math.max(220, Math.min(600, w));
    set({ rightWidth: v });
    persistLayout(get());
  },
  setHostsHeight: (h) => {
    set({ hostsHeight: Math.max(90, h) });
    persistLayout(get());
  },
  setSendHeight: (h) => {
    set({ sendHeight: Math.max(100, h) });
    persistLayout(get());
  },

  openHostDialog: (host, preset) =>
    set({
      hostDialog: {
        open: true,
        host,
        presetGroup: preset?.group,
        presetKind: preset?.kind,
      },
    }),
  closeHostDialog: () => set({ hostDialog: { open: false } }),

  moveHostToGroup: async (hostId, group) => {
    const host = get().hosts.find((h) => h.id === hostId);
    if (!host) return;
    const clean: HostConfig = { ...host, group };
    await api.saveHost(clean);
    await get().refreshHosts();
  },

  createGroup: async (name) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    // A group with no hosts is just a label; create a placeholder by saving an
    // empty host with that group (kept hidden by the UI), or persist in settings.
    // Simplest: groups only exist when they contain hosts, so creating an empty
    // group is a no-op unless we store it. We store group names in localStorage.
    const groups = new Set<string>(JSON.parse(localStorage.getItem("ssh-link-groups") || "[]"));
    groups.add(trimmed);
    localStorage.setItem("ssh-link-groups", JSON.stringify([...groups]));
    await get().refreshHosts();
  },

  scanAdbDevices: async () => {
    const devices = await api.listAdbDevices().catch(() => [] as AdbDevice[]);
    await get().applyAdbDevices(devices);
  },

  applyAdbDevices: async (devices) => {
    if (get().lock) return;
    const usable = (devices ?? []).filter((d) => d.state !== "offline");
    const { detectedHosts } = get();
    const known = new Set(
      detectedHosts.filter((h) => h.kind === "adb").map((h) => h.adbSerial ?? h.serialPort),
    );

    usable
      .filter((d) => !known.has(d.serial))
      .forEach((d) =>
        get().pushNotice(
          `已检测到 ADB 设备 ${d.model ? `${d.model}（${d.serial}）` : d.serial}，状态 ${d.state}`,
        ),
      );

    // Detected devices are derived from the live USB state — never persisted.
    const adbHosts: HostConfig[] = usable.map((d) => ({
      ...emptyHost(),
      id: `detected-adb:${d.serial}`,
      name: d.model ? `${d.model} (${d.serial})` : d.serial,
      group: "",
      kind: "adb",
      adbSerial: d.serial,
      serialPort: d.serial,
      keepaliveInterval: get().settings.keepaliveInterval,
    }));
    const serialHosts = detectedHosts.filter((h) => h.kind === "serial");
    set({ detectedHosts: [...serialHosts, ...adbHosts] });
  },
  pushNotice: (text) => {
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, "0");
    const mm = String(now.getMinutes()).padStart(2, "0");
    const ss = String(now.getSeconds()).padStart(2, "0");
    set({ notices: [`[${hh}:${mm}:${ss}] ${text}`, ...get().notices].slice(0, 50) });
  },

  pruneAutoSavedHosts: async () => {
    const { hosts } = get();
    const junk = hosts.filter((h) => {
      if (h.group.trim()) return false;
      if (h.kind === "serial") return h.name === h.serialPort;
      if (h.kind === "adb") {
        const serial = h.adbSerial || h.serialPort;
        return Boolean(serial) && (h.name === serial || h.name.includes(serial));
      }
      return false;
    });
    if (junk.length === 0) return;
    for (const h of junk) await api.deleteHost(h.id).catch(() => undefined);
    await get().refreshHosts();
    get().pushNotice(`已清理 ${junk.length} 条自动检测的临时设备记录`);
  },

  reloadHosts: async () => {
    await get().refreshHosts();
    await get().scanSerialPorts();
    await get().scanAdbDevices();
    get().pushNotice("已重新加载主机、串口与 ADB 设备");
  },

  scanSerialPorts: async () => {
    // Never touch the hosts file while the master password is still locked.
    if (get().lock) return;
    const { seenPorts, detectedHosts } = get();
    const ports = await api.listSerialPorts().catch(() => [] as string[]);

    ports
      .filter((port) => !seenPorts.includes(port))
      .forEach((port) => get().pushNotice(`已检测到串口 ${port}（波特率 115200）`));

    // Detected devices are derived from the live USB state — never persisted.
    const serialHosts: HostConfig[] = ports.map((port) => ({
      ...emptyHost(),
      id: `detected-serial:${port}`,
      name: port,
      group: "",
      kind: "serial",
      serialPort: port,
      baudRate: 115200,
      keepaliveInterval: get().settings.keepaliveInterval,
    }));
    const adbHosts = detectedHosts.filter((h) => h.kind === "adb");
    const nextHosts = [...serialHosts, ...adbHosts];
    const samePorts =
      ports.length === seenPorts.length && ports.every((p, i) => p === seenPorts[i]);
    const sameHosts =
      nextHosts.length === detectedHosts.length &&
      nextHosts.every((h, i) => {
        const prev = detectedHosts[i];
        return prev?.id === h.id && prev?.serialPort === h.serialPort;
      });
    // Avoid replacing state (and re-rendering the host list) when a scan
    // found nothing new.
    if (samePorts && sameHosts) return;
    set({ seenPorts: ports, detectedHosts: nextHosts });
  },
  clearNotices: () => set({ notices: [] }),

  ask: (req) =>
    new Promise<string | boolean | null>((resolve) => {
      modalQueue = modalQueue.then(() => {
        modalResolver = resolve;
        set({ modal: req });
      });
    }),

  answerModal: (value) => {
    const resolve = modalResolver;
    modalResolver = null;
    set({ modal: null });
    if (resolve) resolve(value);
  },

  showBusy: (title, message) => set({ modal: { kind: "busy", title, message } }),
  hideBusy: () => set((s) => (s.modal?.kind === "busy" ? { modal: null } : {})),

  startRecording: () =>
    set({
      recording: {
        active: true,
        startedAt: Date.now(),
        events: [],
      },
    }),

  stopRecording: () => set((s) => ({ recording: { ...s.recording, active: false } })),

  recordOutput: (b64) => {
    const r = get().recording;
    if (!r.active) return;
    const t = (Date.now() - r.startedAt) / 1000;
    set((s) => ({
      recording: {
        ...s.recording,
        events: [...s.recording.events, { time: t, type: "o", data: b64 }],
      },
    }));
  },

  saveRecording: async () => {
    const r = get().recording;
    if (r.events.length === 0) {
      get().ask({ kind: "alert", title: "录屏", message: "还没有录制任何内容。" });
      return null;
    }
    const session = get().sessions.find((s) => s.id === get().activeId);
    const name = session?.name || "session";
    // asciicast v2 header.
    const header = {
      version: 2,
      width: 120,
      height: 30,
      title: `ssh-link ${name}`,
      env: { SHELL: "/bin/bash", TERM: "xterm-256color" },
    };
    const lines = [JSON.stringify(header)];
    for (const ev of r.events) {
      if (ev.type === "i") {
        lines.push(JSON.stringify([Number(ev.time.toFixed(3)), "i", ev.data]));
      } else {
        lines.push(JSON.stringify([Number(ev.time.toFixed(3)), "o", ev.data]));
      }
    }
    const cast = lines.join("\n");
    // Persist into <data_dir>/session/<name>-<uuid>.cast.
    try {
      const path = await api.saveRecording(cast, name);
      set({ recording: { active: false, startedAt: 0, events: [] } });
      get().ask({ kind: "alert", title: "录屏已保存", message: path });
      return path;
    } catch (e) {
      get().ask({ kind: "alert", title: "录屏", message: `保存失败：${String(e)}` });
      return null;
    }
  },
}));

/** Persist the resizable-panel sizes so a restart keeps the user's layout. */
function persistLayout(s: {
  leftWidth: number;
  rightWidth: number;
  hostsHeight: number;
  sendHeight: number;
}) {
  writeLayout({
    leftWidth: s.leftWidth,
    rightWidth: s.rightWidth,
    hostsHeight: s.hostsHeight,
    sendHeight: s.sendHeight,
  });
}
