import { useEffect, useState } from "react";
import { useStore } from "../store";
import type { HostConfig } from "../types";

interface MenuState {
  x: number;
  y: number;
  host: HostConfig;
}

export function HostsPanel() {
  const {
    hosts,
    sessions,
    connectHost,
    openHostDialog,
    removeHost,
    testHost,
    settings,
    openSettings,
  } = useStore();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});

  useEffect(() => {
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const connectedHostIds = new Set(sessions.map((s) => s.hostId));
  const canConnect = !!settings.dataDir;

  // group hosts: "分组 > 名称"; hosts without a group appear at the top level
  const groups = new Map<string, HostConfig[]>();
  const ungrouped: HostConfig[] = [];
  for (const h of hosts) {
    if (h.group.trim()) {
      const list = groups.get(h.group) ?? [];
      list.push(h);
      groups.set(h.group, list);
    } else {
      ungrouped.push(h);
    }
  }

  const renderHost = (h: HostConfig, depth: number) => (
    <div
      className="tree-host"
      key={h.id}
      style={{ paddingLeft: 8 + depth * 14 }}
      onDoubleClick={() => canConnect && void connectHost(h.id)}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setMenu({ x: e.clientX, y: e.clientY, host: h });
      }}
    >
      <span className={`host-dot ${connectedHostIds.has(h.id) ? "on" : ""}`} />
      <span className="host-kind">{h.kind === "serial" ? "🔌" : "🖥"}</span>
      <span className="tree-host-name">{h.name}</span>
    </div>
  );

  return (
    <div className="hosts-panel">
      <div className="panel-head">
        <span className="panel-title">🖥 主机</span>
        <button
          className="icon-btn"
          title={canConnect ? "新建连接" : "请先设置数据保存位置"}
          onClick={() => {
            if (!canConnect) {
              openSettings("storage");
              return;
            }
            openHostDialog();
          }}
        >
          ＋
        </button>
      </div>
      <div className="hosts-body">
        {hosts.length === 0 && <div className="hosts-empty">暂无保存的主机</div>}
        {ungrouped.map((h) => renderHost(h, 0))}
        {[...groups.entries()].map(([group, list]) => (
          <div className="tree-group" key={group}>
            <div
              className="tree-group-head"
              onClick={() => setCollapsed((c) => ({ ...c, [group]: !c[group] }))}
            >
              <span className="tree-arrow">{collapsed[group] ? "▸" : "▾"}</span>
              <span className="tree-group-name">{group}</span>
              <span className="tree-count">{list.length}</span>
            </div>
            {!collapsed[group] && list.map((h) => renderHost(h, 1))}
          </div>
        ))}
      </div>

      {menu && (
        <div
          className="ctx-menu"
          style={{ left: menu.x, top: menu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <div
            className="ctx-item"
            onClick={() => {
              setMenu(null);
              if (canConnect) void connectHost(menu.host.id);
            }}
          >
            连接
          </div>
          <div
            className="ctx-item"
            onClick={() => {
              setMenu(null);
              openHostDialog(menu.host);
            }}
          >
            编辑
          </div>
          <div
            className="ctx-item"
            onClick={() => {
              setMenu(null);
              if (window.confirm(`删除主机「${menu.host.name}」？`)) void removeHost(menu.host.id);
            }}
          >
            删除
          </div>
          <div className="ctx-sep" />
          <div
            className="ctx-item"
            onClick={async () => {
              const host = menu.host;
              setMenu(null);
              try {
                const msg = await testHost(host);
                window.alert(`「${host.name}」连通性测试\n\n${msg}`);
              } catch (e) {
                window.alert(`「${host.name}」连通性测试失败\n\n${String(e)}`);
              }
            }}
          >
            测试连通性
          </div>
        </div>
      )}
    </div>
  );
}
