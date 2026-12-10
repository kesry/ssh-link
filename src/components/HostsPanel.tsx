import { useStore } from "../store";

export function HostsPanel() {
  const { hosts, sessions, connectHost, openHostDialog, removeHost } = useStore();

  const connectedHostIds = new Set(sessions.map((s) => s.hostId));

  return (
    <div className="hosts-panel">
      <div className="panel-head">
        <span className="panel-title">🖥 主机</span>
        <button className="icon-btn" title="新建连接" onClick={() => openHostDialog()}>
          ＋
        </button>
      </div>
      <div className="hosts-body">
        {hosts.length === 0 && <div className="hosts-empty">暂无保存的主机</div>}
        {hosts.map((h) => (
          <div className="host-item" key={h.id} title={`${h.username}@${h.host}:${h.port}`}>
            <span className={`host-dot ${connectedHostIds.has(h.id) ? "on" : ""}`} />
            <div className="host-item-main" onClick={() => void connectHost(h.id)}>
              <div className="host-item-name">{h.name}</div>
              <div className="host-item-sub">
                {h.username}@{h.host}:{h.port}
              </div>
            </div>
            <button className="icon-btn" title="编辑" onClick={() => openHostDialog(h)}>
              ✎
            </button>
            <button
              className="icon-btn danger"
              title="删除"
              onClick={() => {
                if (window.confirm(`删除主机「${h.name}」？`)) void removeHost(h.id);
              }}
            >
              🗑
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
