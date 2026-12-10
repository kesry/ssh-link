import type { SessionInfo } from "../types";
import { clearTerminal, copySelection } from "./TerminalView";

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
          <button className="icon-btn" title="复制选中" onClick={() => copySelection(activeId)}>
            复制
          </button>
          <button className="icon-btn" title="清屏" onClick={() => clearTerminal(activeId)}>
            清屏
          </button>
        </div>
      )}
    </div>
  );
}
