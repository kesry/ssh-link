import { useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "./Icon";

export interface PastePayload {
  text: string;
  /** Send the whole block at once (bracketed-paste aware). */
  onPaste: (text: string) => void;
  /** Send the text line by line, each followed by Enter. */
  onSendLines: (lines: string[]) => void;
  onClose: () => void;
}

/** Count logical lines, ignoring a single trailing newline. */
export function countLines(text: string): number {
  const normalized = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const trimmed = normalized.endsWith("\n") ? normalized.slice(0, -1) : normalized;
  if (trimmed === "") return 1;
  return trimmed.split("\n").length;
}

/**
 * Confirmation dialog shown before pasting multi-line text into a session,
 * mirroring the behaviour of mature terminal clients.
 */
export function PasteDialog({ text, onPaste, onSendLines, onClose }: PastePayload) {
  const [value, setValue] = useState(text);
  const [tabsToSpaces, setTabsToSpaces] = useState(false);
  const [tabWidth, setTabWidth] = useState(4);
  const [crlfToCr, setCrlfToCr] = useState(false);
  const areaRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    requestAnimationFrame(() => areaRef.current?.focus());
  }, []);

  const lines = useMemo(() => countLines(value), [value]);
  const chars = value.length;

  const processed = () => {
    let out = value;
    if (tabsToSpaces) {
      const pad = " ".repeat(Math.max(1, Math.min(16, tabWidth)));
      out = out.replace(/\t/g, pad);
    }
    if (crlfToCr) out = out.replace(/\r\n/g, "\r").replace(/\n/g, "\r");
    return out;
  };

  const doPaste = () => {
    onPaste(processed());
    onClose();
  };

  const doSendLines = () => {
    const raw = processed();
    const list = raw
      .replace(/\r\n/g, "\n")
      .replace(/\r/g, "\n")
      .split("\n")
      .filter((l) => l.trim() !== "");
    onSendLines(list);
    onClose();
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div
        className="dialog paste-dialog"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="粘贴"
      >
        <header className="dialog-header">
          <h2>粘贴</h2>
          <button className="icon-btn" onClick={onClose} title="关闭">
            <Icon name="close" size={12} />
          </button>
        </header>

        <div className="dialog-body paste-body">
          <div className="paste-meta">
            {chars === 0
              ? "无法读取系统剪贴板，请在下方输入框中直接粘贴（Ctrl+V）后再发送。"
              : `文本: ${lines} 行, ${chars} 个字符`}
          </div>
          <textarea
            ref={areaRef}
            className="paste-area"
            value={value}
            onChange={(e) => setValue(e.target.value)}
            spellCheck={false}
            wrap="off"
            onKeyDown={(e) => {
              if (e.key === "Escape") onClose();
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) doPaste();
            }}
          />

          <label className="paste-check">
            <input
              type="checkbox"
              checked={tabsToSpaces}
              onChange={(e) => setTabsToSpaces(e.target.checked)}
            />
            <span>将制表符转换为空格:</span>
            <input
              className="paste-num"
              type="number"
              min={1}
              max={16}
              value={tabWidth}
              onChange={(e) => setTabWidth(Number(e.target.value) || 4)}
            />
          </label>

          <label className="paste-check">
            <input
              type="checkbox"
              checked={crlfToCr}
              onChange={(e) => setCrlfToCr(e.target.checked)}
            />
            <span>将 CRLF 和 LF 转换为 CR</span>
          </label>
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            取消
          </button>
          <button className="btn" onClick={doSendLines}>
            逐行发送
          </button>
          <button className="btn primary" onClick={doPaste}>
            粘贴
          </button>
        </footer>
      </div>
    </div>
  );
}