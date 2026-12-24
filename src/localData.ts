/**
 * Local UI data: command history, quick commands (snippets) and the send panel
 * pages. These used to live in browser localStorage as plaintext; they are now
 * stored as one encrypted blob by the backend (see `Store::local_data`).
 *
 * The module keeps a single in-memory copy shared by the store and SendPanel so
 * writes cannot interleave, debounces persistence, and refuses to write while
 * the master password is locked.
 */
import { api } from "./api";

export interface SendPageData {
  id: string;
  name: string;
  content: string;
}

export interface SendPagesData {
  pages: SendPageData[];
  activeIndex: number;
  mode: "text" | "hex";
  intervalSec: number;
}

export interface SnippetData {
  id: string;
  name: string;
  command: string;
}

export interface LocalData {
  version: 1;
  history: string[];
  snippets: SnippetData[];
  send: SendPagesData | null;
}

const LEGACY = {
  history: "ssh-link-history",
  snippets: "ssh-link-snippets",
  send: "ssh-link-send-pages",
};

function empty(): LocalData {
  return { version: 1, history: [], snippets: [], send: null };
}

function parse(raw: string): LocalData {
  try {
    const v = JSON.parse(raw) as Partial<LocalData>;
    return {
      version: 1,
      history: Array.isArray(v.history) ? v.history.filter((x) => typeof x === "string") : [],
      snippets: Array.isArray(v.snippets)
        ? v.snippets.filter(
            (s) => s && typeof s.id === "string" && typeof s.command === "string",
          )
        : [],
      send:
        v.send && Array.isArray(v.send.pages) && v.send.pages.length > 0
          ? v.send
          : null,
    };
  } catch {
    return empty();
  }
}

/** Read data written by releases that stored it in plaintext. */
function readLegacy(): { data: LocalData; found: boolean } {
  const data = empty();
  let found = false;
  try {
    const history = localStorage.getItem(LEGACY.history);
    if (history) {
      const v = JSON.parse(history);
      if (Array.isArray(v)) {
        data.history = v.filter((x) => typeof x === "string");
        found = true;
      }
    }
    const snippets = localStorage.getItem(LEGACY.snippets);
    if (snippets) {
      const v = JSON.parse(snippets);
      if (Array.isArray(v)) {
        data.snippets = v.filter(
          (s) => s && typeof s.id === "string" && typeof s.command === "string",
        );
        found = true;
      }
    }
    const send = localStorage.getItem(LEGACY.send);
    if (send) {
      const v = JSON.parse(send) as SendPagesData;
      if (v && Array.isArray(v.pages) && v.pages.length > 0) {
        data.send = v;
        found = true;
      }
    }
  } catch {
    /* ignore malformed legacy data */
  }
  return { data, found };
}

function clearLegacy(): void {
  for (const key of [LEGACY.history, LEGACY.snippets, LEGACY.send]) {
    try {
      localStorage.removeItem(key);
    } catch {
      /* ignore */
    }
  }
}

let cache: LocalData | null = null;
let loaded = false;
let timer: number | null = null;

/** The in-memory copy, or null while locked / before it has been loaded. */
export function cachedLocalData(): LocalData | null {
  return cache;
}

function cancelPending(): void {
  if (timer !== null) {
    window.clearTimeout(timer);
    timer = null;
  }
}

async function persistNow(): Promise<boolean> {
  if (!cache) return false;
  try {
    await api.saveLocalData(JSON.stringify(cache));
    return true;
  } catch {
    /* locked or storage unavailable: keep the copy and retry on next change */
    return false;
  }
}

function scheduleSave(): void {
  cancelPending();
  timer = window.setTimeout(() => {
    timer = null;
    void persistNow();
  }, 400);
}

/**
 * Load the local data (migrating plaintext leftovers once). Returns null when
 * the master password is still locked.
 */
export async function ensureLocalData(): Promise<LocalData | null> {
  if (loaded) return cache;
  let raw: string | null = null;
  try {
    raw = await api.getLocalData();
  } catch {
    return null; // locked
  }
  loaded = true;
  if (raw) {
    cache = parse(raw);
    return cache;
  }
  const { data, found } = readLegacy();
  cache = data;
  if (found) {
    // Only drop the plaintext copies once the encrypted copy is really on
    // disk; otherwise a failed write would lose the data entirely.
    if (await persistNow()) clearLegacy();
  }
  return cache;
}

/** Merge a change into the in-memory copy and persist it (debounced). */
export function updateLocalData(patch: Partial<Omit<LocalData, "version">>): void {
  if (!cache) return;
  cache = { ...cache, ...patch };
  scheduleSave();
}

/** Drop the in-memory copy: the data is unreadable while locked. */
export function resetLocalData(): void {
  cancelPending();
  cache = null;
  loaded = false;
}

/** Flush any pending change right away (used before locking). */
export async function flushLocalData(): Promise<void> {
  cancelPending();
  await persistNow();
}
