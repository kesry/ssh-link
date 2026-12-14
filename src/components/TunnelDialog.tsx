import { useEffect, useState } from "react";
import { api } from "../api";
import type { SessionInfo, TunnelInfo, TunnelKind } from "../types";
import { Icon } from "./Icon";
import { themedAlert, themedConfirm } from "../dialog";

/**
 * SSH 隧道（端口转发）管理窗口，风格参考 Xshell 的隧道面板：
 * 上半部分列出已建立的隧道，下半部分用于新建。
 */
export function TunnelDialog({
  session,
  onClose,
}: {
  session: SessionInfo;
  onClose: () => void;
}) {
  const [list, setList] = useState<TunnelInfo[]>([]);
  const [kind, setKind] = useState<TunnelKind>("local");
  const [listenHost, setListenHost] = useState("127.0.0.1");
  const [listenPort, setListenPort] = useState("8080");
  const [targetHost, setTargetHost] = useState("127.0.0.1");
  const [targetPort, setTargetPort] = useState("80");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const refresh = () => {
    void api
      .tunnelList(session.id)
      .then(setList)
      .catch(() => setList([]));
  };

  useEffect(() => {
    refresh();
    // Live connection counters.
    const t = window.setInterval(refresh, 2000);
    return () => window.clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.id]);

  const isLocal = kind === "local";

  const start = async () => {
    setError("");
    const lp = Number(listenPort);
    const tp = Number(targetPort);
    if (!Number.isFinite(lp) || lp <= 0 || lp > 65535) {
      setError("请填写有效的本地端口（1-65535）");
      return;
    }
    if (isLocal && (!targetHost.trim() || !Number.isFinite(tp) || tp <= 0 || tp > 65535)) {
      setError("请填写有效的目标地址与端口");
      return;
    }
    setBusy(true);
    try {
      await api.tunnelStart(session.id, {
        kind,
        listenHost: listenHost.trim() || "127.0.0.1",
        listenPort: lp,
        targetHost: isLocal ? targetHost.trim() : "",
        targetPort: isLocal ? tp : 0,
      });
      refresh();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const stop = async (t: TunnelInfo) => {
    const ok = await themedConfirm(
      "停止隧道",
      `确定停止 ${describeListen(t)} 的隧道吗？正在使用该端口的连接会被中断。`,
    );
    if (!ok) return;
    try {
      await api.tunnelStop(t.id);
      refresh();
    } catch (e) {
      void themedAlert("停止隧道", String(e));
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div
        className="dialog tunnel-dialog"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="SSH 隧道"
      >
        <header className="dialog-header">
          <h2>SSH 隧道 · {session.name}</h2>
          <button className="icon-btn" onClick={onClose} title="关闭">
            <Icon name="close" size={12} />
          </button>
        </header>

        <div className="dialog-body tunnel-body">
          <section className="tunnel-section">
            <div className="tunnel-section-head">
              <span>
                <Icon name="tunnel" size={13} /> 已建立的隧道
              </span>
              <span className="card-meta">{list.length} 条</span>
            </div>
            {list.length === 0 ? (
              <div className="tunnel-empty">还没有隧道。在下方新建一条即可开始转发。</div>
            ) : (
              <div className="tunnel-list">
                {list.map((t) => (
                  <div className="tunnel-item" key={t.id}>
                    <span className={`tunnel-kind ${t.kind}`}>
                      {t.kind === "local" ? "本地" : "动态"}
                    </span>
                    <span className="tunnel-route mono">
                      {describeListen(t)}
                      {t.kind === "local" ? ` → ${t.targetHost}:${t.targetPort}` : " → SOCKS5"}
                    </span>
                    <span className="tunnel-conns" title="当前连接数">
                      {t.activeConnections}
                    </span>
                    <button className="tunnel-stop" title="停止" onClick={() => void stop(t)}>
                      <Icon name="stop" size={11} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>

          <section className="tunnel-section">
            <div className="tunnel-section-head">
              <span>
                <Icon name="plus" size={13} /> 新建隧道
              </span>
            </div>

            <div className="field">
              <span>转发类型</span>
              <div className="segmented small" role="radiogroup" aria-label="转发类型">
                <button
                  role="radio"
                  aria-checked={isLocal}
                  className={isLocal ? "active" : ""}
                  onClick={() => setKind("local")}
                >
                  本地转发
                </button>
                <button
                  role="radio"
                  aria-checked={!isLocal}
                  className={!isLocal ? "active" : ""}
                  onClick={() => setKind("dynamic")}
                >
                  动态 (SOCKS5)
                </button>
              </div>
              <small className="field-hint">
                {isLocal
                  ? "把本机端口的连接，经服务器转发到目标地址（相当于 ssh -L）。"
                  : "在本机提供 SOCKS5 代理，浏览时经服务器转发（相当于 ssh -D）。"}
              </small>
            </div>

            <div className="field-row">
              <label className="field">
                <span>本地地址</span>
                <input
                  value={listenHost}
                  onChange={(e) => setListenHost(e.target.value)}
                  placeholder="127.0.0.1"
                  spellCheck={false}
                />
              </label>
              <label className="field narrow2">
                <span>本地端口</span>
                <input
                  type="number"
                  min={1}
                  max={65535}
                  value={listenPort}
                  onChange={(e) => setListenPort(e.target.value)}
                />
              </label>
            </div>

            {isLocal && (
              <div className="field-row">
                <label className="field">
                  <span>目标地址</span>
                  <input
                    value={targetHost}
                    onChange={(e) => setTargetHost(e.target.value)}
                    placeholder="10.0.0.5 或内网域名"
                    spellCheck={false}
                  />
                </label>
                <label className="field narrow2">
                  <span>目标端口</span>
                  <input
                    type="number"
                    min={1}
                    max={65535}
                    value={targetPort}
                    onChange={(e) => setTargetPort(e.target.value)}
                  />
                </label>
              </div>
            )}

            {error && <div className="settings-error">{error}</div>}
          </section>
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            关闭
          </button>
          <button className="btn primary" disabled={busy} onClick={() => void start()}>
            {busy ? "启动中…" : "启动隧道"}
          </button>
        </footer>
      </div>
    </div>
  );
}

function describeListen(t: TunnelInfo) {
  return `${t.listenHost}:${t.listenPort}`;
}
