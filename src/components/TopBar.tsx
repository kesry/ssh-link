import { getCurrentWindow } from "@tauri-apps/api/window";
import { useStore } from "../store";
import { Icon } from "./Icon";
import { useAnchoredPopover } from "../useAnchoredPopover";

export function TopBar() {
  const win = getCurrentWindow();
  const theme = useStore((s) => s.theme);
  const toggleTheme = useStore((s) => s.toggleTheme);
  const openSettings = useStore((s) => s.openSettings);
  const notices = useStore((s) => s.notices);
  const clearNotices = useStore((s) => s.clearNotices);
  const openRecordingPlayer = useStore((s) => s.openRecordingPlayer);
  const hasMasterPassword = useStore((s) => s.hasMasterPassword);
  const lockHosts = useStore((s) => s.lockHosts);
  const noticesPop = useAnchoredPopover<HTMLButtonElement>();

  return (
    <header className="topbar" data-tauri-drag-region>
      <div className="topbar-left" data-tauri-drag-region>
        {/* macOS-style traffic lights */}
        <div className="traffic-lights">
          <button
            className="traffic close"
            title="关闭"
            onClick={() => void win.close()}
            aria-label="关闭"
          >
            <Icon name="close" size={8} className="traffic-icon" />
          </button>
          <button
            className="traffic min"
            title="最小化"
            onClick={() => void win.minimize()}
            aria-label="最小化"
          >
            <Icon name="minimize" size={8} className="traffic-icon" />
          </button>
          <button
            className="traffic max"
            title="最大化"
            onClick={() => void win.toggleMaximize()}
            aria-label="最大化"
          >
            <Icon name="maximize" size={8} className="traffic-icon" />
          </button>
        </div>
        <span className="logo-divider" />
        <Icon name="bolt" size={15} className="logo-mark" />
        <span className="logo-text">SSH LINK</span>
        <span className="logo-sub">VPS 远程终端 · 串口</span>
      </div>

      <div className="topbar-right">
        <button className="win-btn" title="播放录屏" onClick={() => openRecordingPlayer()}>
          <Icon name="play" size={13} />
        </button>
        {hasMasterPassword && (
          <button
            className="win-btn"
            title="锁定主机（需要重新输入主密码）"
            onClick={() => void lockHosts()}
          >
            <Icon name="lock" size={14} />
          </button>
        )}
        <button className="win-btn" title="切换主题" onClick={toggleTheme}>
          <Icon name={theme === "dark" ? "sun" : "moon"} size={14} />
        </button>
        <div className="notice-wrap">
          <button
            ref={noticesPop.anchorRef}
            className="win-btn"
            title="通知"
            onClick={noticesPop.toggle}
          >
            <Icon name="bell" size={14} />
            {notices.length > 0 && <span className="notice-dot" />}
          </button>
          {noticesPop.open && (
            <div
              ref={noticesPop.panelRef}
              className="ctx-menu notice-menu"
              style={{ top: noticesPop.pos.top, right: noticesPop.pos.right }}
            >
              <div className="notice-head">
                <span>通知{notices.length > 0 ? `（${notices.length}）` : ""}</span>
                <button
                  className="cmd-pop-link"
                  disabled={notices.length === 0}
                  onClick={() => clearNotices()}
                >
                  清空
                </button>
              </div>
              {notices.length === 0 ? (
                <div className="notice-empty">暂无通知</div>
              ) : (
                notices.map((n, i) => (
                  <div className="notice-item" key={i}>
                    {n}
                  </div>
                ))
              )}
            </div>
          )}
        </div>
        <button className="win-btn" title="设置" onClick={() => openSettings()}>
          <Icon name="settings" size={14} />
        </button>
      </div>
    </header>
  );
}