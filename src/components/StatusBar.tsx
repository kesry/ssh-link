import { useEffect, useState } from "react";
import type { SessionInfo } from "../types";
import { formatClock } from "../format";
import { useStore } from "../store";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";

/** Format host:port, wrapping IPv6 literals in brackets. */
function hostPort(host: string, port: number): string {
  const h = host.includes(":") ? `[${host}]` : host;
  return `${h}:${port}`;
}

export function StatusBar({
  session,
  rxRate,
  txRate,
  hostCount,
}: {
  session: SessionInfo | null;
  rxRate: number;
  txRate: number;
  hostCount: number;
}) {
  const [now, setNow] = useState(new Date());
  const transfer = useStore((s) => s.transfer);

  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(t);
  }, []);

  const connected = session?.status === "connected";
  const pct = transfer && transfer.total > 0 ? (transfer.done / transfer.total) * 100 : 0;

  const copyEndpoint = () => {
    if (!session) return;
    const target = hostPort(session.host, session.port);
    writeText(target).catch(() => void navigator.clipboard.writeText(target).catch(() => undefined));
  };

  return (
    <footer className="status-bar">
      <div className="status-left">
        <span className={`status-dot ${connected ? "on" : "off"}`} />
        <span>{connected ? "已连接" : session ? session.status : "就绪"}</span>
        {session && (
          <>
            <span className="status-sep">·</span>
            <span
              className="status-endpoint"
              title={`点击复制 ${hostPort(session.host, session.port)}`}
              onClick={copyEndpoint}
            >
              {session.name}
              <span className="status-port">{hostPort(session.host, session.port)}</span>
            </span>
          </>
        )}
        {transfer && (
          <>
            <span className="status-sep">·</span>
            <span className={`xfer ${transfer.active ? "on" : "done"}`}>
              <span className="xfer-icon">{transfer.active ? "⬆" : "✓"}</span>
              <span>
                {transfer.label} {transfer.done}/{transfer.total}
                {transfer.detail ? ` · ${transfer.detail}` : ""}
              </span>
              <span className="xfer-bar">
                <span className="xfer-fill" style={{ width: `${pct}%` }} />
              </span>
            </span>
          </>
        )}
      </div>
      <div className="status-right">
        <span>{hostCount} 主机</span>
        <span className="status-sep">·</span>
        <span className="rx">接收 {formatRateShort(rxRate)}</span>
        <span className="tx">发送 {formatRateShort(txRate)}</span>
        <span className="status-sep">·</span>
        <span>{formatClock(now)}</span>
      </div>
    </footer>
  );
}

function formatRateShort(bps: number): string {
  if (!bps) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let v = bps;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(0)} ${units[i]}`;
}
