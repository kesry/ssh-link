import { create } from "zustand";
import { api } from "./api";
import type { FileEntry, HostConfig, Metrics, SessionInfo, SessionStatus } from "./types";

export type Theme = "dark" | "light";

interface ConnectionForm {
  host: string;
  port: number;
  user: string;
  password: string;
}

interface HostDialogState {
  open: boolean;
  host?: HostConfig;
}

interface AppState {
  hosts: HostConfig[];
  sessions: SessionInfo[];
  activeId: string | null;
  ready: boolean;

  dirCache: Record<string, FileEntry[]>;
  expanded: Record<string, boolean>;
  currentPath: string;
  loadingDir: boolean;

  metrics: Metrics | null;
  latencyMs: number;
  connection: ConnectionForm;
  hostDialog: HostDialogState;

  theme: Theme;
  leftWidth: number;
  rightWidth: number;
  hostsHeight: number;
  sendHeight: number;

  init: () => Promise<void>;
  refreshHosts: () => Promise<void>;
  upsertHost: (host: HostConfig) => Promise<void>;
  removeHost: (id: string) => Promise<void>;
  importHosts: (json: string) => Promise<void>;
  exportHosts: () => Promise<string>;

  connectHost: (hostId: string) => Promise<void>;
  connectForm: () => Promise<void>;
  saveForm: () => Promise<void>;
  closeSession: (id: string) => Promise<void>;
  setActive: (id: string | null) => void;
  updateSessionStatus: (id: string, status: SessionStatus, message: string) => void;
  removeSession: (id: string) => void;

  loadDir: (path: string) => Promise<void>;
  toggleExpand: (path: string) => Promise<void>;
  navigate: (path: string) => Promise<void>;
  refreshDir: () => Promise<void>;
  deleteEntry: (entry: FileEntry) => Promise<void>;
  renameEntry: (entry: FileEntry, newName: string) => Promise<void>;
  mkdir: (name: string) => Promise<void>;

  refreshMetrics: () => Promise<void>;
  setConnection: (patch: Partial<ConnectionForm>) => void;
  syncConnectionFromActive: () => Promise<void>;

  setTheme: (theme: Theme) => void;
  toggleTheme: () => void;
  setLeftWidth: (w: number) => void;
  setRightWidth: (w: number) => void;
  setHostsHeight: (h: number) => void;
  setSendHeight: (h: number) => void;

  openHostDialog: (host?: HostConfig) => void;
  closeHostDialog: () => void;
}

const savedTheme = (localStorage.getItem("ssh-link-theme") as Theme) || "dark";
if (typeof document !== "undefined") {
  document.documentElement.setAttribute("data-theme", savedTheme);
}

export const useStore = create<AppState>()((set, get) => ({
  hosts: [],
  sessions: [],
  activeId: null,
  ready: false,

  dirCache: {},
  expanded: { "/": true },
  currentPath: "/",
  loadingDir: false,

  metrics: null,
  latencyMs: 0,
  connection: { host: "", port: 22, user: "", password: "" },
  hostDialog: { open: false },

  theme: savedTheme,
  leftWidth: 340,
  rightWidth: 300,
  hostsHeight: 200,
  sendHeight: 170,

  init: async () => {
    const [hosts, sessions] = await Promise.all([api.listHosts(), api.listSessions()]);
    set({ hosts, sessions, ready: true });
  },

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

  connectHost: async (hostId) => {
    const info = await api.sessionStart(hostId, 120, 30);
    set((s) => ({
      sessions: [...s.sessions, info],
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
      host: c.host.trim(),
      port: c.port,
      username: c.user.trim(),
      auth: c.password ? { type: "password", password: c.password } : { type: "agent" },
      terminal: "xterm-256color",
      keepaliveInterval: 30,
      notes: "",
    };
    const info = await api.sessionStartRaw(host, 120, 30);
    set((s) => ({
      sessions: [...s.sessions, info],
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
      name: `${c.user}@${c.host}`,
      group: "",
      host: c.host.trim(),
      port: c.port,
      username: c.user.trim(),
      auth: c.password ? { type: "password", password: c.password } : { type: "agent" },
      terminal: "xterm-256color",
      keepaliveInterval: 30,
      notes: "",
    });
  },

  closeSession: async (id) => {
    await api.sessionClose(id);
    set((s) => {
      const sessions = s.sessions.filter((x) => x.id !== id);
      const activeId = s.activeId === id ? (sessions.at(-1)?.id ?? null) : s.activeId;
      return { sessions, activeId };
    });
  },

  setActive: (id) => set({ activeId: id }),

  updateSessionStatus: (id, status, message) =>
    set((s) => ({
      sessions: s.sessions.map((x) => (x.id === id ? { ...x, status, message } : x)),
    })),

  removeSession: (id) =>
    set((s) => {
      const sessions = s.sessions.filter((x) => x.id !== id);
      const activeId = s.activeId === id ? (sessions.at(-1)?.id ?? null) : s.activeId;
      return { sessions, activeId };
    }),

  loadDir: async (path) => {
    const { activeId, dirCache } = get();
    if (!activeId || dirCache[path]) return;
    try {
      const entries = await api.sftpList(activeId, path);
      set((s) => ({ dirCache: { ...s.dirCache, [path]: entries } }));
    } catch {
      set((s) => ({ dirCache: { ...s.dirCache, [path]: [] } }));
    }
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
      const entries = await api.sftpList(activeId, currentPath);
      set((s) => ({ dirCache: { ...s.dirCache, [currentPath]: entries } }));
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
    const { activeId } = get();
    if (!activeId) return;
    try {
      const t0 = performance.now();
      const m = await api.sessionMetrics(activeId);
      set({ metrics: m, latencyMs: Math.round(performance.now() - t0) });
    } catch {
      /* not ready */
    }
  },

  setConnection: (patch) => set((s) => ({ connection: { ...s.connection, ...patch } })),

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

  setTheme: (theme) => {
    localStorage.setItem("ssh-link-theme", theme);
    document.documentElement.setAttribute("data-theme", theme);
    set({ theme });
  },
  toggleTheme: () => get().setTheme(get().theme === "dark" ? "light" : "dark"),

  setLeftWidth: (w) => set({ leftWidth: Math.max(240, Math.min(600, w)) }),
  setRightWidth: (w) => set({ rightWidth: Math.max(240, Math.min(600, w)) }),
  setHostsHeight: (h) => set({ hostsHeight: Math.max(80, h) }),
  setSendHeight: (h) => set({ sendHeight: Math.max(90, h) }),

  openHostDialog: (host) => set({ hostDialog: { open: true, host } }),
  closeHostDialog: () => set({ hostDialog: { open: false } }),
}));
