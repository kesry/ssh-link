import { useState } from "react";
import { useStore } from "../store";

export function ConnectionBar() {
  const {
    hosts,
    connection,
    setConnection,
    connectForm,
    connectHost,
    saveForm,
    closeSession,
    activeId,
  } = useStore();
  const [showHosts, setShowHosts] = useState(false);

  const pickHost = (id: string) => {
    setShowHosts(false);
    void connectHost(id);
  };

  return (
    <div className="connbar">
      <label className="conn-field host-field">
        <span>主机</span>
        <div className="host-input">
          <input
            value={connection.host}
            onChange={(e) => setConnection({ host: e.target.value })}
            onKeyDown={(e) => e.key === "Enter" && void connectForm()}
            placeholder="192.168.2.2"
          />
          <button className="host-pick" onClick={() => setShowHosts((v) => !v)} title="选择已保存连接">
            ▾
          </button>
          {showHosts && (
            <div className="host-menu">
              {hosts.length === 0 && <div className="host-menu-empty">暂无已保存连接</div>}
              {hosts.map((h) => (
                <div className="host-menu-item" key={h.id}>
                  <div className="host-menu-main" onClick={() => pickHost(h.id)}>
                    <span className="host-menu-name">{h.name}</span>
                    <span className="host-menu-sub">
                      {h.username}@{h.host}:{h.port}
                    </span>
                  </div>
                  <button
                    className="icon-btn"
                    title="编辑"
                    onClick={(e) => {
                      e.stopPropagation();
                      setShowHosts(false);
                      useStore.getState().openHostDialog(h);
                    }}
                  >
                    ✎
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </label>
      <label className="conn-field narrow">
        <span>端口</span>
        <input
          type="number"
          value={connection.port}
          onChange={(e) => setConnection({ port: Number(e.target.value) || 22 })}
        />
      </label>
      <label className="conn-field">
        <span>用户</span>
        <input
          value={connection.user}
          onChange={(e) => setConnection({ user: e.target.value })}
          onKeyDown={(e) => e.key === "Enter" && void connectForm()}
          placeholder="root"
        />
      </label>
      <label className="conn-field">
        <span>密码</span>
        <input
          type="password"
          value={connection.password}
          onChange={(e) => setConnection({ password: e.target.value })}
          onKeyDown={(e) => e.key === "Enter" && void connectForm()}
          placeholder="••••••••"
        />
      </label>
      <div className="conn-actions">
        <button className="btn primary" onClick={() => void connectForm()} title="连接">
          连接
        </button>
        <button className="btn" onClick={() => void saveForm()} title="保存为连接">
          保存
        </button>
        <button
          className="btn danger-outline"
          onClick={() => activeId && void closeSession(activeId)}
          disabled={!activeId}
          title="断开当前会话"
        >
          断开
        </button>
        <button className="btn success" onClick={() => void connectForm()} title="新建会话">
          + 新会话
        </button>
      </div>
    </div>
  );
}
