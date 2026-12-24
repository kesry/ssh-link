import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useStore, type SettingsTab } from "../store";
import { themedAlert, themedConfirm } from "../dialog";
import type { Settings } from "../types";
import { api } from "../api";
import { Dropdown } from "./Dropdown";
import { Icon } from "./Icon";
import { AiSettings } from "./AiSettings";

const AUTHOR = "kesry";
const CONTACT = "2011939212@qq.com";
const PROJECT_URL = "https://github.com/kesry/ssh-link";

/** Parse "v1.2.3" / "1.2.3" into numeric parts. */
function parseVersion(value: string): [number, number, number] | null {
  const m = value.trim().replace(/^v/i, "").match(/^(\d+)\.(\d+)\.(\d+)/);
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

/** Is `latest` newer than `current`? Falls back to plain inequality. */
function isNewerVersion(latest: string, current: string): boolean {
  const a = parseVersion(latest);
  const b = parseVersion(current);
  if (!a || !b) return latest.trim().replace(/^v/i, "") !== current.trim();
  for (let i = 0; i < 3; i++) {
    if (a[i] > b[i]) return true;
    if (a[i] < b[i]) return false;
  }
  return false;
}

/** Trim release notes so the dialog stays readable. */
function shortNotes(body: string | undefined | null): string {
  const text = (body ?? "").trim();
  if (!text) return "";
  const lines = text.split("\n").slice(0, 12).join("\n");
  return lines.length > 700 ? `${lines.slice(0, 700)}…` : lines;
}

type ReleaseAsset = { name?: string; browser_download_url?: string };

/** Which installer to grab for the platform we are running on. */
function pickAsset(assets: ReleaseAsset[] | undefined): string | null {
  const list = (assets ?? []).filter((a) => a.browser_download_url);
  if (list.length === 0) return null;

  const ua = typeof navigator === "undefined" ? "" : navigator.userAgent;
  const wants = /Windows/i.test(ua)
    ? [/\.exe$/i, /\.msi$/i]
    : /Macintosh|Mac OS X/i.test(ua)
      ? [/\.dmg$/i]
      : // Linux: AppImage 免安装，优先；其次 deb
        [/\.AppImage$/i, /\.deb$/i];

  for (const re of wants) {
    const hit = list.find((a) => re.test(a.name ?? ""));
    if (hit?.browser_download_url) return hit.browser_download_url;
  }
  // Any asset at all beats sending the user to the release page.
  return list[0].browser_download_url ?? null;
}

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
  const [checking, setChecking] = useState(false);
  /** Populated when a newer release is available. */
  /** `url` 优先指向与当前系统匹配的安装包，找不到时退回发布页。 */
  const [update, setUpdate] = useState<{ version: string; url: string; notes: string } | null>(
    null,
  );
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
    setChecking(true);
    try {
      const res = await fetch(
        `https://api.github.com/repos/kesry/ssh-link/releases/latest?t=${Date.now()}`,
        { headers: { Accept: "application/vnd.github+json" } },
      );
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = (await res.json()) as {
        tag_name?: string;
        html_url?: string;
        body?: string;
        assets?: ReleaseAsset[];
      };
      const latest = (data.tag_name ?? "").trim();
      if (!latest) throw new Error("发布信息里没有版本号");

      if (isNewerVersion(latest, version)) {
        setUpdate({
          version: latest,
          // Straight to the installer for this platform when we can find one.
          url:
            pickAsset(data.assets) ||
            data.html_url ||
            `${PROJECT_URL}/releases/latest`,
          notes: shortNotes(data.body),
        });
      } else {
        void themedAlert("检查更新", `已是最新版本（v${version}）。`);
      }
    } catch (e) {
      // GitHub is not always reachable; offer the download page instead of
      // leaving the user with an error message only.
      const ok = await themedConfirm(
        "检查更新失败",
        `无法获取版本信息：${e instanceof Error ? e.message : String(e)}\n\n要打开下载页面手动查看吗？`,
      );
      if (ok) void openDownloadPage();
    } finally {
      setChecking(false);
    }
  };

  /** 安装命令行工具，并提示用法。 */
  const installCli = async () => {
    try {
      const path = await api.cliInstall();
      await themedAlert(
        "命令行工具",
        `已安装：${path}\n\n用法与 ssh 相同：\n  ssh-link root@10.0.0.5\n  ssh-link root@10.0.0.5 -p 2222 -i ~/.ssh/id_ed25519\n\n如果提示找不到命令，请把 ~/.local/bin 加入 PATH 后重开终端。`,
      );
    } catch (e) {
      void themedAlert("命令行工具", `安装失败：${e instanceof Error ? e.message : String(e)}`);
    }
  };

  /** Open the release page in the system browser. */
  const openDownloadPage = async () => {
    const url = update?.url || `${PROJECT_URL}/releases/latest`;
    try {
      await api.openExternal(url);
      setUpdate(null);
    } catch (e) {
      void themedAlert("打开下载页", String(e));
    }
  };

  return (
    <>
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

                <div className="field">
                  <span>诊断日志</span>
                  <label className="checkbox-row">
                    <input
                      type="checkbox"
                      checked={form.logEnabled}
                      onChange={(e) => set("logEnabled", e.target.checked)}
                    />
                    写入诊断日志（数据目录下 adb.log）
                  </label>
                  <div className="segmented">
                    {(["off", "error", "info", "debug"] as const).map((lv) => (
                      <button
                        key={lv}
                        className={form.logLevel === lv ? "active" : ""}
                        disabled={!form.logEnabled}
                        onClick={() => set("logLevel", lv)}
                      >
                        {lv === "off" ? "关闭" : lv === "error" ? "仅错误" : lv === "info" ? "常规" : "详细"}
                      </button>
                    ))}
                  </div>
                  <small className="field-hint">
                    ADB 连不上时可打开「详细」，然后把数据目录下的 adb.log 发给我定位。
                  </small>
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
                  <span>空闲自动锁定</span>
                  <div className="segmented">
                    {[
                      { label: "关闭", value: 0 },
                      { label: "5 分钟", value: 5 },
                      { label: "15 分钟", value: 15 },
                      { label: "30 分钟", value: 30 },
                      { label: "60 分钟", value: 60 },
                    ].map((opt) => (
                      <button
                        key={opt.value}
                        className={form.autoLockMinutes === opt.value ? "active" : ""}
                        onClick={() => set("autoLockMinutes", opt.value)}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                  <small className="field-hint">
                    闲置一段时间后忘记主密码、回到锁屏。需要先设置主密码；窗口最小化时不会触发。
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
                <div className="update-actions">
                  <button
                    className="btn"
                    disabled={checking}
                    onClick={() => void checkUpdate()}
                  >
                    {checking ? "检查中…" : "检查更新"}
                  </button>
                  <button className="btn ghost" onClick={() => void installCli()}>
                    安装命令行
                  </button>
                </div>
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

    {update && (
      <div className="dialog-backdrop" onMouseDown={() => setUpdate(null)}>
        <div
          className="dialog prompt-dialog update-dialog"
          onMouseDown={(e) => e.stopPropagation()}
          role="dialog"
          aria-modal="true"
          aria-label="发现新版本"
        >
          <header className="dialog-header">
            <h2>发现新版本</h2>
            <button className="icon-btn" onClick={() => setUpdate(null)} title="关闭">
              <Icon name="close" size={12} />
            </button>
          </header>

          <div className="dialog-body prompt-body">
            <p className="update-versions">
              <span className="update-ver new">{update.version}</span>
              <span className="update-arrow">←</span>
              <span className="update-ver cur">当前 v{version}</span>
            </p>
            {update.notes ? (
              <pre className="update-notes">{update.notes}</pre>
            ) : (
              <p className="prompt-msg">新版本已发布，点击下方按钮前往下载页面。</p>
            )}
          </div>

          <footer className="dialog-footer">
            <button className="btn ghost" onClick={() => setUpdate(null)}>
              稍后
            </button>
            <button className="btn primary" onClick={() => void openDownloadPage()}>
              去更新
            </button>
          </footer>
        </div>
      </div>
    )}
    </>
  );
}
