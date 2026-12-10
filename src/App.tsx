import { useEffect, useMemo } from "react";
import { onSessionExit, onSessionStatus } from "./api";
import { useStore } from "./store";
import { Sidebar } from "./components/Sidebar";
import { TabBar } from "./components/TabBar";
import { TerminalView } from "./components/TerminalView";
import { StatusBar } from "./components/StatusBar";
import { HostDialog } from "./components/HostDialog";
import type { HostConfig } from "./types";

export default function App() {
  const store = useStore();
  const {
    hosts,
    sessions,
    activeId,
    hostDialog,
    ready,
    init,
    connect,
    closeSession,
    setActive,
    upsertHost,
    removeHost,
    importHosts,
    exportHosts,
    updateSessionStatus,
    removeSession,
    openHostDialog,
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
    }).then((fn) => {
      if (disposed) fn();
      else unlisteners.push(fn);
    });
    onSessionExit((id) => {
      if (!disposed) removeSession(id);
    }).then((fn) => {
      if (disposed) fn();
      else unlisteners.push(fn);
    });
    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
    };
  }, [updateSessionStatus, removeSession]);

  const activeSession = useMemo(
    () => sessions.find((s) => s.id === activeId) ?? null,
    [sessions, activeId],
  );

  const handleDelete = (host: HostConfig) => {
    if (window.confirm(`Delete connection "${host.name}"?`)) {
      void removeHost(host.id);
    }
  };

  const handleExport = async () => {
    const json = await exportHosts();
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "ssh-link-hosts.json";
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="app">
      <Sidebar
        hosts={hosts}
        onConnect={(h) => void connect(h.id)}
        onEdit={(h) => openHostDialog(h)}
        onDelete={handleDelete}
        onImport={(json) => void importHosts(json)}
        onExport={() => void handleExport()}
      />

      <main className="main">
        <TabBar
          sessions={sessions}
          activeId={activeId}
          onSelect={setActive}
          onClose={(id) => void closeSession(id)}
        />
        <div className="main-body">
          {activeSession ? (
            <TerminalView session={activeSession} />
          ) : (
            <div className="empty-state">
              <div className="empty-mark">⚡</div>
              <h1>ssh-link</h1>
              <p>Cross-platform SSH connection manager.</p>
              {ready && hosts.length === 0 ? (
                <button className="btn primary" onClick={() => openHostDialog()}>
                  Add your first connection
                </button>
              ) : (
                <p className="hint">Double-click a host to connect, or add a new connection.</p>
              )}
            </div>
          )}
        </div>
        <StatusBar session={activeSession} hostCount={hosts.length} />
      </main>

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
