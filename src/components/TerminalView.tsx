import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import "@xterm/xterm/css/xterm.css";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { api, onSessionData, onSessionStatus } from "../api";
import type { SessionInfo } from "../types";
import { useStore } from "../store";
import { Icon } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";

const darkTheme = {
  background: "#0d1117",
  foreground: "#e6edf3",
  cursor: "#58a6ff",
  cursorAccent: "#0d1117",
  selectionBackground: "#264f78",
  black: "#161b22",
  red: "#ff7b72",
  green: "#3fb950",
  yellow: "#d29922",
  blue: "#58a6ff",
  magenta: "#bc8cff",
  cyan: "#39c5cf",
  white: "#b1bac4",
  brightBlack: "#6e7681",
  brightRed: "#ffa198",
  brightGreen: "#56d364",
  brightYellow: "#e3b341",
  brightBlue: "#79c0ff",
  brightMagenta: "#d2a8ff",
  brightCyan: "#56d4dd",
  brightWhite: "#f0f6fc",
};

const lightTheme = {
  background: "#ffffff",
  foreground: "#1f2328",
  cursor: "#0969da",
  cursorAccent: "#ffffff",
  selectionBackground: "#b6d7ff",
  black: "#24292f",
  red: "#cf222e",
  green: "#1a7f37",
  yellow: "#9a6700",
  blue: "#0969da",
  magenta: "#8250df",
  cyan: "#1b7c83",
  white: "#6e7781",
  brightBlack: "#57606a",
  brightRed: "#a40e26",
  brightGreen: "#1a7f37",
  brightYellow: "#633c01",
  brightBlue: "#218bff",
  brightMagenta: "#a475f9",
  brightCyan: "#3192aa",
  brightWhite: "#8c959f",
};

const registry = new Map<string, Terminal>();
const searchRegistry = new Map<string, SearchAddon>();

/** Copy the terminal selection to the clipboard (plugin, then web fallback). */
function copyFrom(term: Terminal | null) {
  const sel = term?.getSelection();
  if (!sel) return;
  writeText(sel).catch(() => {
    void navigator.clipboard.writeText(sel).catch(() => undefined);
  });
}

/** Paste clipboard text into the terminal (plugin, then web fallback). */
async function pasteInto(term: Terminal | null) {
  if (!term) return;
  try {
    const text = await readText();
    if (text) {
      term.paste(text);
      return;
    }
  } catch {
    /* fall through to navigator.clipboard */
  }
  try {
    const text = await navigator.clipboard.readText();
    if (text) term.paste(text);
  } catch {
    /* clipboard unavailable */
  }
}

export function clearTerminal(id: string) {
  registry.get(id)?.clear();
}

export function copySelection(id: string) {
  copyFrom(registry.get(id) ?? null);
}

export function focusTerminal(id: string) {
  registry.get(id)?.focus();
}

interface MenuState {
  x: number;
  y: number;
}

