import { getCurrentWindow } from "@tauri-apps/api/window";
import { useStore } from "../store";

export function TopBar() {
  const win = getCurrentWindow();
  const theme = useStore((s) => s.theme);
  const toggleTheme = useStore((s) => s.toggleTheme);
  const openSettings = useStore((s) => s.openSettings);

  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left" data-tauri-drag-region>
        <span className="logo-mark">⚡</span>
        <span className="logo-text">SSH LINK</span>
        <span className="logo-sub">VPS 远程终端 · 串口</span>
      </div>
      <div className="topbar-right">
        <button className="win-btn" title="切换主题" onClick={toggleTheme}>
          {theme === "dark" ? "☀" : "🌙"}
        </button>
        <button className="win-btn" title="通知">🔔</button>
        <button className="win-btn" title="设置" onClick={() => openSettings()}>⚙</button>
        <span className="win-sep" />
        <button className="win-btn" title="最小化" onClick={() => void win.minimize()}>—</button>
        <button className="win-btn" title="最大化" onClick={() => void win.toggleMaximize()}>▢</button>
        <button className="win-btn danger" title="关闭" onClick={() => void win.close()}>×</button>
      </div>
    </header>
  );
}
