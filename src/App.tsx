import { useEffect, useMemo, useRef } from "react";
import {
  api,
  onAdbDevices,
  onMcpConfirm,
  onQuickConnect,
  onSessionExit,
  onSessionNotice,
  onSessionStatus,
  onSessionCwd,
  onUsbChanged,
} from "./api";
import { useStore } from "./store";
import { TopBar } from "./components/TopBar";
import { HostsPanel } from "./components/HostsPanel";
import { DirPanel } from "./components/DirPanel";
import { SystemPanel } from "./components/SystemPanel";
import { TabBar } from "./components/TabBar";
import { TerminalView } from "./components/TerminalView";
import { AppModal } from "./components/AppModal";
import { RecordingPlayer } from "./components/RecordingPlayer";
import { TunnelDialog } from "./components/TunnelDialog";
import { QuickConnectDialog } from "./components/QuickConnectDialog";
import { LockScreen } from "./components/LockScreen";
import { Icon } from "./components/Icon";
import { CommandBar } from "./components/CommandBar";
import { SendPanel } from "./components/SendPanel";
import { Splitter } from "./components/Splitter";
import { StatusBar } from "./components/StatusBar";
import { HostDialog } from "./components/HostDialog";
import { SettingsDialog } from "./components/SettingsDialog";

