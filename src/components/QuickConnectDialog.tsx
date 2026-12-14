import { useState } from "react";
import { Icon } from "./Icon";
import { useStore } from "../store";
import type { QuickConnect } from "../types";

/**
 * 从链接 / 手动填写打开一个临时终端。
 *
 * 与外部唤起（ssh:// 链接、命令行）等价：不会写入主机文件，也不依赖数据目录。
 */
export function QuickConnectDialog({ onClose }: { onClose: () => void }) {
  const quickConnect = useStore((s) => s.quickConnect);
  const [url, setUrl] = useState("");
  const [host, setHost] = useState("");
  const [port, setPort] = useState("22");
  const [username, setUsername] = useState("root");
  const [password, setPassword] = useState("");
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  /** Fill the manual fields from a pasted URL. */
  const applyUrl = (raw: string) => {
    setUrl(raw);
    const parsed = parseUrl(raw);
    if (!parsed) return;
    setHost(parsed.host);
    setPort(String(parsed.port));
    setUsername(parsed.username);
    setPassword(parsed.password ?? "");
    setTitle(parsed.title ?? "");
    setError("");
  };

  const submit = async () => {
    setError("");
    const target = host.trim() || parseUrl(url)?.host || "";
    const portNum = Number(port);
    if (!target) {
      setError("请填写主机地址，或粘贴一个 ssh:// 链接");
      return;
    }
    if (!Number.isFinite(portNum) || portNum <= 0 || portNum > 65535) {
      setError("请填写有效端口（1-65535）");
      return;
    }
    const req: QuickConnect = {
      host: target,
      port: portNum,
      username: username.trim() || "root",
      password: password ? password : undefined,
      title: title.trim() || undefined,
      terminal: "xterm-256color",
    };
    setBusy(true);
    try {
      await quickConnect(req);
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div
        className="dialog quick-dialog"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="从链接快速连接"
      >
        <header className="dialog-header">
          <h2>从链接快速连接</h2>
          <button className="icon-btn" onClick={onClose} title="关闭">
            <Icon name="close" size={12} />
          </button>
        </header>

        <div className="dialog-body quick-body">
          <p className="settings-hint">
            粘贴堡垒机管理页面提供的链接即可直接打开终端。这种方式打开的会话
            <b> 不会保存到本地主机列表 </b>
            ，关闭后不留下任何记录。程序未启动时，在网页上点击
            <code>ssh://</code> 或 <code>ssh-link://</code> 链接也会自动启动本程序并直接打开终端。
          </p>

          <label className="field">
            <span>链接</span>
            <input
              className="text-input mono"
              value={url}
              onChange={(e) => applyUrl(e.target.value)}
              placeholder="ssh://root@10.0.0.5:22 或 ssh-link://connect?host=…"
              spellCheck={false}
            />
            <small className="field-hint">
              支持 ssh://user@host:port、ssh-link://connect?host=…&amp;user=…&amp;password=…，
              也支持 PuTTY 风格参数。
            </small>
          </label>

          <div className="field-row">
            <label className="field">
              <span>主机地址</span>
              <input
                value={host}
                onChange={(e) => setHost(e.target.value)}
                placeholder="10.0.0.5"
                spellCheck={false}
              />
            </label>
            <label className="field narrow2">
              <span>端口</span>
              <input
                type="number"
                min={1}
                max={65535}
                value={port}
                onChange={(e) => setPort(e.target.value)}
              />
            </label>
          </div>

          <div className="field-row">
            <label className="field">
              <span>用户名</span>
              <input
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="root"
                spellCheck={false}
              />
            </label>
            <label className="field">
              <span>密码（可选）</span>
              <input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="留空则使用 SSH 代理认证"
              />
            </label>
          </div>

          <label className="field">
            <span>标签名称（可选）</span>
            <input
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="默认显示 用户名@主机"
            />
          </label>

          {error && <div className="settings-error">{error}</div>}
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            取消
          </button>
          <button className="btn primary" disabled={busy} onClick={() => void submit()}>
            {busy ? "连接中…" : "打开终端"}
          </button>
        </footer>
      </div>
    </div>
  );
}

/** Mirror of the Rust URL parser, used to pre-fill the form. */
export function parseUrl(raw: string): QuickConnect | null {
  const text = raw.trim();
  const idx = text.indexOf("://");
  if (idx <= 0) return null;
  const scheme = text.slice(0, idx).toLowerCase();
  if (scheme !== "ssh" && scheme !== "ssh-link" && scheme !== "sshlink") return null;

  const rest = text.slice(idx + 3);
  const qIdx = rest.indexOf("?");
  const authority = qIdx >= 0 ? rest.slice(0, qIdx) : rest;
  const query = qIdx >= 0 ? rest.slice(qIdx + 1) : "";

  let host = "";
  let port = 22;
  let username = "";
  let password: string | undefined;

  if (scheme === "ssh" && authority) {
    const at = authority.lastIndexOf("@");
    const userinfo = at >= 0 ? authority.slice(0, at) : "";
    const hostport = at >= 0 ? authority.slice(at + 1) : authority;
    if (userinfo) {
      const colon = userinfo.indexOf(":");
      username = decodeURIComponent(colon >= 0 ? userinfo.slice(0, colon) : userinfo);
      const pass = colon >= 0 ? userinfo.slice(colon + 1) : "";
      if (pass) password = decodeURIComponent(pass);
    }
    const hp = hostport.lastIndexOf(":");
    if (hp > 0) {
      host = decodeURIComponent(hostport.slice(0, hp));
      const p = Number(hostport.slice(hp + 1));
      if (Number.isFinite(p) && p > 0) port = p;
    } else {
      host = decodeURIComponent(hostport);
    }
  }

  let title: string | undefined;
  for (const pair of query.split("&")) {
    if (!pair) continue;
    const eq = pair.indexOf("=");
    const key = (eq >= 0 ? pair.slice(0, eq) : pair).toLowerCase();
    const value = eq >= 0 ? decodeURIComponent(pair.slice(eq + 1)) : "";
    if (key === "host" || key === "hostname") host = value;
    else if (key === "port") {
      const p = Number(value);
      if (Number.isFinite(p) && p > 0) port = p;
    } else if (key === "user" || key === "username" || key === "login") username = value;
    else if (key === "password" || key === "pass" || key === "pw") password = value || undefined;
    else if (key === "title" || key === "name") title = value || undefined;
  }

  if (!host) return null;
  return {
    host,
    port,
    username: username || "root",
    password,
    title,
    terminal: "xterm-256color",
  };
}
