import { useEffect, useMemo } from "react";
import { onSessionExit, onSessionStatus } from "./api";
import { useStore } from "./store";
import { TopBar } from "./components/TopBar";
import { ConnectionBar } from "./components/ConnectionBar";
import { FileTree } from "./components/FileTree";
import { TaskList } from "./components/TaskList";
import { SystemPanel } from "./components/SystemPanel";
import { TabBar } from "./components/TabBar";
import { TerminalView } from "./components/TerminalView";
import { CommandBar } from "./components/CommandBar";
import { DirectoryTable } from "./components/DirectoryTable";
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

  // Poll system metrics for the active session.
  useEffect(() => {
    if (!activeId) return;
    const timer = setInterval(() => void refreshMetrics(), 2000);
    void refreshMetrics();
    return () => clearInterval(timer);
  }, [activeId, refreshMetrics]);

  // Sync the connection bar + file browser when the active session changes.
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
        <div className="left-col">
          <FileTree />
          <TaskList />
        </div>
        <div className="center-col">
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
                <p>在上方填写主机信息并点击「连接」，或从主机下拉中选择已保存的连接。</p>
              </div>
            )}
          </div>
          <CommandBar />
          <DirectoryTable />
        </div>
        <SystemPanel />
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
