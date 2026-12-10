import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api, onSessionData, onSessionStatus } from "../api";
import type { SessionInfo } from "../types";

const theme = {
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

const registry = new Map<string, Terminal>();

export function clearTerminal(id: string) {
  registry.get(id)?.clear();
}

export function copySelection(id: string) {
  const t = registry.get(id);
  if (!t) return;
  const sel = t.getSelection();
  if (sel) void navigator.clipboard.writeText(sel);
}

export function focusTerminal(id: string) {
  registry.get(id)?.focus();
}

export function TerminalView({ session }: { session: SessionInfo }) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sessionId = session.id;

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const term = new Terminal({
      cursorBlink: true,
      fontSize: 13,
      fontFamily:
        "'JetBrains Mono', 'Fira Code', Menlo, Consolas, 'Courier New', monospace",
      theme,
      scrollback: 10000,
      convertEol: false,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(container);
    try {
      fit.fit();
    } catch {
      /* not laid out yet */
    }
    term.focus();
    registry.set(sessionId, term);

    let disposed = false;
    const dataSub = term.onData((data) => {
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
      term.dispose();
    };
  }, [sessionId]);

  return (
    <div className="terminal-pane">
      <div className="terminal" ref={containerRef} />
      {session.status === "connecting" && (
        <div className="terminal-overlay">
          <div className="spinner" />
          <span>连接 {session.user}@{session.host}…</span>
        </div>
      )}
      {session.status === "error" && (
        <div className="terminal-overlay error">
          <span>⚠ {session.message || "连接失败"}</span>
        </div>
      )}
    </div>
  );
}
