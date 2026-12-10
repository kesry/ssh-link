import type { SessionInfo } from "../types";

const statusColor: Record<SessionInfo["status"], string> = {
  connecting: "#d29922",
  connected: "#3fb950",
  error: "#f85149",
  closed: "#6e7681",
};

export function TabBar({
  sessions,
  activeId,
  onSelect,
  onClose,
}: {
  sessions: SessionInfo[];
  activeId: string | null;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
}) {
  if (sessions.length === 0) return null;

  return (
    <div className="tab-bar">
      {sessions.map((s) => (
        <div
          key={s.id}
          className={`tab ${s.id === activeId ? "active" : ""}`}
          onClick={() => onSelect(s.id)}
        >
          <span
            className="tab-dot"
            style={{ background: statusColor[s.status] }}
            title={s.status}
          />
          <span className="tab-title">{s.name || `${s.user}@${s.host}`}</span>
          <button
            className="tab-close"
            title="Close session"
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
  );
}
