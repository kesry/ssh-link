import { useEffect, useState } from "react";
import { emptyHost, type AuthMethod, type HostConfig } from "../types";

export function HostDialog({
  host,
  onSave,
  onClose,
}: {
  host?: HostConfig;
  onSave: (host: HostConfig) => void;
  onClose: () => void;
}) {
  const [form, setForm] = useState<HostConfig>(emptyHost());

  useEffect(() => {
    if (host && host.id) setForm({ ...host });
    else setForm(emptyHost());
  }, [host]);

  const set = <K extends keyof HostConfig>(key: K, value: HostConfig[K]) =>
    setForm((f) => ({ ...f, [key]: value }));

  const setAuth = (auth: AuthMethod) => setForm((f) => ({ ...f, auth }));

  const submit = () => {
    if (!form.name.trim() || !form.host.trim() || !form.username.trim()) return;
    onSave({ ...form, id: form.id || crypto.randomUUID() });
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div className="dialog" onMouseDown={(e) => e.stopPropagation()}>
        <header className="dialog-header">
          <h2>{form.id ? "编辑连接" : "新建连接"}</h2>
          <button className="icon-btn" onClick={onClose}>
            ×
          </button>
        </header>

        <div className="dialog-body">
          <label className="field">
            <span>名称</span>
            <input
              value={form.name}
              onChange={(e) => set("name", e.target.value)}
              placeholder="生产服务器"
              autoFocus
            />
          </label>

          <div className="field-row">
            <label className="field">
              <span>主机地址</span>
              <input
                value={form.host}
                onChange={(e) => set("host", e.target.value)}
                placeholder="example.com"
              />
            </label>
            <label className="field narrow">
              <span>端口</span>
              <input
                type="number"
                value={form.port}
                onChange={(e) => set("port", Number(e.target.value) || 22)}
              />
            </label>
          </div>

          <div className="field-row">
            <label className="field">
              <span>用户名</span>
              <input
                value={form.username}
                onChange={(e) => set("username", e.target.value)}
                placeholder="root"
              />
            </label>
            <label className="field">
              <span>分组</span>
              <input
                value={form.group}
                onChange={(e) => set("group", e.target.value)}
                placeholder="（无）"
              />
            </label>
          </div>

          <div className="field">
            <span>认证方式</span>
            <div className="segmented">
              {(
                [
                  ["agent", "SSH 代理"],
                  ["password", "密码"],
                  ["privateKey", "私钥"],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  className={form.auth.type === value ? "active" : ""}
                  onClick={() =>
                    setAuth(
                      value === "password"
                        ? { type: "password", password: "" }
                        : value === "privateKey"
                          ? { type: "privateKey", keyPath: "", passphrase: null }
                          : { type: "agent" },
                    )
                  }
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {form.auth.type === "password" && (
            <label className="field">
              <span>密码</span>
              <input
                type="password"
                value={form.auth.password}
                onChange={(e) => setAuth({ type: "password", password: e.target.value })}
                placeholder="••••••••"
              />
            </label>
          )}

          {form.auth.type === "privateKey" && (
            <>
              <label className="field">
                <span>私钥路径</span>
                <input
                  value={form.auth.keyPath}
                  onChange={(e) =>
                    setAuth({
                      type: "privateKey",
                      keyPath: e.target.value,
                      passphrase: form.auth.type === "privateKey" ? form.auth.passphrase : null,
                    })
                  }
                  placeholder="~/.ssh/id_ed25519"
                />
              </label>
              <label className="field">
                <span>私钥口令（可选）</span>
                <input
                  type="password"
                  value={
                    form.auth.type === "privateKey" && form.auth.passphrase
                      ? form.auth.passphrase
                      : ""
                  }
                  onChange={(e) =>
                    setAuth({
                      type: "privateKey",
                      keyPath: form.auth.type === "privateKey" ? form.auth.keyPath : "",
                      passphrase: e.target.value || null,
                    })
                  }
                  placeholder="（无）"
                />
              </label>
            </>
          )}

          <div className="field-row">
            <label className="field">
              <span>终端类型</span>
              <input
                value={form.terminal}
                onChange={(e) => set("terminal", e.target.value)}
              />
            </label>
            <label className="field narrow">
              <span>保活间隔（秒）</span>
              <input
                type="number"
                value={form.keepaliveInterval}
                onChange={(e) => set("keepaliveInterval", Number(e.target.value) || 0)}
              />
            </label>
          </div>

          <label className="field">
            <span>备注</span>
            <textarea
              rows={2}
              value={form.notes}
              onChange={(e) => set("notes", e.target.value)}
              placeholder="可选备注…"
            />
          </label>
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            取消
          </button>
          <button className="btn primary" onClick={submit}>
            保存
          </button>
        </footer>
      </div>
    </div>
  );
}
