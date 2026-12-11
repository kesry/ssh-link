import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useStore } from "../store";

export function TopBar() {
  const win = getCurrentWindow();
  const theme = useStore((s) => s.theme);
  const toggleTheme = useStore((s) => s.toggleTheme);
  const openSettings = useStore((s) => s.openSettings);
  const notices = useStore((s) => s.notices);
  const clearNotices = useStore((s) => s.clearNotices);
  const openRecordingPlayer = useStore((s) => s.openRecordingPlayer);
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const close = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, []);

  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left" data-tauri-drag-region>
        <svg className="logo-mark" width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden>
          <path d="M13 2 4.5 13.5h6L11 22l8.5-11.5h-6L13 2z" />
        </svg>
        <span className="logo-text">SSH LINK</span>
        <span className="logo-sub">VPS 远程终端 · 串口</span>
      </div>
      <div className="topbar-right">
        <button
          className="win-btn"
          title="播放录屏"
          onClick={() => openRecordingPlayer()}
        >
          ▶
        </button>
        <button className="win-btn" title="切换主题" onClick={toggleTheme}>
          {theme === "dark" ? "☀" : "🌙"}
        </button>
        <div className="notice-wrap" ref={ref}>
          <button
            className="win-btn"
            title="通知"
            onClick={() => {
              setOpen((v) => !v);
              if (!open && notices.length > 0) clearNotices();
            }}
          >
            🔔
            {notices.length > 0 && <span className="notice-dot" />}
          </button>
          {open && notices.length === 0 && (
            <div className="ctx-menu notice-menu">暂无通知</div>
          )}
          {open && notices.length > 0 && (
            <div className="ctx-menu notice-menu">
              {notices.map((n, i) => (
                <div className="ctx-item" key={i}>
                  {n}
                </div>
              ))}
            </div>
          )}
        </div>
        <button className="win-btn" title="设置" onClick={() => openSettings()}>
          ⚙
        </button>
        <span className="win-sep" />
        <button className="win-btn" title="最小化" onClick={() => void win.minimize()}>
          —
        </button>
        <button className="win-btn" title="最大化" onClick={() => void win.toggleMaximize()}>
          ▢
        </button>
        <button className="win-btn danger" title="关闭" onClick={() => void win.close()}>
          ×
        </button>
      </div>
    </header>
  );
}
