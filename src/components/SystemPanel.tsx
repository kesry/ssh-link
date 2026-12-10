import { useStore } from "../store";
import { formatBytes, formatRate, formatUptime } from "../format";

function Gauge({
  percent,
  color,
}: {
  percent: number;
  color: string;
}) {
  const p = Math.max(0, Math.min(100, percent || 0));
  const r = 26;
  const c = 2 * Math.PI * r;
  const offset = c * (1 - p / 100);
  return (
    <div className="gauge">
      <svg width="64" height="64" viewBox="0 0 64 64">
        <circle cx="32" cy="32" r={r} fill="none" stroke="#21262d" strokeWidth="6" />
        <circle
          cx="32"
          cy="32"
          r={r}
          fill="none"
          stroke={color}
          strokeWidth="6"
          strokeLinecap="round"
          strokeDasharray={c}
          strokeDashoffset={offset}
          transform="rotate(-90 32 32)"
        />
      </svg>
      <div className="gauge-label">
        {Math.round(p)}
        <small>%</small>
      </div>
    </div>
  );
}

function Bar({ percent, color }: { percent: number; color: string }) {
  const p = Math.max(0, Math.min(100, percent || 0));
  return (
    <div className="bar">
      <div className="bar-fill" style={{ width: `${p}%`, background: color }} />
    </div>
  );
}

export function SystemPanel() {
  const m = useStore((s) => s.metrics);

  if (!m) {
    return (
      <aside className="syspanel">
        <div className="sys-empty">等待连接…</div>
      </aside>
    );
  }

  return (
    <aside className="syspanel">
      <section className="card">
        <header className="card-head">
          <span>🖥 系统</span>
          <span className="card-meta">运行时长 {formatUptime(m.uptime)}</span>
        </header>
        <div className="kv-grid">
          <div><span>主机</span><b>{m.hostname || "—"}</b></div>
          <div><span>架构</span><b>{m.arch || "—"}</b></div>
          <div><span>系统</span><b className="ellipsis">{m.os || "—"}</b></div>
          <div><span>内核</span><b className="ellipsis">{m.kernel || "—"}</b></div>
        </div>
      </section>

      <section className="card">
        <header className="card-head">
          <span>⚙ CPU</span>
          <span className="card-meta">{m.cpuCount} 核</span>
        </header>
        <div className="gauge-row">
          <Gauge percent={m.cpuPercent} color="#3fb950" />
          <div className="gauge-info">
            <div className="gauge-title">平均使用率</div>
            <div className="gauge-value" style={{ color: "#3fb950" }}>
              {m.cpuPercent.toFixed(1)}%
            </div>
            <div className="gauge-sub">
              用户 {m.userPercent.toFixed(0)}% · 内核 {m.sysPercent.toFixed(0)}% · 等待{" "}
              {m.iowaitPercent.toFixed(0)}%
            </div>
          </div>
        </div>
      </section>

      <section className="card">
        <header className="card-head">
          <span>▤ 内存</span>
        </header>
        <div className="gauge-row">
          <Gauge percent={m.memPercent} color="#d29922" />
          <div className="gauge-info">
            <div className="gauge-title">物理内存</div>
            <div className="gauge-value" style={{ color: "#d29922" }}>
              {m.memPercent.toFixed(1)}%
            </div>
            <div className="gauge-sub">
              {formatBytes(m.memUsed)} / {formatBytes(m.memTotal)}
            </div>
          </div>
        </div>
        <div className="swap-row">
          <span>交换分区</span>
          <span className="swap-pct">{m.swapPercent.toFixed(0)}%</span>
          <span className="swap-val">
            {formatBytes(m.swapUsed)} / {formatBytes(m.swapTotal)}
          </span>
        </div>
        <Bar percent={m.swapPercent} color="#58a6ff" />
      </section>

      <section className="card">
        <header className="card-head">
          <span>🌐 网络</span>
        </header>
        <div className="net-row">
          <span className="net-iface">{m.netIface || "—"}</span>
          <span className="net-up">↑ {formatRate(m.rxRate)}</span>
          <span className="net-down">↓ {formatRate(m.txRate)}</span>
        </div>
      </section>

      <section className="card">
        <header className="card-head">
          <span>💾 磁盘</span>
        </header>
        <div className="disks">
          {m.disks.map((d) => (
            <div className="disk" key={d.mount}>
              <div className="disk-head">
                <span className="disk-mount">{d.mount}</span>
                <span className="disk-pct">{Math.round(d.percent)}%</span>
              </div>
              <Bar percent={d.percent} color={d.percent > 85 ? "#f85149" : "#3fb950"} />
              <div className="disk-sub">
                {formatBytes(d.used)} / {formatBytes(d.total)}
              </div>
            </div>
          ))}
          {m.disks.length === 0 && <div className="disk-empty">—</div>}
        </div>
      </section>
    </aside>
  );
}
