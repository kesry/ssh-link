import { useEffect, useMemo, useState } from "react";
import { useStore } from "../store";
import { formatBytes, formatRate, formatUptime } from "../format";
import { Dropdown } from "./Dropdown";
import { Icon, type IconName } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";
import type { LsblkRow, Metrics } from "../types";

function Gauge({ percent, color }: { percent: number; color: string }) {
  const p = Math.max(0, Math.min(100, percent || 0));
  const r = 26;
  const c = 2 * Math.PI * r;
  const offset = c * (1 - p / 100);
  return (
    <div className="gauge">
      <svg width="64" height="64" viewBox="0 0 64 64">
        <circle cx="32" cy="32" r={r} fill="none" stroke="var(--border-subtle)" strokeWidth="6" />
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

const COLLAPSE_KEY = "ssh-link-sys-collapsed";

function readCollapsed(): Record<string, boolean> {
  try {
    const v = JSON.parse(localStorage.getItem(COLLAPSE_KEY) || "{}");
    return v && typeof v === "object" ? (v as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

/**
 * Collapsible panel card. The collapsed flag is remembered per card so the
 * system panel keeps the user's layout between sessions.
 */
function Card({
  id,
  title,
  icon,
  meta,
  actions,
  children,
}: {
  id: string;
  title: string;
  icon?: IconName;
  meta?: React.ReactNode;
  actions?: React.ReactNode;
  children: React.ReactNode;
}) {
  const [collapsed, setCollapsed] = useState<boolean>(() => Boolean(readCollapsed()[id]));

  const toggle = () => {
    setCollapsed((prev) => {
      const next = !prev;
      const map = readCollapsed();
      map[id] = next;
      localStorage.setItem(COLLAPSE_KEY, JSON.stringify(map));
      return next;
    });
  };

  return (
    <section className={`card ${collapsed ? "collapsed" : ""}`}>
      <header className="card-head">
        <button className="card-toggle" onClick={toggle} title={collapsed ? "展开" : "折叠"}>
          <Icon name={collapsed ? "chevron-right" : "chevron-down"} size={12} />
          <span className="card-title">
            {icon ? <Icon name={icon} size={13} /> : null} {title}
          </span>
        </button>
        <span className="card-head-right">
          {meta}
          {actions}
        </span>
      </header>
      {!collapsed && <div className="card-content">{children}</div>}
    </section>
  );
}

const PARTS_KEY = "ssh-link-disk-parts";

function readPartOverrides(): Record<string, boolean> {
  try {
    const v = JSON.parse(localStorage.getItem(PARTS_KEY) || "{}");
    return v && typeof v === "object" ? (v as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

/** Partitions hidden by default: unmounted ones and loop devices. */
function defaultVisible(r: LsblkRow): boolean {
  if (!r.mountpoint) return false;
  return !r.name.startsWith("loop");
}

export function SystemPanel() {
  const m = useStore((s) => s.metrics);
  const [netIface, setNetIface] = useState("");
  const [overrides, setOverrides] = useState<Record<string, boolean>>(() => readPartOverrides());
  const [partsOpen, setPartsOpen] = useExclusiveMenu("sys-parts");
  const [partsPos, setPartsPos] = useState<{ top: number; right: number } | null>(null);

  // Fall back to "全部" when the selected interface disappears.
  useEffect(() => {
    if (netIface && m && !m.net.some((n) => n.name === netIface)) setNetIface("");
  }, [m, netIface]);

  const allRows: LsblkRow[] = useMemo(() => m?.lsblk ?? [], [m]);

  const setOverride = (name: string, visible: boolean) => {
    setOverrides((prev) => {
      const next = { ...prev, [name]: visible };
      localStorage.setItem(PARTS_KEY, JSON.stringify(next));
      return next;
    });
  };

  const resetOverrides = () => {
    setOverrides({});
    localStorage.removeItem(PARTS_KEY);
  };

  /** Resolve whether a row should be rendered. */
  const isVisible = (r: LsblkRow): boolean => {
    const forced = overrides[r.name];
    return forced === undefined ? defaultVisible(r) : forced;
  };

  if (!m) {
    return (
      <aside className="syspanel">
        <div className="sys-empty">等待连接…</div>
      </aside>
    );
  }

  const selected = netIface ? m.net.find((n) => n.name === netIface) : undefined;
  const rxRate = selected ? selected.rxRate : m.rxRate;
  const txRate = selected ? selected.txRate : m.txRate;
  const hiddenCount = allRows.filter((r) => !isVisible(r)).length;

  return (
    <aside className="syspanel">
      <Card id="sys" title="系统" icon="server" meta={<span className="card-meta">运行时长 {formatUptime(m.uptime)}</span>}>
        <div className="kv-grid">
          <div><span>主机</span><b>{m.hostname || "—"}</b></div>
          <div><span>架构</span><b>{m.arch || "—"}</b></div>
          <div><span>系统</span><b className="ellipsis">{m.os || "—"}</b></div>
          <div><span>内核</span><b className="ellipsis">{m.kernel || "—"}</b></div>
        </div>
      </Card>

      <Card id="cpu" title="CPU" icon="chip" meta={<span className="card-meta">{m.cpuCount} 核</span>}>
        <div className="gauge-row">
          <Gauge percent={m.cpuPercent} color="var(--green)" />
          <div className="gauge-info">
            <div className="gauge-title">平均使用率</div>
            <div className="gauge-value" style={{ color: "var(--green)" }}>
              {m.cpuPercent.toFixed(1)}%
            </div>
            <div className="gauge-sub">
              用户 {m.userPercent.toFixed(0)}% · 内核 {m.sysPercent.toFixed(0)}% · 等待{" "}
              {m.iowaitPercent.toFixed(0)}%
            </div>
          </div>
        </div>
      </Card>

      <Card id="mem" title="内存" icon="memory">
        <div className="gauge-row">
          <Gauge percent={m.memPercent} color="var(--yellow)" />
          <div className="gauge-info">
            <div className="gauge-title">物理内存</div>
            <div className="gauge-value" style={{ color: "var(--yellow)" }}>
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
        <Bar percent={m.swapPercent} color="var(--accent)" />
      </Card>

      <Card id="net" title="网络" icon="network">
        <div className="net-row">
          <Dropdown
            value={netIface}
            onChange={setNetIface}
            options={[
              { value: "", label: "全部" },
              ...m.net.map((n) => ({ value: n.name, label: n.name })),
            ]}
          />
          <span className="net-up">↑ {formatRate(rxRate)}</span>
          <span className="net-down">↓ {formatRate(txRate)}</span>
        </div>
      </Card>

      <Card
        id="proc"
        title="进程"
        icon="activity"
        meta={<span className="card-meta">{m.processes.length} 个</span>}
      >
        <div className="proc-table">
          <div className="proc-row proc-header">
            <span className="proc-pid">PID</span>
            <span className="proc-name">名称</span>
            <span className="proc-cpu">CPU</span>
            <span className="proc-mem">内存</span>
          </div>
          {m.processes.map((p) => (
            <div className="proc-row" key={p.pid}>
              <span className="proc-pid">{p.pid}</span>
              <span className="proc-name ellipsis" title={p.name}>
                {p.name}
              </span>
              <span className="proc-cpu">{p.cpu.toFixed(1)}%</span>
              <span className="proc-mem">{p.mem.toFixed(1)}%</span>
            </div>
          ))}
          {m.processes.length === 0 && <div className="proc-empty">—</div>}
        </div>
      </Card>

      <Card
        id="disk"
        title="磁盘"
        icon="disk"
        meta={
          allRows.length > 0 ? (
            <span className="card-meta">{hiddenCount > 0 ? `${hiddenCount} 个分区已隐藏` : ""}</span>
          ) : null
        }
        actions={
          allRows.length > 0 ? (
            <span className="card-action-wrap" data-menu="sys-parts">
              <button
                className="card-action"
                title="分区显示/隐藏"
                onClick={(e) => {
                  if (partsOpen) {
                    setPartsOpen(false);
                    return;
                  }
                  const r = e.currentTarget.getBoundingClientRect();
                  setPartsPos({
                    top: r.bottom + 4,
                    right: Math.max(8, window.innerWidth - r.right),
                  });
                  setPartsOpen(true);
                }}
              >
                <Icon name="more" size={12} />
              </button>
              {partsOpen && (
                <div
                  className="ctx-menu parts-menu"
                  style={{
                    top: partsPos?.top ?? 0,
                    right: partsPos?.right ?? 0,
                  }}
                  onClick={(e) => e.stopPropagation()}
                >
                  <div className="parts-menu-head">分区显示</div>
                  <div className="parts-menu-body">
                    {allRows.map((r) => (
                      <label className="parts-item" key={`${r.name}-${r.mountpoint ?? ""}`}>
                        <input
                          type="checkbox"
                          checked={isVisible(r)}
                          onChange={(e) => setOverride(r.name, e.target.checked)}
                        />
                        <span className="parts-name ellipsis" title={r.name}>
                          {r.name}
                        </span>
                        <span className="parts-mount ellipsis">{r.mountpoint ?? "未挂载"}</span>
                      </label>
                    ))}
                  </div>
                  <div className="parts-menu-foot">
                    <button
                      className="cmd-pop-link"
                      onClick={() => {
                        allRows.forEach((r) => setOverride(r.name, true));
                      }}
                    >
                      全部显示
                    </button>
                    <button className="cmd-pop-link" onClick={resetOverrides}>
                      恢复默认
                    </button>
                  </div>
                </div>
              )}
            </span>
          ) : null
        }
      >
        <div className="disks">{renderDisks(m, isVisible)}</div>
      </Card>
    </aside>
  );
}

/** Render physical disks (lsblk tree), each mounted line followed by df usage. */
function renderDisks(m: Metrics, isVisible: (r: LsblkRow) => boolean) {
  const dfByMount = new Map(m.disks.map((d) => [d.mount, d]));
  const rows = m.lsblk.length > 0 ? m.lsblk : null;

  if (rows) {
    // Split lsblk rows into blocks at depth-0 "disk" rows; put the block that
    // contains "/" first (current system disk).
    const blocks: Array<typeof rows> = [];
    let cur: typeof rows = [];
    for (const r of rows) {
      if (r.depth === 0 && cur.length > 0) {
        blocks.push(cur);
        cur = [];
      }
      cur.push(r);
    }
    if (cur.length > 0) blocks.push(cur);

    const isRoot = (b: typeof rows) =>
      b.some((r) => r.mountpoint === "/" || r.name === "root");
    blocks.sort((a, b) => (isRoot(a) ? -1 : isRoot(b) ? 1 : 0));

    // Keep visible rows plus the ancestors needed to reach them.
    const visible = (block: typeof rows): typeof rows => {
      const keep = new Set<number>();
      block.forEach((r, i) => {
        if (!isVisible(r)) return;
        keep.add(i);
        let target = r.depth - 1;
        for (let j = i - 1; j >= 0 && target >= 0; j--) {
          if (block[j].depth === target) {
            keep.add(j);
            target--;
          }
        }
      });
      return block.filter((_, i) => keep.has(i));
    };

    return (
      <>
        {blocks.map((block, bi) => {
          const shown = visible(block);
          if (shown.length === 0) return null;
          const head = shown[0];
          const headName = head?.name ?? `disk${bi}`;
          return (
            <div className="disk-group" key={headName}>
              <div className="disk-group-head">
                <span className="disk-group-name" title={headName}>
                  <Icon name="disk" size={12} /> {headName}
                </span>
                {head?.size ? (
                  <span className="disk-group-size">{formatBytes(head.size)}</span>
                ) : null}
              </div>
              {shown.slice(1).map((r, ri) => {
                const df = r.mountpoint ? dfByMount.get(r.mountpoint) : undefined;
                return (
                  <div className="lsblk-node" key={`${r.name}-${ri}`}>
                    <div className="lsblk-line" style={{ paddingLeft: 6 + r.depth * 14 }}>
                      <span className="lsblk-name">{r.name}</span>
                      {r.mountpoint ? <span className="lsblk-mount">{r.mountpoint}</span> : null}
                    </div>
                    {df && (
                      <div className="disk" style={{ paddingLeft: 6 + r.depth * 14 }}>
                        <div className="disk-head">
                          <span className="disk-pct">{Math.round(df.percent)}%</span>
                        </div>
                        <Bar
                          percent={df.percent}
                          color={df.percent > 85 ? "var(--danger)" : "var(--green)"}
                        />
                        <div className="disk-sub">
                          {formatBytes(df.used)} / {formatBytes(df.total)}
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          );
        })}
      </>
    );
  }

  // Fallback when lsblk isn't available: physical disks + parts.
  return (
    <>
      {m.disksTree.map((disk) => {
        const parts = disk.parts.filter((p) => p.mountpoint);
        if (parts.length === 0) return null;
        return (
          <div className="disk-group" key={disk.name}>
            <div className="disk-group-head">
              <span className="disk-group-name" title={disk.name}>
                <Icon name="disk" size={12} /> {disk.name}
              </span>
              {disk.model && <span className="disk-group-model ellipsis">{disk.model}</span>}
              <span className="disk-group-size">{formatBytes(disk.size)}</span>
            </div>
            {parts.map((p) => (
              <div className="disk" key={p.name}>
                <div className="disk-head">
                  <span className="disk-mount">└ {p.mountpoint}</span>
                  <span className="disk-pct">{Math.round(p.percent)}%</span>
                </div>
                <Bar
                  percent={p.percent}
                  color={p.percent > 85 ? "var(--danger)" : "var(--green)"}
                />
                <div className="disk-sub">
                  {formatBytes(p.used)} / {formatBytes(p.total)}
                </div>
              </div>
            ))}
          </div>
        );
      })}
      {m.disksTree.length === 0 && m.disks.length === 0 && <div className="disk-empty">—</div>}
    </>
  );
}