import { useEffect, useMemo } from "react";
import { onSessionExit, onSessionStatus } from "./api";
import { useStore } from "./store";
import { TopBar } from "./components/TopBar";
import { ConnectionBar } from "./components/ConnectionBar";
import { HostsPanel } from "./components/HostsPanel";
import { DirPanel } from "./components/DirPanel";
import { SystemPanel } from "./components/SystemPanel";
import { TabBar } from "./components/TabBar";
import { TerminalView } from "./components/TerminalView";
import { CommandBar } from "./components/CommandBar";
import { SendPanel } from "./components/SendPanel";
import { Splitter } from "./components/Splitter";
import { StatusBar } from "./components/StatusBar";
import { HostDialog } from "./components/HostDialog";

export default function App() {
  const store = useStore();
  const {
    hosts,
    sessions,
    activeId,
    hostDialog,
    metrics,
    latencyMs,
    leftWidth,
    rightWidth,
    hostsHeight,
    sendHeight,
    init,
    setActive,
    closeSession,
    updateSessionStatus,
    removeSession,
    refreshMetrics,
    syncConnectionFromActive,
    loadDir,
    refreshDir,
    upsertHost,
    closeHostDialog,
    setLeftWidth,
    setRightWidth,
    setHostsHeight,
    setSendHeight,
  } = store;

  useEffect(() => {
    void init();
  }, [init]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    onSessionStatus((id, status, message) => {
      if (!disposed) updateSessionStatus(id, status, message);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    onSessionExit((id) => {
      if (!disposed) removeSession(id);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
    };
  }, [updateSessionStatus, removeSession]);

  useEffect(() => {
    if (!activeId) return;
    const timer = setInterval(() => void refreshMetrics(), 2000);
    void refreshMetrics();
    return () => clearInterval(timer);
  }, [activeId, refreshMetrics]);

  useEffect(() => {
    if (!activeId) return;
    void syncConnectionFromActive();
    void loadDir("/");
    void refreshDir();
  }, [activeId, syncConnectionFromActive, loadDir, refreshDir]);

  const activeSession = useMemo(
    () => sessions.find((s) => s.id === activeId) ?? null,
    [sessions, activeId],
  );

  return (
    <div className="app">
      <TopBar />
      <ConnectionBar />
      <div className="workspace">
        <div className="panel left-panel" style={{ width: leftWidth }}>
          <div className="hosts-section" style={{ height: hostsHeight }}>
            <HostsPanel />
          </div>
          <Splitter
            orientation="horizontal"
            value={hostsHeight}
            min={90}
            max={520}
            onResize={setHostsHeight}
          />
          <div className="dir-section">
            <DirPanel />
          </div>
        </div>

        <Splitter
          orientation="vertical"
          value={leftWidth}
          min={240}
          max={600}
          onResize={setLeftWidth}
        />

        <div className="panel center-panel">
          <TabBar
            sessions={sessions}
            activeId={activeId}
            latencyMs={latencyMs}
            onSelect={setActive}
            onClose={(id) => void closeSession(id)}
          />
          <div className="terminal-area">
            {activeSession ? (
              <TerminalView session={activeSession} />
            ) : (
              <div className="empty-state">
                <div className="empty-mark">⚡</div>
                <h1>SSH LINK</h1>
                <p>在上方填写主机信息并点击「连接」，或从左侧主机列表中选择已保存的连接。</p>
              </div>
            )}
          </div>
          <CommandBar />
          <Splitter
            orientation="horizontal"
            value={sendHeight}
            min={100}
            max={400}
            invert
            onResize={setSendHeight}
          />
          <div className="send-section" style={{ height: sendHeight }}>
            <SendPanel />
          </div>
        </div>

        <Splitter
          orientation="vertical"
          value={rightWidth}
          min={240}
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
          onSave={(h) => {
            void upsertHost(h);
            closeHostDialog();
          }}
          onClose={closeHostDialog}
        />
      )}
    </div>
  );
}
