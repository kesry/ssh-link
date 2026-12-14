import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useStore, type SettingsTab } from "../store";
import { themedAlert } from "../dialog";
import type { Settings } from "../types";
import { api } from "../api";
import { Dropdown } from "./Dropdown";
import { Icon } from "./Icon";
import { AiSettings } from "./AiSettings";

const AUTHOR = "kesry";
const CONTACT = "2011939212@qq.com";
const PROJECT_URL = "https://github.com/kesry/ssh-link";

const ACCENTS = ["#2f81f7", "#3fb950", "#a371f7", "#f78166", "#d29922", "#39c5cf"];

const FONT_PRESETS: Array<{ name: string; value: string }> = [
  { name: "JetBrains Mono", value: "'JetBrains Mono', Menlo, Consolas, monospace" },
  { name: "Fira Code", value: "'Fira Code', Menlo, Consolas, monospace" },
  { name: "Cascadia Code", value: "'Cascadia Code', Consolas, monospace" },
  { name: "Source Code Pro", value: "'Source Code Pro', Menlo, monospace" },
  { name: "Consolas", value: "Consolas, 'Courier New', monospace" },
  { name: "Menlo / Monaco", value: "Menlo, Monaco, monospace" },
  { name: "Courier New", value: "'Courier New', Courier, monospace" },
  { name: "系统等宽字体", value: "monospace" },
];

