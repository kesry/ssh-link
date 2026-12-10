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

export function SendPanel() {
  const activeId = useStore((s) => s.activeId);
  const [payload, setPayload] = useState("1");
  const [mode, setMode] = useState<"text" | "hex">("text");
  const [interval, setInterval] = useState(1);
  const [count, setCount] = useState(1);
  const [auto, setAuto] = useState(false);

  const sendOnce = () => {
    if (!activeId) return;
    const bytes = mode === "hex" ? hexToBytes(payload) : new TextEncoder().encode(payload);
    if (bytes.length === 0) return;
    for (let i = 0; i < Math.max(1, count); i++) void api.sessionWrite(activeId, bytes);
  };

  const sendRef = useRef(sendOnce);
  sendRef.current = sendOnce;

  useEffect(() => {
    if (!auto) return;
    const ms = Math.max(0.1, interval) * 1000;
    const id = window.setInterval(() => sendRef.current(), ms);
    return () => clearInterval(id);
  }, [auto, interval]);

  return (
    <div className="send-panel">
      <div className="send-head">
        <span className="send-title">发送</span>
        <div className="send-options">
          <div className="segmented small">
            <button
              className={mode === "text" ? "active" : ""}
              onClick={() => setMode("text")}
              title="文本"
            >
              文本
            </button>
            <button
              className={mode === "hex" ? "active" : ""}
              onClick={() => setMode("hex")}
              title="十六进制"
            >
              Hex
            </button>
          </div>
          <label className="send-opt">
            计数
            <input
              type="number"
              min={1}
              value={count}
              onChange={(e) => setCount(Number(e.target.value) || 1)}
            />
          </label>
          <label className="send-opt">
            间隔
            <input
              type="number"
              min={0.1}
              step={0.1}
              value={interval}
              onChange={(e) => setInterval(Number(e.target.value) || 1)}
            />
            <span>s</span>
          </label>
          <span className="send-target">目标：当前会话</span>
          <button className="btn primary" disabled={!activeId} onClick={sendOnce}>
            发送
          </button>
          <button
            className={`btn ${auto ? "danger-outline" : ""}`}
            disabled={!activeId}
            onClick={() => setAuto((a) => !a)}
          >
            {auto ? "停止" : "自动发送"}
          </button>
        </div>
      </div>
      <textarea
        className="send-input"
        value={payload}
        onChange={(e) => setPayload(e.target.value)}
        placeholder="输入要发送的内容…"
        spellCheck={false}
      />
    </div>
  );
}
