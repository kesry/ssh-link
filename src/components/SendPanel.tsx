import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";

function hexToBytes(hex: string): Uint8Array {
  const clean = hex.replace(/[^0-9a-fA-F]/g, "");
  const bytes = new Uint8Array(Math.floor(clean.length / 2));
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

/** Split payload into lines; each line gets a trailing newline if missing. */
function toLines(payload: string, mode: "text" | "hex"): Uint8Array[] {
  if (mode === "hex") {
    const raw = hexToBytes(payload);
    if (raw.length === 0) return [];
    // hex mode sends one frame, still newline-terminated
    const withNl = new Uint8Array(raw.length + 1);
    withNl.set(raw);
    withNl[raw.length] = 0x0a;
    return [withNl];
  }
  return payload
    .split(/\r?\n/)
    .filter((line, idx, arr) => line.length > 0 || idx < arr.length - 1)
    .map((line) => new TextEncoder().encode(line.endsWith("\r") ? line : `${line}\n`));
}

export function SendPanel() {
  const activeId = useStore((s) => s.activeId);
  const [payload, setPayload] = useState("");
  const [mode, setMode] = useState<"text" | "hex">("text");
  const [interval, setIntervalSec] = useState(1);
  const [auto, setAuto] = useState(false);
  const [progress, setProgress] = useState({ sent: 0, total: 0 });

  const linesRef = useRef<Uint8Array[]>([]);
  const indexRef = useRef(0);
  const timerRef = useRef<number | null>(null);

  const stopAuto = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setAuto(false);
  };

  /** Send the next single line; returns false when everything was sent. */
  const sendNextLine = (): boolean => {
    if (!activeId) return false;
    const lines = linesRef.current;
    if (indexRef.current >= lines.length) return false;
    void api.sessionWrite(activeId, lines[indexRef.current]);
    indexRef.current += 1;
    setProgress({ sent: indexRef.current, total: lines.length });
    return indexRef.current < lines.length;
  };

  const startWith = () => {
    const lines = toLines(payload, mode);
    linesRef.current = lines;
    indexRef.current = 0;
    setProgress({ sent: 0, total: lines.length });
    return lines.length > 0;
  };

  // One click = send exactly one line (newline auto-appended).
  const sendOnce = () => {
    if (!activeId) return;
    if (indexRef.current === 0 || indexRef.current >= linesRef.current.length) {
      if (!startWith()) return;
    }
    if (!sendNextLine()) {
      indexRef.current = 0;
    }
  };

  // Auto send: send remaining lines one by one, then stop (no repeat).
  const toggleAuto = () => {
    if (auto) {
      stopAuto();
      return;
    }
    if (!activeId) return;
    if (!startWith()) return;
    setAuto(true);
    timerRef.current = window.setInterval(() => {
      if (!sendNextLine()) {
        stopAuto();
      }
    }, Math.max(0.1, interval) * 1000);
  };

  useEffect(() => () => stopAuto(), []);
  useEffect(() => {
    if (!activeId) stopAuto();
  }, [activeId]);

  const remaining = Math.max(0, progress.total - progress.sent);

  return (
    <div className="send-panel">
      <div className="send-head">
        <span className="send-title">发送</span>
        <div className="send-options">
          <div className="segmented small">
            <button className={mode === "text" ? "active" : ""} onClick={() => setMode("text")}>
              文本
            </button>
            <button className={mode === "hex" ? "active" : ""} onClick={() => setMode("hex")}>
              Hex
            </button>
          </div>
          <label className="send-opt">
            间隔
            <input
              type="number"
              min={0.1}
              step={0.1}
              value={interval}
              onChange={(e) => setIntervalSec(Number(e.target.value) || 1)}
            />
            <span>s</span>
          </label>
          <span className="send-target">
            目标：当前会话
            {progress.total > 0 && ` · ${progress.sent}/${progress.total} 行，剩 ${remaining}`}
          </span>
          <button className="btn primary" disabled={!activeId} onClick={sendOnce}>
            发送
          </button>
          <button
            className={`btn ${auto ? "danger-outline" : ""}`}
            disabled={!activeId}
            onClick={toggleAuto}
          >
            {auto ? "停止" : "自动发送"}
          </button>
        </div>
      </div>
      <textarea
        className="send-input"
        value={payload}
        onChange={(e) => {
          setPayload(e.target.value);
          linesRef.current = [];
          indexRef.current = 0;
          setProgress({ sent: 0, total: 0 });
          stopAuto();
        }}
        placeholder={"每行一条命令，发送时自动补回车。\n例如：\nls -l /dev | grep net\ndf -h"}
        spellCheck={false}
      />
    </div>
  );
}
