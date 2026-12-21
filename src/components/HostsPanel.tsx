import { useEffect, useRef, useState } from "react";
import { useStore } from "../store";
import { themedAlert, themedConfirm, themedPrompt } from "../dialog";
import { api } from "../api";
import type { HostConfig } from "../types";
import { Icon } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";
import { hostDotLabel, hostDotState } from "../statusDot";

interface MenuState {
  x: number;
  y: number;
  host: HostConfig;
}

interface Ghost {
  id: string;
  x: number;
  y: number;
}

// Built-in group sentinels rendered by the tree (not stored on the host).
const GROUP_UNGROUPED = "\u0000ungrouped";
const GROUP_SERIAL = "\u0000serial";
const GROUP_ADB = "\u0000adb";

export function HostsPanel() {
  const {
    hosts,
    sessions,
    connectHost,
    openHostDialog,
    removeHost,
    testHost,
    reloadHosts,
    openQuickDialog,
    detectedHosts,
    moveHostToGroup,
    settings,
    openSettings,
  } = useStore();
  const [menu, setMenu] = useState<MenuState | null>(null);
  /** 右键菜单里「重启」子菜单是否展开。 */
  const [rebootSubOpen, setRebootSubOpen] = useState(false);
  const [panelMenu, setPanelMenu] = useState<{ x: number; y: number } | null>(null);
  const [hostMenuOpen, setHostMenuOpen] = useExclusiveMenu("hosts-host");
  const [panelMenuOpen, setPanelMenuOpen] = useExclusiveMenu("hosts-panel");

  /**
   * Fire a context-menu action on mousedown.
   * Using mousedown (instead of click) keeps it reliable: any global
   * "close the menu" listener runs after we already handled the action.
   */
  const pick = (action: () => void) => (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu(null);
    setHostMenuOpen(false);
    action();
  };
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [ghost, setGhost] = useState<Ghost | null>(null);

  // Drag state via refs so mousemove re-renders never interrupt the gesture.
  const dragRef = useRef<{
    id: string;
    startX: number;
    startY: number;
    moved: boolean;
  } | null>(null);
  const hostsBodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const close = () => {
      setMenu(null);
              setHostMenuOpen(false);
      setPanelMenu(null);
              setPanelMenuOpen(false);
    };
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  // Global move/up handlers for the pointer-based drag.
  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      const d = dragRef.current;
      if (!d) return;
      const dx = e.clientX - d.startX;
      const dy = e.clientY - d.startY;
      if (!d.moved && Math.hypot(dx, dy) > 5) d.moved = true;
      if (d.moved) setGhost({ id: d.id, x: e.clientX, y: e.clientY });
    };
    const onUp = (e: MouseEvent) => {
      const d = dragRef.current;
      dragRef.current = null;
      if (!d || !d.moved) {
        setGhost(null);
        return;
      }
      // Find the group under the cursor.
      const el = document.elementFromPoint(e.clientX, e.clientY);
      const groupEl = el?.closest?.(".tree-group") as HTMLElement | null;
      const key = groupEl?.dataset?.groupKey;
      if (key !== undefined && key !== null) {
        const builtin =
          key === GROUP_UNGROUPED || key === GROUP_SERIAL || key === GROUP_ADB;
        const targetGroup = builtin ? "" : key;
        void moveHostToGroup(d.id, targetGroup);
      }
      setGhost(null);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [moveHostToGroup]);

  /** Auto-detected devices are ephemeral: no drag, no edit, no delete. */
  const isDetected = (h: HostConfig) => h.id.startsWith("detected-");

  /** ADB 设备重启（reboot / recovery / bootloader）。 */
  const adbReboot = (host: HostConfig, mode: "" | "recovery" | "bootloader") => {
    const serial = host.adbSerial || host.serialPort || "";
    if (!serial) {
      void themedAlert("重启设备", "该主机没有 ADB 序列号，无法执行重启。");
      return;
    }
    const label =
      mode === "recovery"
        ? "重启到 Recovery"
        : mode === "bootloader"
          ? "重启到 Bootloader"
          : "重启";
    const { showBusy, hideBusy } = useStore.getState();
    showBusy(label, "正在向「" + host.name + "」发送重启指令…");
    void api
      .adbReboot(serial, mode || undefined)
      .then(() => {
        hideBusy();
        void themedAlert(
          label,
          "已向「" + host.name + "」发送" + label + "指令。\n\n设备会断开连接，等待其启动完成后再连接。",
        );
      })
      .catch((e) => {
        hideBusy();
        void themedAlert(
          label,
          "对「" + host.name + "」执行" + label + "失败\n\n" + (e instanceof Error ? e.message : String(e)),
        );
      });
  };


  const canConnect = !!settings.dataDir;

  // Partition hosts into: custom groups, ungrouped (ssh+serial with no group),
  // and ungrouped serial (shown under a dedicated 串口 group).
  const customGroups = new Map<string, HostConfig[]>();
  const ungrouped: HostConfig[] = [];
  const ungroupedSerial: HostConfig[] = [];
  const ungroupedAdb: HostConfig[] = [];

  for (const h of [...hosts, ...detectedHosts]) {
    if (h.group.trim()) {
      const list = customGroups.get(h.group) ?? [];
      list.push(h);
      customGroups.set(h.group, list);
    } else if (h.kind === "serial") {
      ungroupedSerial.push(h);
    } else if (h.kind === "adb") {
      ungroupedAdb.push(h);
    } else {
      ungrouped.push(h);
    }
  }

  // Ordered list of sections: built-in 未分组 / 串口 / custom groups.
  const savedGroups: string[] = JSON.parse(localStorage.getItem("ssh-link-groups") || "[]");
  const allGroupNames = new Set<string>([...customGroups.keys(), ...savedGroups]);
  const sections: Array<{ key: string; title: string; list: HostConfig[]; builtin: boolean }> = [
    { key: GROUP_UNGROUPED, title: "未分组", list: ungrouped, builtin: true },
    { key: GROUP_SERIAL, title: "串口", list: ungroupedSerial, builtin: true },
    { key: GROUP_ADB, title: "ADB", list: ungroupedAdb, builtin: true },
    ...[...allGroupNames].map((group) => ({
      key: group,
      title: group,
      list: customGroups.get(group) ?? [],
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
    } else if (section.key === GROUP_ADB) {
      openHostDialog(undefined, { kind: "adb" });
    } else if (section.builtin) {
      openHostDialog();
    } else {
      openHostDialog(undefined, { group: section.key });
    }
  };

  // Endpoint shown on hover: ip:port for SSH, device name for serial.
  const endpointOf = (h: HostConfig) => {
    if (h.kind === "serial") return h.serialPort || "串口";
    if (h.kind === "adb") return h.adbSerial || h.serialPort || "ADB 设备";
    return `${h.host}:${h.port}`;
  };

  const renderHost = (h: HostConfig, depth: number) => (
    <div
      className={`tree-host ${ghost?.id === h.id ? "dragging" : ""}`}
      key={h.id}
      style={{ paddingLeft: 8 + depth * 14 }}
      title={`${h.name}\n${endpointOf(h)}${h.username ? `\n${h.username}` : ""}${
        isDetected(h) ? "\n（自动检测，未保存）" : ""
      }`}
      onMouseDown={(e) => {
        if (e.button !== 0 || isDetected(h)) return;
        dragRef.current = { id: h.id, startX: e.clientX, startY: e.clientY, moved: false };
      }}
      onMouseMove={(e) => {
        // Prevent text selection during a drag.
        const d = dragRef.current;
        if (d && d.moved) e.preventDefault();
      }}
      onDoubleClick={() => {
        if (dragRef.current?.moved) return;
        if (canConnect) void connectHost(h.id);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setMenu({ x: e.clientX, y: e.clientY, host: h });
        setHostMenuOpen(true);
      }}
    >
      <span
        className={`host-dot ${hostDotState(sessions, h)}`}
        title={hostDotLabel(sessions, h)}
      />
      <Icon
        name={h.kind === "serial" ? "plug" : h.kind === "adb" ? "chip" : "server"}
        size={12}
        className="host-kind"
      />
      <span className="tree-host-name">{h.name}</span>
      {isDetected(h) && <span className="host-auto">自动</span>}
    </div>
  );

  return (
    <div className="hosts-panel">
      <div className="panel-head">
        <span className="panel-title"><Icon name="server" size={13} /> 主机</span>
        {/* Actions stay grouped at the right edge of the header. */}
        <span className="panel-actions">
          <button
            className="icon-btn"
            title="从链接快速连接（ssh://，不保存到本地）"
            onClick={() => openQuickDialog()}
          >
            <Icon name="link" size={13} />
          </button>
          <button
            className="icon-btn"
            title="重新加载主机、串口与 ADB 设备"
            onClick={() => void reloadHosts()}
          >
            <Icon name="refresh" size={13} />
          </button>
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
            <Icon name="plus" size={13} />
          </button>
        </span>
      </div>
      <div
        className="hosts-body"
        ref={hostsBodyRef}
        onContextMenu={(e) => {
          e.preventDefault();
          setPanelMenu({ x: e.clientX, y: e.clientY });
          setPanelMenuOpen(true);
        }}
      >
        {hosts.length === 0 && <div className="hosts-empty">暂无保存的主机</div>}

        {sections.map((section) => {
          const isCollapsed = collapsed[section.key];
          return (
            <div className="tree-group" key={section.key} data-group-key={section.key}>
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
                  title={
                    section.key === GROUP_SERIAL
                      ? "新建串口连接"
                      : section.key === GROUP_ADB
                        ? "新建 ADB 连接"
                        : "新建连接"
                  }
                  onClick={(e) => {
                    e.stopPropagation();
                    newFromGroup(section);
                  }}
                >
                  <Icon name="plus" size={12} />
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

      {/* Drag ghost: follows the cursor while dragging a host. */}
      {ghost && (
        <div className="drag-ghost" style={{ left: ghost.x + 8, top: ghost.y + 8 }}>
          {hosts.find((h) => h.id === ghost.id)?.name ?? ""}
        </div>
      )}

      {panelMenu && panelMenuOpen && (
        <div
          className="ctx-menu"
          data-menu="hosts-panel"
          style={{ left: panelMenu.x, top: panelMenu.y }}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
        >
          <div
            className="ctx-item"
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setPanelMenu(null);
              setPanelMenuOpen(false);
              if (canConnect) openHostDialog();
              else openSettings("storage");
            }}
          >
            创建主机
          </div>
          <div
            className="ctx-item"
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setPanelMenu(null);
              setPanelMenuOpen(false);
              openGroupDialog();
            }}
          >
            创建分组
          </div>
        </div>
      )}

      {menu && hostMenuOpen && (
        <div
          className="ctx-menu"
          data-menu="hosts-host"
          style={{ left: menu.x, top: menu.y }}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
        >
          <div
            className="ctx-item"
            onMouseDown={pick(() => {
              if (canConnect) void connectHost(menu.host.id);
            })}
          >
            连接
          </div>
          {!isDetected(menu.host) && (
            <>
              <div className="ctx-item" onMouseDown={pick(() => openHostDialog(menu.host))}>
                编辑
              </div>
              <div
                className="ctx-item"
                onMouseDown={pick(() => {
                  const host = menu.host;
                  void themedConfirm("删除主机", `确定删除「${host.name}」？`).then((ok) => {
                    if (ok) void removeHost(host.id);
                  });
                })}
              >
                删除
              </div>
            </>
          )}
          {menu.host.kind === "adb" && (
            <div
              className="ctx-item ctx-has-sub"
              onMouseEnter={() => setRebootSubOpen(true)}
              onMouseLeave={() => setRebootSubOpen(false)}
            >
              重启
              <span className="ctx-key">▸</span>
              {rebootSubOpen && (
                <div className="ctx-submenu">
                  <div className="ctx-item" onMouseDown={pick(() => adbReboot(menu.host, ""))}>
                    重启
                  </div>
                  <div
                    className="ctx-item"
                    onMouseDown={pick(() => adbReboot(menu.host, "recovery"))}
                  >
                    重启到 Recovery
                  </div>
                  <div
                    className="ctx-item"
                    onMouseDown={pick(() => adbReboot(menu.host, "bootloader"))}
                  >
                    重启到 Bootloader
                  </div>
                </div>
              )}
            </div>
          )}
          <div className="ctx-sep" />
          <div
            className="ctx-item"
            onMouseDown={pick(() => {
              const host = menu.host;
              const { showBusy, hideBusy } = useStore.getState();
              showBusy("测试连通性", `正在连接「${host.name}」…`);
              void testHost(host)
                .then((msg) => {
                  hideBusy();
                  void themedAlert("测试连通性", `「${host.name}」连通性测试成功\n\n${msg}`);
                })
                .catch((e) => {
                  hideBusy();
                  void themedAlert(
                    "测试连通性",
                    `「${host.name}」连通性测试失败\n\n${e instanceof Error ? e.message : String(e)}`,
                  );
                });
            })}
          >
            测试连通性
          </div>
        </div>
      )}
    </div>
  );
}

/** Theme-aware prompt for creating a group (replaces window.prompt). */
export function openGroupDialog() {
  void themedPrompt("创建分组", "输入新分组名称").then((v) => {
    if (v && v.trim()) useStore.getState().createGroup(v);
  });
}