export function SettingsDialog() {
  const { settings, settingsTab, saveSettings, closeSettings } = useStore();
  const accent = useStore((s) => s.accent);
  const setAccent = useStore((s) => s.setAccent);
  const [form, setForm] = useState<Settings>(settings);
  const [tab, setTab] = useState<SettingsTab>(settingsTab);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [version, setVersion] = useState("");

  useEffect(() => {
    void api.appVersion().then(setVersion).catch(() => setVersion(""));
  }, []);

  useEffect(() => setForm(settings), [settings]);

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    setForm((f) => ({ ...f, [key]: value }));

  const pickDir = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "选择数据保存位置",
      });
      if (typeof picked === "string" && picked.trim()) {
        set("dataDir", picked);
      }
    } catch (e) {
      setError(`打开文件夹选择器失败：${String(e)}`);
    }
  };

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

  const presetValue = FONT_PRESETS.some((p) => p.value === form.fontFamily)
    ? form.fontFamily
    : "";

  const checkUpdate = async () => {
    setError("");
    try {
      const res = await fetch("https://api.github.com/repos/kesry/ssh-link/releases/latest");
      const data = await res.json();
      const latest = data?.tag_name ?? "";
      if (latest && version && latest !== `v${version}`) {
        void themedAlert(
          "检查更新",
          `发现新版本 ${latest}（当前 v${version}）\n\n请前往项目地址下载。`,
        );
      } else {
        void themedAlert("检查更新", `已是最新版本（v${version}）。`);
      }
    } catch (e) {
      setError(`检查更新失败：${String(e)}`);
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={closeSettings}>
      <div className="dialog settings-dialog" onMouseDown={(e) => e.stopPropagation()}>
        <header className="dialog-header">
          <h2>设置</h2>
          <button className="icon-btn" onClick={closeSettings} title="关闭"><Icon name="close" size={12} /></button>
        </header>

        <div className="settings-body">
          <nav className="settings-nav">
            <button
              className={tab === "storage" ? "active" : ""}
              onClick={() => setTab("storage")}
            >
              <Icon name="folder" size={13} /> 存储
            </button>
            <button className={tab === "general" ? "active" : ""} onClick={() => setTab("general")}>
              <Icon name="sun" size={13} /> 通用
            </button>
            <button className={tab === "host" ? "active" : ""} onClick={() => setTab("host")}>
              <Icon name="server" size={13} /> 主机
            </button>
            <button className={tab === "ai" ? "active" : ""} onClick={() => setTab("ai")}>
              <Icon name="chip" size={13} /> AI 助手
            </button>
            <button className={tab === "about" ? "active" : ""} onClick={() => setTab("about")}>
              <Icon name="info" size={13} /> 关于
            </button>
          </nav>

          <div className="settings-content">
            {tab === "storage" && (
              <>
                <div className="field">
                  <span>
                    数据保存位置 <em>*</em>
                  </span>
                  <div className="dir-picker">
                    <input
                      value={form.dataDir ?? ""}
                      onChange={(e) => set("dataDir", e.target.value)}
                      placeholder="点击「浏览…」选择文件夹，或直接输入路径"
                    />
                    <button className="btn" onClick={() => void pickDir()}>
                      浏览…
                    </button>
                  </div>
                  <small className="field-hint">
                    主机、用户名与密码会以 AES-256-GCM 加密后保存在此目录下的 hosts.enc，不会明文落盘。
                  </small>
                </div>
                <div className="settings-note">未设置数据保存位置时，不允许创建连接。</div>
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

                <div className="field">
                  <span>主题强调色</span>
                  <div className="accent-row">
                    {ACCENTS.map((c) => (
                      <button
                        key={c}
                        className={`accent-dot ${accent.toLowerCase() === c.toLowerCase() ? "active" : ""}`}
                        style={{ background: c }}
                        title={c}
                        onClick={() => setAccent(c)}
                      />
                    ))}
                    <label className="accent-custom" title="自定义颜色">
                      <input
                        type="color"
                        value={accent}
                        onChange={(e) => setAccent(e.target.value)}
                      />
                      <span>自定义</span>
                    </label>
                  </div>
                  <small className="field-hint">
                    该颜色会应用到按钮、高亮、选中状态等全局强调元素。
                  </small>
                </div>

                <div className="field">
                  <span>终端字体</span>
                  <Dropdown
                    value={presetValue}
                    onChange={(v) => set("fontFamily", v)}
                    placeholder="选择常用字体…"
                    options={FONT_PRESETS.map((p) => ({
                      value: p.value,
                      label: p.name,
                    }))}
                  />
                  <input
                    value={form.fontFamily}
                    onChange={(e) => set("fontFamily", e.target.value)}
                    placeholder="也可直接输入字体名或 CSS font-family"
                  />
                  <small className="field-hint">
                    可从上方的常用字体中选择，或直接输入自定义字体（如 <code>Fira Code</code>）。
                  </small>
                </div>

                <div className="field">
                  <span>终端排版</span>
                  <div className="field-inline wrap">
                    <label className="inline-field">
                      <span>字号</span>
                      <input
                        className="text-input narrow"
                        type="number"
                        min={9}
                        max={28}
                        value={form.fontSize}
                        onChange={(e) => set("fontSize", Number(e.target.value) || 13)}
                      />
                    </label>
                    <label className="inline-field">
                      <span>行高</span>
                      <input
                        className="text-input narrow"
                        type="number"
                        min={80}
                        max={220}
                        step={5}
                        value={form.lineHeight}
                        onChange={(e) => set("lineHeight", Number(e.target.value) || 100)}
                      />
                    </label>
                    <label className="inline-field">
                      <span>文字间距 (px)</span>
                      <input
                        className="text-input narrow"
                        type="number"
                        min={-2}
                        max={10}
                        value={form.letterSpacing}
                        onChange={(e) => set("letterSpacing", Number(e.target.value) || 0)}
                      />
                    </label>
                    <button
                      className="btn ghost small"
                      title="恢复默认排版"
                      onClick={() =>
                        setForm((f) => ({ ...f, fontSize: 13, lineHeight: 100, letterSpacing: 0 }))
                      }
                    >
                      恢复默认
                    </button>
                  </div>
                  <small className="field-hint">
                    行高以 100 为基准（100 = 1.0 倍，120 = 1.2 倍）；间距可为负值让字符更紧凑。
                  </small>
                </div>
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

            {tab === "ai" && <AiSettings />}

            {tab === "about" && (
              <div className="about-panel">
                <div className="about-logo"><Icon name="bolt" size={16} /> SSH LINK</div>
                <div className="about-row">
                  <span>当前版本</span>
                  <b>v{version || "—"}</b>
                </div>
                <div className="about-row">
                  <span>项目地址</span>
                  <a href={PROJECT_URL} target="_blank" rel="noreferrer">
                    {PROJECT_URL}
                  </a>
                </div>
                <div className="about-row">
                  <span>作者</span>
                  <b>{AUTHOR}</b>
                </div>
                <div className="about-row">
                  <span>联系方式</span>
                  <a href={`mailto:${CONTACT}`}>{CONTACT}</a>
                </div>
                <button className="btn" onClick={() => void checkUpdate()}>
                  检查更新
                </button>
              </div>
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
