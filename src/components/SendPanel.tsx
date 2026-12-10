import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";

const LINE_HEIGHT = 20;

function hexToBytes(hex: string): Uint8Array {
  const clean = hex.replace(/[^0-9a-fA-F]/g, "");
  const bytes = new Uint8Array(Math.floor(clean.length / 2));
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

/** 0 = 未发送, 1 = 正在发送, 2 = 已发送 */
type DotState = 0 | 1 | 2;

export function SendPanel() {
  const activeId = useStore((s) => s.activeId);
  const [payload, setPayload] = useState("");
  const [mode, setMode] = useState<"text" | "hex">("text");
  const [intervalSec, setIntervalSec] = useState(1);
  const [autoMode, setAutoMode] = useState(false);
  const [running, setRunning] = useState(false);
  const [dots, setDots] = useState<DotState[]>([]);

  const cursorRef = useRef(0);
  const timerRef = useRef<number | null>(null);
  const gutterRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  const lines = useMemo(
    () => (mode === "hex" ? [payload] : payload.split("\n")),
    [payload, mode],
  );
  const total = lines.length;

  const stopAuto = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setRunning(false);
  };

  // Editing the payload / switching mode restarts the progress.
  useEffect(() => {
    cursorRef.current = 0;
    setDots(new Array(total).fill(0) as DotState[]);
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setRunning(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [payload, mode]);

  useEffect(() => () => stopAuto(), []);
  useEffect(() => {
    if (!activeId) stopAuto();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId]);

  const bytesFor = (i: number): Uint8Array => {
    if (mode === "hex") {
      const raw = hexToBytes(payload);
      const out = new Uint8Array(raw.length + 1);
      out.set(raw);
      out[raw.length] = 0x0a;
      return out;
    }
    const line = lines[i] ?? "";
    return new TextEncoder().encode(line.endsWith("\r") ? line : `${line}\n`);
  };

  const sendLine = (i: number): void => {
    if (!activeId || i < 0 || i >= total) return;
    setDots((prev) => prev.map((_, j) => (j < i ? 2 : j === i ? 1 : 0)) as DotState[]);
    void api.sessionWrite(activeId, bytesFor(i));
  };

  const markAllDone = () => setDots((prev) => prev.map(() => 2) as DotState[]);

  const sendOne = () => {
    if (!activeId) return;
    let i = cursorRef.current;
    if (i >= total) i = 0;
    sendLine(i);
    cursorRef.current = i + 1;
    // When the last line was just sent, it is now complete.
    if (cursorRef.current >= total) markAllDone();
  };

  const startAuto = () => {
    if (!activeId) return;
    cursorRef.current = 0;
    setRunning(true);
    setDots(new Array(total).fill(0) as DotState[]);
    const tick = () => {
      const i = cursorRef.current;
      if (i >= total) {
        markAllDone();
        if (timerRef.current !== null) {
          window.clearInterval(timerRef.current);
          timerRef.current = null;
        }
        setRunning(false);
        return;
      }
      sendLine(i);
      cursorRef.current = i + 1;
      if (cursorRef.current >= total) markAllDone();
    };
    tick();
    timerRef.current = window.setInterval(tick, Math.max(0.1, intervalSec) * 1000);
  };

  const onSend = () => {
    if (!activeId) return;
    if (!autoMode) {
      sendOne();
      return;
    }
    if (running) stopAuto();
    else startAuto();
  };

  const syncScroll = () => {
    if (gutterRef.current && textareaRef.current) {
      gutterRef.current.scrollTop = textareaRef.current.scrollTop;
    }
  };

  const sentCount = dots.filter((d) => d === 2).length;

  return (
    <div className="send-panel">
      <div className="send-head">
        <div className="segmented small" role="radiogroup" aria-label="发送方式">
          <button
            role="radio"
            aria-checked={!autoMode}
            className={!autoMode ? "active" : ""}
            onClick={() => {
              stopAuto();
              setAutoMode(false);
            }}
          >
            手动
          </button>
          <button
            role="radio"
            aria-checked={autoMode}
            className={autoMode ? "active" : ""}
            onClick={() => setAutoMode(true)}
          >
            自动
          </button>
        </div>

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
            value={intervalSec}
            onChange={(e) => setIntervalSec(Number(e.target.value) || 1)}
          />
          <span>s</span>
        </label>

        <button className="btn" disabled={!activeId} onClick={onSend}>
          {autoMode && running ? "停止" : "发送"}
        </button>

        <span className="send-target">
          目标：当前会话
          {total > 0 && ` · ${sentCount}/${total} 行`}
        </span>
      </div>

      <div className="send-editor">
        <div className="send-gutter" ref={gutterRef} style={{ lineHeight: `${LINE_HEIGHT}px` }}>
          {lines.map((_, i) => (
            <div className="send-gutter-line" key={i} style={{ height: LINE_HEIGHT }}>
              <span
                className={`send-dot ${
                  dots[i] === 1 ? "active" : dots[i] === 2 ? "done" : ""
                }`}
              />
            </div>
          ))}
        </div>
        <textarea
          ref={textareaRef}
          className="send-textarea"
          wrap="off"
          value={payload}
          onChange={(e) => setPayload(e.target.value)}
          onScroll={syncScroll}
          placeholder={"每行一条命令，发送时自动补回车。\n例如：\nls -l /dev | grep net\ndf -h"}
          spellCheck={false}
        />
      </div>
    </div>
  );
}
