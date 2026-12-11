import { useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api } from "../api";
import { useStore } from "../store";
import type { RecordingInfo } from "../types";
import { formatBytes, formatDate } from "../format";

/** One asciicast v2 event: [time, "o"|"i", data]. */
type CastEvent = [number, string, string];

const playerTheme = {
  background: "#0d1117",
  foreground: "#e6edf3",
  cursor: "#58a6ff",
  selectionBackground: "#264f78",
  black: "#161b22",
  red: "#ff7b72",
  green: "#3fb950",
  yellow: "#d29922",
  blue: "#58a6ff",
  magenta: "#bc8cff",
  cyan: "#39c5cf",
  white: "#b1bac4",
};

/** Parse asciicast v2 content into header + events. */
function parseCast(text: string): { width: number; height: number; events: CastEvent[] } {
  const lines = text.split("\n").filter((l) => l.trim());
  let width = 100;
  let height = 30;
  const events: CastEvent[] = [];
  lines.forEach((line, idx) => {
    try {
      const parsed = JSON.parse(line);
      if (idx === 0 && !Array.isArray(parsed)) {
        width = parsed.width ?? width;
        height = parsed.height ?? height;
        return;
      }
      if (Array.isArray(parsed) && parsed.length >= 3) {
        events.push([Number(parsed[0]) || 0, String(parsed[1]), String(parsed[2])]);
      }
    } catch {
      /* skip malformed line */
    }
  });
  return { width, height, events };
}

/** Decode base64 output events into UTF-8 text (playback is best-effort). */
function decodeOutput(data: string): string {
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    return new TextDecoder().decode(bytes);
  } catch {
    return "";
  }
}

