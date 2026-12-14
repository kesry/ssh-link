import { useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";
import { copyText } from "../clipboard";

/**
 * Shows a freshly issued access token exactly once.
 *
 * The token is never stored in plain text anywhere, so this dialog is the only
 * chance the user has to copy it. Closing without copying is allowed but warned.
 */
export function TokenDialog({
  token,
  expiresAt,
  onClose,
}: {
  token: string;
  expiresAt: number;
  onClose: () => void;
}) {
  const [copied, setCopied] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const [remaining, setRemaining] = useState(() => formatRemaining(expiresAt));

  useEffect(() => {
    inputRef.current?.select();
    const t = window.setInterval(() => setRemaining(formatRemaining(expiresAt)), 1000);
    return () => window.clearInterval(t);
  }, [expiresAt]);

  const copy = async () => {
    const ok = await copyText(token);
    if (ok) setCopied(true);
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div
        className="dialog prompt-dialog token-dialog"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="访问令牌"
      >
        <header className="dialog-header">
          <h2>访问令牌已生成</h2>
          <button className="icon-btn" onClick={onClose} title="关闭">
            <Icon name="close" size={12} />
          </button>
        </header>

        <div className="dialog-body prompt-body">
          <p className="prompt-msg">
            请立即复制并妥善保存。出于安全考虑，该令牌只会显示这一次，关闭后无法再次查看；
            如遗失，请在设置中重新申请。
          </p>

          <div className="token-field">
            <input
              ref={inputRef}
              className="token-input"
              value={token}
              readOnly
              spellCheck={false}
              onFocus={(e) => e.target.select()}
            />
            <button className={copied ? "btn small ok" : "btn primary small"} onClick={() => void copy()}>
              {copied ? "已复制" : "复制"}
            </button>
          </div>

          <div className="token-meta">
            <span>
              <Icon name="info" size={12} /> 有效期剩余 {remaining}
            </span>
            <span>在 MCP 客户端中按以下方式携带：</span>
            <code className="token-usage">Authorization: Bearer &lt;令牌&gt;</code>
          </div>
        </div>

        <footer className="dialog-footer">
          <button className="btn primary" onClick={onClose}>
            我已保存
          </button>
        </footer>
      </div>
    </div>
  );
}

function formatRemaining(until: number): string {
  const ms = until - Date.now();
  if (ms <= 0) return "已过期";
  const total = Math.floor(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  return h > 0 ? `${h} 小时 ${m} 分` : m > 0 ? `${m} 分` : `${total % 60} 秒`;
}
