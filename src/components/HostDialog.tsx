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
          <h2>{form.id ? "Edit connection" : "New connection"}</h2>
          <button className="icon-btn" onClick={onClose}>
            ×
          </button>
        </header>

        <div className="dialog-body">
          <label className="field">
            <span>Name</span>
            <input
              value={form.name}
              onChange={(e) => set("name", e.target.value)}
              placeholder="Production server"
              autoFocus
            />
          </label>

          <div className="field-row">
            <label className="field">
              <span>Host</span>
              <input
                value={form.host}
                onChange={(e) => set("host", e.target.value)}
                placeholder="example.com"
              />
            </label>
            <label className="field narrow">
              <span>Port</span>
              <input
                type="number"
                value={form.port}
                onChange={(e) => set("port", Number(e.target.value) || 22)}
              />
            </label>
          </div>

          <div className="field-row">
            <label className="field">
              <span>Username</span>
              <input
                value={form.username}
                onChange={(e) => set("username", e.target.value)}
                placeholder="root"
              />
            </label>
            <label className="field">
              <span>Group</span>
              <input
                value={form.group}
                onChange={(e) => set("group", e.target.value)}
                placeholder="(none)"
              />
            </label>
          </div>

          <div className="field">
            <span>Authentication</span>
            <div className="segmented">
              {(
                [
                  ["agent", "Agent"],
                  ["password", "Password"],
                  ["privateKey", "Private key"],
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
              <span>Password</span>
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
                <span>Private key path</span>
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
                <span>Passphrase (optional)</span>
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
                  placeholder="(none)"
                />
              </label>
            </>
          )}

          <div className="field-row">
            <label className="field">
              <span>Terminal type</span>
              <input
                value={form.terminal}
                onChange={(e) => set("terminal", e.target.value)}
              />
            </label>
            <label className="field narrow">
              <span>Keep-alive (s)</span>
              <input
                type="number"
                value={form.keepaliveInterval}
                onChange={(e) => set("keepaliveInterval", Number(e.target.value) || 0)}
              />
            </label>
          </div>

          <label className="field">
            <span>Notes</span>
            <textarea
              rows={2}
              value={form.notes}
              onChange={(e) => set("notes", e.target.value)}
              placeholder="Optional notes…"
            />
          </label>
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" onClick={submit}>
            Save
          </button>
        </footer>
      </div>
    </div>
  );
}