export default function App() {
  const store = useStore();
  const {
    hosts,
    sessions,
    activeId,
    hostDialog,
    settingsOpen,
    metrics,
    latencyMs,
    leftWidth,
    rightWidth,
    hostsHeight,
    sendHeight,
    settings,
    init,
    setActive,
    closeSession,
    updateSessionStatus,
    removeSession,
    refreshMetrics,
    syncConnectionFromActive,
    loadDir,
    refreshDir,
    currentPath,
    upsertHost,
    closeHostDialog,
    setLeftWidth,
    setRightWidth,
    setHostsHeight,
    setSendHeight,
    scanSerialPorts,
    scanAdbDevices,
    lock,
    recordingPlayerOpen,
    tunnelSessionId,
    closeTunnel,
    quickDialogOpen,
    closeQuickDialog,
  } = store;

  /** Session whose tunnel dialog is open (undefined once it is gone). */
  const tunnelSession = tunnelSessionId
    ? sessions.find((x) => x.id === tunnelSessionId)
    : undefined;

  useEffect(() => {
    void init();
  }, [init]);

  // Auto-lock: after a period without user activity, forget the master key and
  // show the lock screen. Only meaningful while a master password is set.
  const locked = useStore((s) => s.lock !== null);
  const autoLockMinutes = settings.autoLockMinutes;
  const hasMasterPassword = useStore((s) => s.hasMasterPassword);
  const lockHosts = useStore((s) => s.lockHosts);
  const lastActivityRef = useRef(Date.now());
  useEffect(() => {
    if (!hasMasterPassword || locked || !autoLockMinutes) return;
    lastActivityRef.current = Date.now();
    const touch = () => {
      lastActivityRef.current = Date.now();
    };
    const events = ["mousemove", "mousedown", "keydown", "wheel", "touchstart"] as const;
    events.forEach((name) => window.addEventListener(name, touch, { passive: true }));
    const timer = window.setInterval(() => {
      // A hidden window is not "in use"; do not lock while it is minimised.
      if (document.visibilityState !== "visible") {
        lastActivityRef.current = Date.now();
        return;
      }
      if (Date.now() - lastActivityRef.current >= autoLockMinutes * 60_000) {
        void lockHosts();
      }
    }, 5000);
    return () => {
      events.forEach((name) => window.removeEventListener(name, touch));
      window.clearInterval(timer);
    };
  }, [hasMasterPassword, locked, autoLockMinutes, lockHosts]);

  // Scan once at startup; after that the backend USB watcher pushes a
  // `usb:changed` event on hot-plug, so a 4s polling loop (and the store
  // re-render it caused) is unnecessary. ADB devices are pushed by the
  // backend watchdog (adb server socket) as well.
  useEffect(() => {
    void scanSerialPorts();
    void scanAdbDevices();
  }, [scanSerialPorts, scanAdbDevices]);

  // An external page (bastion console) can hand us a ssh:// URL while running:
  // open another ephemeral terminal, exactly like the launch-time path.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onQuickConnect((req) => {
      if (disposed) return;
      // A link can be triggered by any web page: ask before following it.
      void useStore
        .getState()
        .confirmExternalRequest(req)
        .then((ok) => (ok ? useStore.getState().quickConnect(req) : undefined))
        .catch(() => undefined);
    }).then((fn) => (disposed ? fn() : (unlisten = fn)));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // USB hot-plug: rescan serial ports and ADB devices right away (debounced).
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    let timer: number | null = null;
    void onUsbChanged(() => {
      if (disposed) return;
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        const st = useStore.getState();
        void st.scanSerialPorts();
        void st.scanAdbDevices();
      }, 400);
    }).then((fn) => (disposed ? fn() : (unlisten = fn)));
    return () => {
      disposed = true;
      if (timer !== null) window.clearTimeout(timer);
      unlisten?.();
    };
  }, []);

  // ADB device table pushed by the core watcher.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onAdbDevices((devices) => {
      if (!disposed) void useStore.getState().applyAdbDevices(devices);
    }).then((fn) => (disposed ? fn() : (unlisten = fn)));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Suppress the light, GTK-themed native webview menu everywhere; the app
  // draws its own theme-aware context menus.
  useEffect(() => {
    const prevent = (e: MouseEvent) => e.preventDefault();
    document.addEventListener("contextmenu", prevent);
    return () => document.removeEventListener("contextmenu", prevent);
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    onSessionStatus((id, status, message) => {
      if (disposed) return;
      updateSessionStatus(id, status, message);
      // A changed server key rejects the connection: offer to forget the old
      // known_hosts entry and reconnect, instead of leaving the user stuck.
      if (status === "error") void useStore.getState().offerHostKeyReset(id, message);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    onSessionExit((id) => {
      if (disposed) return;
      // Keep the tab so the user can reconnect; mark it disconnected instead of
      // destroying the terminal (its scrollback stays visible).
      const st = useStore.getState();
      const exists = st.sessions.some((x) => x.id === id);
      if (exists) {
        st.updateSessionStatus(id, "closed", "已断开");
        // Only the tab on screen owns the system / directory panels.
        if (st.activeId === id) useStore.setState({ metrics: null, latencyMs: 0 });
      } else {
        st.removeSession(id);
      }
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    // Fast, feel-less directory sync: jump the file browser to the cwd the
    // backend probes right after the shell connects (and on cd via metrics).
    onSessionCwd((id, cwd) => {
      if (disposed || id !== useStore.getState().activeId) return;
      useStore.getState().navigate(cwd);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    onSessionNotice((text) => {
      if (!disposed) useStore.getState().pushNotice(text);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
    };
  }, [updateSessionStatus, removeSession]);

  // An AI client wants to run a command that needs confirmation. Only the user
  // can approve it — the client has no way to answer this dialog itself.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onMcpConfirm((req) => {
      if (disposed) return;
      void useStore
        .getState()
        .ask({
          kind: "confirm",
          title: "AI 助手请求执行命令",
          message:
            `AI 客户端请求在 ${req.host} 上执行：\n\n${req.command}\n\n${req.reason}\n\n允许执行吗？`,
        })
        .then((answer) => api.mcpAnswer(req.id, answer === true))
        .catch(() => api.mcpAnswer(req.id, false));
    }).then((fn) => (disposed ? fn() : (unlisten = fn)));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!activeId) return;
    // 3s matches Nezha's default report cadence: cheap on weak remote CPUs
    // while still feeling live. Skip polls while the window is hidden.
    const tick = () => {
      if (document.visibilityState === "visible") void refreshMetrics();
    };
    const timer = setInterval(tick, 3000);
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshMetrics();
    };
    document.addEventListener("visibilitychange", onVisible);
    void refreshMetrics();
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [activeId, refreshMetrics]);

  // When the active session changes, sync the SFTP directory + metrics.
  useEffect(() => {
    if (!activeId) return;
    void syncConnectionFromActive();
    void loadDir(currentPath || "/");
    void refreshDir();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId, syncConnectionFromActive, loadDir, refreshDir]);

  const activeStatus = useMemo(
    () => sessions.find((s) => s.id === activeId)?.status,
    [sessions, activeId],
  );

  // Once the shell reports "connected", (re)load the directory and metrics:
  // the SFTP subsystem may only become ready a moment later.
  useEffect(() => {
    if (activeStatus !== "connected") return;
    void loadDir(currentPath || "/");
    void refreshDir();
    void refreshMetrics();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeStatus, loadDir, refreshDir, refreshMetrics]);

  const activeSession = useMemo(
    () => sessions.find((s) => s.id === activeId) ?? null,
    [sessions, activeId],
  );

  return (
    <div className="app">
      <TopBar />
      <div className="workspace">
        <div className="left-col" style={{ width: leftWidth }}>
          <div className="panel hosts-card" style={{ height: hostsHeight }}>
            <HostsPanel />
          </div>
          <Splitter
            orientation="horizontal"
            value={hostsHeight}
            min={90}
            max={560}
            onResize={setHostsHeight}
          />
          <div className="panel dir-card">
            <DirPanel />
          </div>
        </div>

        <Splitter
          orientation="vertical"
          value={leftWidth}
          min={220}
          max={600}
          onResize={setLeftWidth}
        />

        <div className="center-col">
          <div className="panel terminal-card">
            <TabBar
              sessions={sessions}
              activeId={activeId}
              latencyMs={latencyMs}
              onSelect={setActive}
              onClose={(id) => void closeSession(id)}
            />
            <div className="terminal-area">
              {sessions.map((s) => (
                <div
                  key={s.tabKey ?? s.id}
                  className={`terminal-host ${s.id === activeId ? "active" : ""}`}
                >
                  <TerminalView session={s} />
                </div>
              ))}
              {sessions.length === 0 && (
                <div className="empty-state">
                  <div className="empty-mark"><Icon name="bolt" size={38} /></div>
                  <h1>SSH LINK</h1>
                  <p>
                    {settings.dataDir
                      ? "在左侧主机列表双击连接，或点击 ＋ 新建连接。"
                      : "请先点击右上角 ⚙ 设置数据保存位置，然后才能创建连接。"}
                  </p>
                </div>
              )}
            </div>
            <CommandBar />
          </div>

          <Splitter
            orientation="horizontal"
            value={sendHeight}
            min={110}
            max={420}
            invert
            onResize={setSendHeight}
          />
          <div className="panel send-card" style={{ height: sendHeight }}>
            <SendPanel />
          </div>
        </div>

        <Splitter
          orientation="vertical"
          value={rightWidth}
          min={220}
          max={600}
          invert
          onResize={setRightWidth}
        />

        <div className="panel right-panel" style={{ width: rightWidth }}>
          <SystemPanel />
        </div>
      </div>
      <StatusBar
        session={activeSession}
        rxRate={metrics?.rxRate ?? 0}
        txRate={metrics?.txRate ?? 0}
        hostCount={hosts.length}
      />
      {hostDialog.open && (
        <HostDialog
          host={hostDialog.host}
          presetGroup={hostDialog.presetGroup}
          presetKind={hostDialog.presetKind}
          onSave={(h) => {
            void upsertHost(h);
            closeHostDialog();
          }}
          onClose={closeHostDialog}
        />
      )}
      {settingsOpen && <SettingsDialog />}
      {recordingPlayerOpen && <RecordingPlayer />}
      {tunnelSession && <TunnelDialog session={tunnelSession} onClose={closeTunnel} />}
      {quickDialogOpen && <QuickConnectDialog onClose={closeQuickDialog} />}
      <AppModal />
      {lock && <LockScreen />}
    </div>
  );
}