export function RecordingPlayer() {
  const [list, setList] = useState<RecordingInfo[] | null>(null);
  const [playing, setPlaying] = useState<{ info: RecordingInfo; cast: string } | null>(null);
  const [error, setError] = useState("");
  const theme = useStore((s) => s.theme);

  useEffect(() => {
    void api
      .listRecordings()
      .then(setList)
      .catch((e) => {
        setError(String(e));
        setList([]);
      });
  }, []);

  const remove = async (info: RecordingInfo) => {
    const ok = await useStore.getState().ask({
      kind: "confirm",
      title: "删除录屏",
      message: `确定删除「${info.name}」？此操作不可恢复。`,
    });
    if (ok !== true) return;
    try {
      await api.deleteRecording(info.path);
      setList((prev) => (prev ? prev.filter((x) => x.path !== info.path) : prev));
    } catch (e) {
      setError(String(e));
    }
  };

  const play = async (info: RecordingInfo) => {
    try {
      const cast = await api.readRecording(info.path);
      setPlaying({ info, cast });
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={() => useStore.getState().closeRecordingPlayer()}>
      <div
        className={`dialog recording-dialog ${playing ? "wide" : ""}`}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <header className="dialog-header">
          <h2>{playing ? `回放 · ${playing.info.name}` : "选择录屏"}</h2>
          <button className="icon-btn" onClick={() => useStore.getState().closeRecordingPlayer()} title="关闭"><Icon name="close" size={12} /></button>
        </header>

        {!playing && (
          <div className="dialog-body recording-body">
            {error && <div className="settings-error">{error}</div>}
            {list === null && <div className="recording-empty">加载中…</div>}
            {list !== null && list.length === 0 && (
              <div className="recording-empty">
                还没有录屏。连接会话后点击标签栏的「⏺ 录屏」开始录制。
              </div>
            )}
            {list !== null && list.length > 0 && (
              <div className="recording-list">
                {list.map((r) => (
                  <div className="recording-item" key={r.path}>
                    <button className="recording-main" onClick={() => void play(r)} title={r.name}>
                      <span className="recording-name ellipsis">{r.name}</span>
                      <span className="recording-meta">
                        {formatBytes(r.size)} · {formatDate(r.modified)}
                      </span>
                      <span className="recording-play"><Icon name="play" size={12} /></span>
                    </button>
                    <button
                      className="recording-del"
                      title="删除该录屏"
                      onClick={() => void remove(r)}
                    >
                      <Icon name="close" size={11} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {playing && (
          <div className="dialog-body recording-body">
            <Player cast={playing.cast} dark={theme === "dark"} />
          </div>
        )}

        <footer className="dialog-footer">
          {playing && (
            <button className="btn ghost" onClick={() => setPlaying(null)}>
              返回列表
            </button>
          )}
          <button className="btn primary" onClick={() => useStore.getState().closeRecordingPlayer()}>
            关闭
          </button>
        </footer>
      </div>
    </div>
  );
}

/** Replays an asciicast recording in an xterm instance. */
function Player({ cast, dark }: { cast: string; dark: boolean }) {
  const hostRef = useRef<HTMLDivElement>(null);
  const [progress, setProgress] = useState(0);
  const [speed, setSpeed] = useState(1);
  const [playing, setPlaying] = useState(true);
  const timerRef = useRef<number | null>(null);
  const termRef = useRef<Terminal | null>(null);
  const eventsRef = useRef<CastEvent[]>([]);
  const idxRef = useRef(0);
  const startRef = useRef(0);

  // Set up terminal + parse once per recording.
  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const { width, height, events } = parseCast(cast);
    eventsRef.current = events;
    idxRef.current = 0;

    const term = new Terminal({
      cols: Math.max(40, Math.min(width, 160)),
      rows: Math.max(12, Math.min(height, 48)),
      fontSize: 12,
      fontFamily: "'JetBrains Mono', Menlo, Consolas, monospace",
      theme: playerTheme,
      scrollback: 5000,
      disableStdin: true,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    try {
      fit.fit();
    } catch {
      /* ignore */
    }
    termRef.current = term;
    startRef.current = performance.now();

    const tick = () => {
      const events = eventsRef.current;
      const elapsed = ((performance.now() - startRef.current) / 1000) * speed;
      while (idxRef.current < events.length && events[idxRef.current][0] <= elapsed) {
        const [, type, data] = events[idxRef.current];
        if (type === "o") term.write(decodeOutput(data));
        idxRef.current++;
      }
      setProgress(events.length ? idxRef.current / events.length : 0);
      if (idxRef.current >= events.length) {
        setPlaying(false);
        if (timerRef.current !== null) {
          window.clearInterval(timerRef.current);
          timerRef.current = null;
        }
      }
    };
    timerRef.current = window.setInterval(tick, 60);

    return () => {
      if (timerRef.current !== null) window.clearInterval(timerRef.current);
      timerRef.current = null;
      term.dispose();
      termRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cast]);

  const restart = () => {
    const term = termRef.current;
    if (!term) return;
    term.reset();
    idxRef.current = 0;
    startRef.current = performance.now();
    setProgress(0);
    setPlaying(true);
    if (timerRef.current !== null) window.clearInterval(timerRef.current);
    timerRef.current = window.setInterval(() => {
      const events = eventsRef.current;
      const elapsed = ((performance.now() - startRef.current) / 1000) * speed;
      while (idxRef.current < events.length && events[idxRef.current][0] <= elapsed) {
        const [, type, data] = events[idxRef.current];
        if (type === "o") term.write(decodeOutput(data));
        idxRef.current++;
      }
      setProgress(events.length ? idxRef.current / events.length : 0);
      if (idxRef.current >= events.length) {
        setPlaying(false);
        if (timerRef.current !== null) {
          window.clearInterval(timerRef.current);
          timerRef.current = null;
        }
      }
    }, 60);
  };

  return (
    <div className="recording-player">
      <div className="recording-stage" ref={hostRef} data-dark={dark} />
      <div className="recording-controls">
        <button className="btn ghost" onClick={restart}>
          <Icon name="refresh" size={12} /> 重新播放
        </button>
        <span className="recording-status">{playing ? "播放中" : "已结束"}</span>
        <div className="recording-bar">
          <div className="recording-fill" style={{ width: `${Math.round(progress * 100)}%` }} />
        </div>
        <span className="recording-speed">
          速度
          {[0.5, 1, 2, 4].map((s) => (
            <button
              key={s}
              className={`seg-chip ${speed === s ? "active" : ""}`}
              onClick={() => setSpeed(s)}
            >
              {s}x
            </button>
          ))}
        </span>
      </div>
    </div>
  );
}