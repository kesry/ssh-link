import type { SessionInfo } from "../types";

export function StatusBar({
  session,
  hostCount,
}: {
  session: SessionInfo | null;
  hostCount: number;
}) {
  return (
    <footer className="status-bar">
      <div className="status-left">
        {session ? (
          <>
            <span className={`status-pill ${session.status}`}>{session.status}</span>
            <span>
              {session.user}@{session.host}:{session.port}
            </span>
          </>
        ) : (
          <span>Ready</span>
        )}
      </div>
      <div className="status-right">
        <span>{hostCount} host{hostCount === 1 ? "" : "s"}</span>
        <span className="status-sep">·</span>
        <span>UTF-8</span>
        <span className="status-sep">·</span>
        <span>xterm-256color</span>
      </div>
    </footer>
  );
}
