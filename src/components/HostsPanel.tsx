import { useEffect, useState } from "react";
import { useStore } from "../store";
import type { HostConfig } from "../types";

interface MenuState {
  x: number;
  y: number;
  host: HostConfig;
}

// Built-in group sentinels rendered by the tree (not stored on the host).
const GROUP_UNGROUPED = "\u0000ungrouped";
const GROUP_SERIAL = "\u0000serial";

export function HostsPanel() {
  const {
    hosts,
    sessions,
    connectHost,
    openHostDialog,
    removeHost,
    testHost,
    moveHostToGroup,
    settings,
    openSettings,
  } = useStore();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [dragId, setDragId] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);

  useEffect(() => {
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const connectedHostIds = new Set(sessions.map((s) => s.hostId));
  const canConnect = !!settings.dataDir;

  // Partition hosts into: custom groups, ungrouped (ssh+serial with no group),
  // and ungrouped serial (shown under a dedicated 串口 group).
  const customGroups = new Map<string, HostConfig[]>();
  const ungrouped: HostConfig[] = [];
  const ungroupedSerial: HostConfig[] = [];

  for (const h of hosts) {
    if (h.group.trim()) {
      const list = customGroups.get(h.group) ?? [];
      list.push(h);
      customGroups.set(h.group, list);
    } else if (h.kind === "serial") {
      ungroupedSerial.push(h);
    } else {
      ungrouped.push(h);
    }
  }

  // Ordered list of sections: built-in 未分组 / 串口 / custom groups.
  const sections: Array<{ key: string; title: string; list: HostConfig[]; builtin: boolean }> = [
    { key: GROUP_UNGROUPED, title: "未分组", list: ungrouped, builtin: true },
    { key: GROUP_SERIAL, title: "串口", list: ungroupedSerial, builtin: true },
    ...[...customGroups.entries()].map(([group, list]) => ({
      key: group,
      title: group,
      list,
      builtin: false,
    })),
  ];

  const newFromGroup = (section: { key: string; builtin: boolean }) => {
    if (!canConnect) {
      openSettings("storage");
      return;
    }
    if (section.key === GROUP_SERIAL) {
      openHostDialog(undefined, { kind: "serial" });
    } else if (section.builtin) {
      openHostDialog();
    } else {
      openHostDialog(undefined, { group: section.key });
    }
  };

  const onDropToGroup = (section: { key: string; builtin: boolean }) => {
    setDropTarget(null);
    const id = dragId;
    setDragId(null);
    if (!id) return;
    // Dragging into 未分组/串口 clears the group; custom groups set it.
    const targetGroup = section.builtin ? "" : section.key;
    void moveHostToGroup(id, targetGroup);
  };

  const renderHost = (h: HostConfig, depth: number) => (
    <div
      className={`tree-host ${dragId === h.id ? "dragging" : ""}`}
      key={h.id}
      draggable
      style={{ paddingLeft: 8 + depth * 14 }}
      onDragStart={(e) => {
        setDragId(h.id);
        e.dataTransfer.effectAllowed = "move";
        try {
          e.dataTransfer.setData("text/plain", h.id);
        } catch {
          /* ignore */
        }
      }}
      onDragEnd={() => {
        setDragId(null);
        setDropTarget(null);
      }}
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

        {sections.map((section) => {
          const isCollapsed = collapsed[section.key];
          return (
            <div
              className={`tree-group ${dropTarget === section.key ? "drop-target" : ""}`}
              key={section.key}
              onDragOver={(e) => {
                e.preventDefault();
                setDropTarget(section.key);
              }}
              onDragLeave={() => setDropTarget((t) => (t === section.key ? null : t))}
              onDrop={() => onDropToGroup(section)}
            >
              <div
                className="tree-group-head"
                onClick={() =>
                  setCollapsed((c) => ({ ...c, [section.key]: !c[section.key] }))
                }
              >
                <span className="tree-arrow">{isCollapsed ? "▸" : "▾"}</span>
                <span className={`tree-group-name ${section.builtin ? "builtin" : ""}`}>
                  {section.title}
                </span>
                <span className="tree-count">{section.list.length}</span>
                <button
                  className="icon-btn group-add"
                  title={section.key === GROUP_SERIAL ? "新建串口连接" : "新建连接"}
                  onClick={(e) => {
                    e.stopPropagation();
                    newFromGroup(section);
                  }}
                >
                  ＋
                </button>
              </div>
              {!isCollapsed &&
                (section.list.length === 0 ? (
                  <div className="tree-group-empty">拖入主机到此分组</div>
                ) : (
                  section.list.map((h) => renderHost(h, 1))
                ))}
            </div>
          );
        })}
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