export function TerminalView({ session }: { session: SessionInfo }) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sessionId = session.id;
  const theme = useStore((s) => s.theme);
  const settings = useStore((s) => s.settings);
  const termRef = useRef<Terminal | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [menuOpen, setMenuOpen] = useExclusiveMenu("term-ctx");
  const searchOpen = useStore((s) => s.searchOpen);
  const [query, setQuery] = useState("");
  const searchInputRef = useRef<HTMLInputElement>(null);


  useEffect(() => {
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  // Focus the floating search box when it opens.
  useEffect(() => {
    if (searchOpen) requestAnimationFrame(() => searchInputRef.current?.focus());
  }, [searchOpen]);

  // Run the search whenever the query changes.
  // NOTE: xterm's decoration colors MUST be #RRGGBB — passing rgba() makes the
  // addon throw while parsing, which used to crash the whole React tree.
  useEffect(() => {
    const searchAddon = searchRegistry.get(sessionId);
    if (!searchAddon) return;
    try {
      if (!query) {
        searchAddon.clearDecorations();
        return;
      }
      searchAddon.findNext(query, {
        incremental: true,
        caseSensitive: false,
        decorations: {
          matchBackground: "#d2992266",
          matchOverviewRuler: "#d29922",
          activeMatchBackground: "#d29922",
          activeMatchColorOverviewRuler: "#d29922",
        },
      });
    } catch (err) {
      console.error("terminal search failed", err);
    }
  }, [query, sessionId]);

  const doCopy = () => {
    copyFrom(termRef.current);
    setMenu(null);
  };

  const doPaste = async () => {
    await pasteInto(termRef.current);
    setMenu(null);
  };

  const doSelectAll = () => {
    termRef.current?.selectAll();
    setMenu(null);
  };

  const doClear = () => {
    termRef.current?.clear();
    setMenu(null);
  };

  // Create the terminal once per session.
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const term = new Terminal({
      cursorBlink: true,
      fontSize: settings.fontSize || 13,
      fontFamily: settings.fontFamily,
      theme: theme === "dark" ? darkTheme : lightTheme,
      scrollback: 10000,
      convertEol: false,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    const search = new SearchAddon();
    term.loadAddon(search);
    searchRegistry.set(sessionId, search);
    term.open(container);

    // Terminal copy/paste shortcuts: Ctrl+Shift+C/V, plus Ctrl+C when there is
    // a selection (so it copies instead of interrupting) and Ctrl+V to paste.
    term.attachCustomKeyEventHandler((e) => {
      if (e.type !== "keydown") return true;
      const ctrl = e.ctrlKey || e.metaKey;
      if (!ctrl) return true;
      if (e.code === "KeyC") {
        if (e.shiftKey || term.hasSelection()) {
          copyFrom(term);
          return false;
        }
        return true; // no selection → send SIGINT
      }
      if (e.code === "KeyV") {
        void pasteInto(term);
        return false;
      }
      return true;
    });
    try {
      fit.fit();
    } catch {
      /* not laid out yet */
    }
    term.focus();
    registry.set(sessionId, term);
    termRef.current = term;

    let disposed = false;
    const dataSub = term.onData((data) => {
      // NOTE: user input is deliberately NOT recorded separately — the remote
      // PTY echoes it back as normal output, so recording both duplicated every
      // keystroke during playback.
      api.sessionWrite(sessionId, new TextEncoder().encode(data));
    });

    const sendSize = () => {
      try {
        fit.fit();
      } catch {
        /* ignore */
      }
      api.sessionResize(sessionId, term.cols, term.rows);
    };
    const ro = new ResizeObserver(sendSize);
    ro.observe(container);
    sendSize();

    const unlisteners: Array<() => void> = [];
    onSessionData((id, b64) => {
      if (disposed || id !== sessionId) return;
      // Record output (base64 raw bytes) before painting it.
      useStore.getState().recordOutput(b64);
      term.write(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    onSessionStatus((id, status, message) => {
      if (disposed || id !== sessionId) return;
      if (status === "error") term.write(`\r\n\x1b[31m[ssh-link] ${message}\x1b[0m\r\n`);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));

    return () => {
      disposed = true;
      dataSub.dispose();
      ro.disconnect();
      unlisteners.forEach((fn) => fn());
      registry.delete(sessionId);
      searchRegistry.delete(sessionId);
      termRef.current = null;
      term.dispose();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  // Apply theme / font changes without recreating the terminal.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    term.options.theme = theme === "dark" ? darkTheme : lightTheme;
    term.options.fontSize = settings.fontSize || 13;
    term.options.fontFamily = settings.fontFamily;
  }, [theme, settings.fontSize, settings.fontFamily]);

  return (
    <div
      className={`terminal-pane ${theme === "light" ? "light" : "dark"}`}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ x: e.clientX, y: e.clientY });
        setMenuOpen(true);
      }}
    >
      <div className="terminal" ref={containerRef} />
      {searchOpen && (
        <div className="term-search">
          <Icon name="search" size={12} />
          <input
            ref={searchInputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                if (e.shiftKey) searchRegistry.get(sessionId)?.findPrevious(query);
                else searchRegistry.get(sessionId)?.findNext(query);
              }
              if (e.key === "Escape") {
                useStore.getState().setSearchOpen(false);
                setQuery("");
                searchRegistry.get(sessionId)?.clearDecorations();
              }
            }}
            placeholder="搜索会话内容…"
            spellCheck={false}
          />
          <button
            className="term-search-btn"
            title="上一个"
            onClick={() => searchRegistry.get(sessionId)?.findPrevious(query)}
          >
            ↑
          </button>
          <button
            className="term-search-btn"
            title="下一个"
            onClick={() => searchRegistry.get(sessionId)?.findNext(query)}
          >
            ↓
          </button>
          <button
            className="term-search-btn"
            title="关闭"
            onClick={() => {
              useStore.getState().setSearchOpen(false);
              setQuery("");
              searchRegistry.get(sessionId)?.clearDecorations();
            }}
          >
            ×
          </button>
        </div>
      )}
      {session.status === "connecting" && (
        <div className="terminal-overlay">
          <div className="spinner" />
          <span>正在连接 {session.name}…</span>
        </div>
      )}
      {session.status === "error" && (
        <div className="terminal-overlay error">
          <span>⚠ {session.message || "连接失败"}</span>
        </div>
      )}
      {menu && menuOpen && (
        <div
          className="ctx-menu"
          data-menu="term-ctx"
          style={{ left: menu.x, top: menu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="ctx-item" onClick={doCopy}>
            复制<span className="ctx-key">Ctrl+C</span>
          </div>
          <div className="ctx-item" onClick={() => void doPaste()}>
            粘贴<span className="ctx-key">Ctrl+V</span>
          </div>
          <div className="ctx-sep" />
          <div className="ctx-item" onClick={doSelectAll}>
            全选<span className="ctx-key">Ctrl+A</span>
          </div>
          <div className="ctx-item" onClick={doClear}>
            清屏<span className="ctx-key">Ctrl+L</span>
          </div>
        </div>
      )}
    </div>
  );
}
