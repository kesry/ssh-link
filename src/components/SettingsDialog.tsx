import { useEffect, useState } from "react";
import { useStore } from "../store";
import type { Settings } from "../types";

export function SettingsDialog() {
  const { settings, saveSettings, closeSettings } = useStore();
  const [form, setForm] = useState<Settings>(settings);
  const [tab, setTab] = useState<"general" | "host" | "storage">("storage");
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);

  useEffect(() => setForm(settings), [settings]);

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    setForm((f) => ({ ...f, [key]: value }));

  const submit = async () => {
    setError("");
    if (!form.dataDir || !form.dataDir.trim()) {
      setError("必须设置数据保存位置，否则无法创建连接。");
      setTab("storage");
      return;
    }
    try {
      await saveSettings({ ...form, dataDir: form.dataDir.trim() });
      setSaved(true);
      window.setTimeout(() => setSaved(false), 1500);
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={closeSettings}>
      <div className="dialog settings-dialog" onMouseDown={(e) => e.stopPropagation()}>
        <header className="dialog-header">
          <h2>设置</h2>
          <button className="icon-btn" onClick={closeSettings}>
            ×
          </button>
        </header>

        <div className="settings-body">
          <nav className="settings-nav">
            <button
              className={tab === "storage" ? "active" : ""}
              onClick={() => setTab("storage")}
            >
              📁 存储
            </button>
            <button className={tab === "general" ? "active" : ""} onClick={() => setTab("general")}>
              🎨 通用
            </button>
            <button className={tab === "host" ? "active" : ""} onClick={() => setTab("host")}>
              🖥 主机
            </button>
          </nav>

          <div className="settings-content">
            {tab === "storage" && (
              <>
                <label className="field">
                  <span>
                    数据保存位置 <em>*</em>
                  </span>
                  <input
                    value={form.dataDir ?? ""}
                    onChange={(e) => set("dataDir", e.target.value)}
                    placeholder="例如 D:\\ssh-link-data 或 /home/user/.ssh-link"
                  />
                  <small className="field-hint">
                    主机、用户名与密码会以 AES-256-GCM 加密后保存在此目录下的 hosts.enc，不会明文落盘。
                  </small>
                </label>
                <div className="settings-note">
                  未设置数据保存位置时，不允许创建连接。
                </div>
              </>
            )}

            {tab === "general" && (
              <>
                <div className="field">
                  <span>主题</span>
                  <div className="segmented">
                    <button
                      className={form.theme === "dark" ? "active" : ""}
                      onClick={() => set("theme", "dark")}
                    >
                      暗色
                    </button>
                    <button
                      className={form.theme === "light" ? "active" : ""}
                      onClick={() => set("theme", "light")}
                    >
                      亮色
                    </button>
                  </div>
                </div>
                <label className="field">
                  <span>终端字体</span>
                  <input
                    value={form.fontFamily}
                    onChange={(e) => set("fontFamily", e.target.value)}
                  />
                </label>
                <label className="field narrow">
                  <span>终端字号</span>
                  <input
                    type="number"
                    min={9}
                    max={28}
                    value={form.fontSize}
                    onChange={(e) => set("fontSize", Number(e.target.value) || 13)}
                  />
                </label>
              </>
            )}

            {tab === "host" && (
              <label className="field narrow">
                <span>保活间隔（秒，0 表示关闭）</span>
                <input
                  type="number"
                  min={0}
                  value={form.keepaliveInterval}
                  onChange={(e) => set("keepaliveInterval", Number(e.target.value) || 0)}
                />
              </label>
            )}
          </div>
        </div>

        <footer className="dialog-footer">
          {error && <span className="settings-error">{error}</span>}
          {saved && <span className="settings-saved">已保存</span>}
          <button className="btn ghost" onClick={closeSettings}>
            关闭
          </button>
          <button className="btn primary" onClick={() => void submit()}>
            保存
          </button>
        </footer>
      </div>
    </div>
  );
}
