import type { SessionInfo } from "../types";
import { clearTerminal, copySelection } from "./TerminalView";
import { useStore } from "../store";
import { Icon } from "./Icon";

const statusColor: Record<SessionInfo["status"], string> = {
  connecting: "#d29922",
  connected: "#3fb950",
  error: "#f85149",
  closed: "#6e7681",
};

export function TabBar({
  sessions,
  activeId,
  latencyMs,
  onSelect,
  onClose,
}: {
  sessions: SessionInfo[];
  activeId: string | null;
  latencyMs: number;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
}) {
  const activeSession = sessions.find((s) => s.id === activeId) ?? null;
  const disconnected = activeSession?.status === "closed" || activeSession?.status === "error";
  const recording = useStore((s) => s.recording);
  const startRecording = useStore((s) => s.startRecording);
  const stopRecording = useStore((s) => s.stopRecording);
  const saveRecording = useStore((s) => s.saveRecording);

  const recActive = recording.active;

  return (
    <div className="tab-bar">
      <div className="tabs">
        {sessions.map((s) => (
          <div
            key={s.id}
            className={`tab ${s.id === activeId ? "active" : ""}`}
            onClick={() => onSelect(s.id)}
          >
            <span className="tab-dot" style={{ background: statusColor[s.status] }} />
            <span className="tab-title">{s.name || `${s.user}@${s.host}`}</span>
            <button
              className="tab-close"
              onClick={(e) => {
                e.stopPropagation();
                onClose(s.id);
              }}
            >
              ×
            </button>
          </div>
        ))}
      </div>
      {activeId && (
        <div className="tab-tools">
          <span className="latency" title="延迟">
            {latencyMs ? `${latencyMs}ms` : "—"}
          </span>
          <button
            className="icon-btn tab-tool"
            title="SSH 隧道（端口转发）"
            disabled={!activeSession || activeSession.status !== "connected"}
            onClick={() => activeId && useStore.getState().openTunnel(activeId)}
          >
            <Icon name="tunnel" size={13} />
          </button>
          <button
            className="icon-btn tab-tool"
            title="断开连接"
            disabled={disconnected}
            onClick={() => activeId && void useStore.getState().disconnectSession(activeId)}
          >
            <Icon name="plug" size={13} />
          </button>
          <button
            className="icon-btn tab-tool"
            title="重新连接"
            disabled={!disconnected}
            onClick={() => activeId && void useStore.getState().reconnectSession(activeId)}
          >
            <Icon name="refresh" size={13} />
          </button>
          <button
            className="icon-btn tab-tool"
            title="搜索会话内容"
            onClick={() => useStore.getState().setSearchOpen(!useStore.getState().searchOpen)}
          >
            <Icon name="search" size={13} />
          </button>
          <button
            className={`record-btn ${recActive ? "on" : ""}`}
            title={recActive ? "停止录屏并保存" : "开始录屏"}
            onClick={() => {
              if (recActive) {
                stopRecording();
                void saveRecording();
              } else {
                startRecording();
              }
            }}
          >
            {recActive ? "录屏中" : "录屏"}
          </button>
          <button className="icon-btn tab-tool" title="复制选中" onClick={() => copySelection(activeId)}>
            <Icon name="copy" size={13} />
          </button>
          <button className="icon-btn tab-tool" title="清屏" onClick={() => clearTerminal(activeId)}>
            <Icon name="clear" size={13} />
          </button>
        </div>
      )}
    </div>
  );
}