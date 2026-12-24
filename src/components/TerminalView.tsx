import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import "@xterm/xterm/css/xterm.css";
import { api, onSessionData, onSessionStatus } from "../api";
import type { SessionInfo } from "../types";
import { useStore } from "../store";
import { Icon } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";
import { copyText, readClipboard } from "../clipboard";
import { PasteDialog, countLines } from "./PasteDialog";
import { analyzeCommandSync } from "../aiGuard";
import { themedConfirm } from "../dialog";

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

export function clearTerminal(id: string) {
  registry.get(id)?.clear();
}

export function copySelection(id: string) {
  const term = registry.get(id);
  const sel = term?.getSelection();
  if (sel) void copyText(sel);
}

export function focusTerminal(id: string) {
  registry.get(id)?.focus();
}

interface MenuState {
  x: number;
  y: number;
}

/**
 * Best-effort reconstruction of the command line from the terminal buffer.
 *
 * Used only when arrow keys / tab completion made the keystroke-level tracker
 * lose track of the line: the shell echoes what is typed, so the current buffer
 * line still holds the command. The prompt is stripped and only lines that look
 * like a shell prompt are considered (so a TUI screen never produces a false
 * positive).
 */
function commandFromBuffer(term: Terminal): string {
  const buf = term.buffer.active;
  const line = buf.getLine(buf.baseY + buf.cursorY);
  if (!line) return "";
  const text = line.translateToString(true).slice(0, buf.cursorX);
  const marker = /(?:^|\s)(?:[$#%❯>])\s+/g;
  let start = -1;
  for (const m of text.matchAll(marker)) start = (m.index ?? 0) + m[0].length;
  if (start < 0) return "";
  const cmd = text.slice(start).trim();
  return cmd.length <= 200 ? cmd : "";
}

export function TerminalView({ session }: { session: SessionInfo }) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sessionId = session.id;
  const status = session.status;
  const theme = useStore((s) => s.theme);
  const settings = useStore((s) => s.settings);
  const termRef = useRef<Terminal | null>(null);
  /** Current backend session id (changes on reconnect without remounting). */
  const idRef = useRef(sessionId);
  const statusRef = useRef(status);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [menuOpen, setMenuOpen] = useExclusiveMenu("term-ctx");
  const searchOpen = useStore((s) => s.searchOpen);
  const [query, setQuery] = useState("");
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [pasteText, setPasteText] = useState<string | null>(null);
  /** Last non-empty selection, captured continuously (menus can clear it). */
  const lastSelectionRef = useRef("");
  /** Command line typed since the last Enter (for dangerous-command screening). */
  const lineRef = useRef("");
  const lineReliableRef = useRef(true);

  useEffect(() => {
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  // Keep the refs (and registries) pointed at the current backend session.
  useEffect(() => {
    const prev = idRef.current;
    idRef.current = sessionId;
    const term = termRef.current;
    if (term && prev !== sessionId) {
      registry.delete(prev);
      registry.set(sessionId, term);
      const search = searchRegistry.get(prev);
      if (search) {
        searchRegistry.delete(prev);
        searchRegistry.set(sessionId, search);
      }
      // Start the reconnected session on a fresh line so its banner does not
      // run into the tail of the previous output.
      term.write("\r\n\x1b[90m─── 已重新连接 ───\x1b[0m\r\n");
    }
  }, [sessionId]);

  useEffect(() => {
    statusRef.current = status;
  }, [status]);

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

  /** Write text to the live PTY (xterm handles bracketed-paste mode). */
  const sendText = (text: string) => {
    const term = termRef.current;
    if (!term) return;
    if (statusRef.current === "closed" || statusRef.current === "error") return;
    term.paste(text);
  };

  const openPaste = async () => {
    setMenu(null);
    const text = await readClipboard();
    if (!text) {
      // Clipboard unreadable (or empty) → let the user paste into the dialog.
      setPasteText("");
      return;
    }
    if (countLines(text) > 1) {
      setPasteText(text);
      return;
    }
    sendText(text);
  };

  /** Run a menu action on mousedown so it can never be eaten by focus changes. */
  const runMenuAction = (e: React.MouseEvent, action: () => void) => {
    e.preventDefault();
    e.stopPropagation();
    action();
  };

  const doCopy = () => {
    const sel = termRef.current?.getSelection() || lastSelectionRef.current;
    if (sel) void copyText(sel);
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

  // Create the terminal once per tab (NOT per backend session id, so a
  // reconnect keeps the existing scrollback).
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const term = new Terminal({
      cursorBlink: true,
      fontSize: settings.fontSize || 13,
      fontFamily: settings.fontFamily,
      lineHeight: (settings.lineHeight || 100) / 100,
      letterSpacing: settings.letterSpacing || 0,
      theme: theme === "dark" ? darkTheme : lightTheme,
      scrollback: 10000,
      convertEol: false,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    const search = new SearchAddon();
    term.loadAddon(search);
    searchRegistry.set(idRef.current, search);
    term.open(container);

    term.attachCustomKeyEventHandler((e) => {
      if (e.type !== "keydown") return true;
      const ctrl = e.ctrlKey || e.metaKey;
      if (!ctrl) return true;
      if (e.code === "KeyC") {
        if (e.shiftKey || term.hasSelection()) {
          const sel = term.getSelection();
          if (sel) void copyText(sel);
          return false;
        }
        return true; // no selection → send SIGINT
      }
      if (e.code === "KeyV") {
        void openPaste();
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
    registry.set(idRef.current, term);
    termRef.current = term;

    let disposed = false;
    const selSub = term.onSelectionChange(() => {
      const sel = term.getSelection();
      if (sel) lastSelectionRef.current = sel;
    });
    const dataSub = term.onData((data) => {
      // A disconnected tab reconnects when the user presses Enter.
      if (statusRef.current === "closed" || statusRef.current === "error") {
        if (data.includes("\r") || data.includes("\n")) {
          void useStore.getState().reconnectSession(idRef.current);
        }
        return;
      }

      /** Send bytes to the live PTY. */
      const write = (text: string) =>
        api.sessionWrite(idRef.current, new TextEncoder().encode(text));

      // Multi-line input (paste / 逐行发送) is screened line by line.
      if (data.includes("\n") || data.includes("\r")) {
        const cmds = data.split(/[\r\n]+/).filter((c) => c.trim() !== "");
        for (const cmd of cmds) {
          const risk = analyzeCommandSync(cmd);
          if (risk.level === "block") {
            term.write(`\r\n\x1b[31m[ssh-link] 已拒绝执行：${risk.reason}\x1b[0m\r\n`);
            return;
          }
          if (risk.level === "confirm") {
            void themedConfirm(
              "危险命令确认",
              `命令：${cmd}\n\n${risk.reason}\n\n确定要执行吗？`,
            ).then((ok) => {
              if (ok) write(data);
              else term.write("\r\n\x1b[90m[ssh-link] 已取消执行\x1b[0m\r\n");
              term.focus();
            });
            return;
          }
        }
        lineRef.current = "";
        lineReliableRef.current = true;
        write(data);
        return;
      }

      // Track the current line so Enter can be screened before it is sent.
      if (data === "\r") {
        // After arrow keys / completion the keystroke tracker is out of sync;
        // fall back to what the shell echoed into the current buffer line.
        const cmd = lineReliableRef.current ? lineRef.current : commandFromBuffer(term);
        lineRef.current = "";
        lineReliableRef.current = true;
        const risk = analyzeCommandSync(cmd);
        if (risk.level === "block") {
          term.write(`\r\n\x1b[31m[ssh-link] 已拒绝执行：${risk.reason}\x1b[0m\r\n`);
          return;
        }
        if (risk.level === "confirm") {
          void themedConfirm(
            "危险命令确认",
            `命令：${cmd}\n\n${risk.reason}\n\n确定要执行吗？`,
          ).then((ok) => {
            if (ok) write("\r");
            else term.write("\r\n\x1b[90m[ssh-link] 已取消执行\x1b[0m\r\n");
            term.focus();
          });
          return;
        }
      } else if (data === "\x7f") {
        lineRef.current = lineRef.current.slice(0, -1);
      } else if (data.length === 1 && data >= " ") {
        if (lineReliableRef.current) lineRef.current += data;
      } else if (data.startsWith("\x1b")) {
        // Arrow keys / completion move the cursor — we can no longer trust the
        // captured line, so stop screening until the next Enter.
        lineReliableRef.current = false;
      }

      // NOTE: user input is deliberately NOT recorded separately — the remote
      // PTY echoes it back as normal output, so recording both duplicated every
      // keystroke.
      api.sessionWrite(idRef.current, new TextEncoder().encode(data));
    });

    const sendSize = () => {
      try {
        fit.fit();
      } catch {
        /* ignore */
      }
      const id = idRef.current;
      if (id) api.sessionResize(id, term.cols, term.rows);
    };
    const ro = new ResizeObserver(sendSize);
    ro.observe(container);
    sendSize();

    const unlisteners: Array<() => void> = [];
    onSessionData((id, b64) => {
      if (disposed || id !== idRef.current) return;
      useStore.getState().recordOutput(b64);
      term.write(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    onSessionStatus((id, st, message) => {
      if (disposed || id !== idRef.current) return;
      if (st === "error") term.write(`\r\n\x1b[31m[ssh-link] ${message}\x1b[0m\r\n`);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));

    return () => {
      disposed = true;
      selSub.dispose();
      dataSub.dispose();
      ro.disconnect();
      unlisteners.forEach((fn) => fn());
      registry.delete(idRef.current);
      searchRegistry.delete(idRef.current);
      termRef.current = null;
      term.dispose();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Apply theme / font changes without recreating the terminal.
  useEffect(() => {
    const term = termRef.current;
    if (!term) return;
    term.options.theme = theme === "dark" ? darkTheme : lightTheme;
    term.options.fontSize = settings.fontSize || 13;
    term.options.fontFamily = settings.fontFamily;
    term.options.lineHeight = (settings.lineHeight || 100) / 100;
    term.options.letterSpacing = settings.letterSpacing || 0;
  }, [
    theme,
    settings.fontSize,
    settings.fontFamily,
    settings.lineHeight,
    settings.letterSpacing,
  ]);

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
                if (e.shiftKey) searchRegistry.get(idRef.current)?.findPrevious(query);
                else searchRegistry.get(idRef.current)?.findNext(query);
              }
              if (e.key === "Escape") {
                useStore.getState().setSearchOpen(false);
                setQuery("");
                searchRegistry.get(idRef.current)?.clearDecorations();
              }
            }}
            placeholder="搜索会话内容…"
            spellCheck={false}
          />
          <button
            className="term-search-btn"
            title="上一个"
            onClick={() => searchRegistry.get(idRef.current)?.findPrevious(query)}
          >
            ↑
          </button>
          <button
            className="term-search-btn"
            title="下一个"
            onClick={() => searchRegistry.get(idRef.current)?.findNext(query)}
          >
            ↓
          </button>
          <button
            className="term-search-btn"
            title="关闭"
            onClick={() => {
              useStore.getState().setSearchOpen(false);
              setQuery("");
              searchRegistry.get(idRef.current)?.clearDecorations();
            }}
          >
            ×
          </button>
        </div>
      )}
      {status === "connecting" && (
        <div className="terminal-overlay">
          <div className="spinner" />
          <span>正在连接 {session.name}…</span>
          {/* 后端会把具体原因（例如等待手机授权）放在 message 里，必须显示出来 */}
          {session.message && <span className="disc-hint">{session.message}</span>}
        </div>
      )}
      {(status === "closed" || status === "error") && (
        <div className="terminal-overlay disconnected">
          <span className="disc-title">
            <Icon name="plug" size={13} /> {status === "closed" ? "会话已断开" : "连接异常"}
          </span>
          <span className="disc-hint">按回车键或点击「重连」重新连接</span>
          <button
            className="btn primary disc-btn"
            onClick={() => void useStore.getState().reconnectSession(idRef.current)}
          >
            重连
          </button>
        </div>
      )}
      {menu && menuOpen && (
        <div
          className="ctx-menu"
          data-menu="term-ctx"
          style={{ left: menu.x, top: menu.y }}
          onMouseDown={(e) => {
            // Keep focus + selection intact and stop the global menu closer.
            e.stopPropagation();
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <div className="ctx-item" onMouseDown={(e) => runMenuAction(e, doCopy)}>
            复制<span className="ctx-key">Ctrl+C</span>
          </div>
          <div className="ctx-item" onMouseDown={(e) => runMenuAction(e, () => void openPaste())}>
            粘贴<span className="ctx-key">Ctrl+V</span>
          </div>
          <div className="ctx-sep" />
          <div className="ctx-item" onMouseDown={(e) => runMenuAction(e, doSelectAll)}>
            全选<span className="ctx-key">Ctrl+A</span>
          </div>
          <div className="ctx-item" onMouseDown={(e) => runMenuAction(e, doClear)}>
            清屏<span className="ctx-key">Ctrl+L</span>
          </div>
        </div>
      )}
      {pasteText !== null && (
        <PasteDialog
          text={pasteText}
          onPaste={(text) => sendText(text)}
          onNewPage={(text) => {
            const first = text.split("\n").find((l) => l.trim() !== "") ?? "粘贴内容";
            const name = first.trim().slice(0, 12) || "粘贴内容";
            // Only stage it: the user picks how to send it from the panel.
            useStore.getState().addSendPage(name, text);
          }}
          onClose={() => setPasteText(null)}
        />
      )}
    </div>
  );
}
