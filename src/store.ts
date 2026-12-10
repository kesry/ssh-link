import { create } from "zustand";
import { api } from "./api";
import type { HostConfig, SessionInfo, SessionStatus } from "./types";

interface HostDialogState {
  open: boolean;
  host?: HostConfig;
}

interface AppState {
  hosts: HostConfig[];
  sessions: SessionInfo[];
  activeId: string | null;
  hostDialog: HostDialogState;
  ready: boolean;

  init: () => Promise<void>;
  refreshHosts: () => Promise<void>;
  upsertHost: (host: HostConfig) => Promise<void>;
  removeHost: (id: string) => Promise<void>;
  importHosts: (json: string) => Promise<void>;
  exportHosts: () => Promise<string>;

  connect: (hostId: string) => Promise<void>;
  closeSession: (id: string) => Promise<void>;
  setActive: (id: string | null) => void;
  updateSessionStatus: (id: string, status: SessionStatus, message: string) => void;
  removeSession: (id: string) => void;

  openHostDialog: (host?: HostConfig) => void;
  closeHostDialog: () => void;
}

export const useStore = create<AppState>()((set, get) => ({
  hosts: [],
  sessions: [],
  activeId: null,
  hostDialog: { open: false },
  ready: false,

  init: async () => {
    const [hosts, sessions] = await Promise.all([api.listHosts(), api.listSessions()]);
    set({ hosts, sessions, ready: true });
  },

  refreshHosts: async () => {
    const hosts = await api.listHosts();
    set({ hosts });
  },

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

  connect: async (hostId) => {
    const info = await api.sessionStart(hostId, 80, 24);
    set((s) => ({ sessions: [...s.sessions, info], activeId: info.id }));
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

  openHostDialog: (host) => set({ hostDialog: { open: true, host } }),
  closeHostDialog: () => set({ hostDialog: { open: false } }),
}));
