import { useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";
import { useStore } from "../store";

/**
 * Theme-aware modal that replaces window.prompt / window.confirm / window.alert.
 * Styled with the same dialog CSS as the settings / host dialogs.
 */
export function AppModal() {
  const req = useStore((s) => s.modal);
  const answerModal = useStore((s) => s.answerModal);
  const [value, setValue] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (req?.kind === "prompt") {
      setValue(req.defaultValue ?? "");
      // Focus after paint.
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [req]);

  if (!req) return null;

  const close = (v: string | boolean | null) => {
    answerModal(v);
  };

  const submit = () => {
    if (req.kind === "prompt") close(value);
    else close(true);
  };

  if (req.kind === "busy") {
    return (
      <div className="dialog-backdrop">
        <div className="dialog prompt-dialog" role="dialog" aria-modal="true" aria-label={req.title}>
          <header className="dialog-header">
            <h2>{req.title}</h2>
          </header>
          <div className="dialog-body prompt-body busy-body">
            <div className="spinner" />
            {req.message && <p className="prompt-msg">{req.message}</p>}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div
      className="dialog-backdrop"
      onMouseDown={() => {
        // Clicking outside confirms nothing for prompt; cancels for confirm/alert.
        if (req.kind !== "alert") void close(req.kind === "prompt" ? null : false);
      }}
    >
      <div
        className="dialog prompt-dialog"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          // Keep Enter/Escape from reaching the editor behind the modal.
          e.stopPropagation();
          if (e.key === "Escape") close(req.kind === "prompt" ? null : false);
        }}
        role="dialog"
        aria-modal="true"
        aria-label={req.title}
      >
        <header className="dialog-header">
          <h2>{req.title}</h2>
          <button className="icon-btn" onClick={() => close(req.kind === "prompt" ? null : false)} title="关闭"><Icon name="close" size={12} /></button>
        </header>

        <div className="dialog-body prompt-body">
          {req.message && <p className="prompt-msg">{req.message}</p>}
          {req.kind === "prompt" && (
            <input
              ref={inputRef}
              className="prompt-input"
              value={value}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && submit()}
              placeholder={req.label ?? ""}
            />
          )}
        </div>

        <footer className="dialog-footer">
          {req.kind === "alert" ? (
            <button className="btn primary" autoFocus onClick={() => close(true)}>
              确定
            </button>
          ) : (
            <>
              <button className="btn ghost" onClick={() => close(req.kind === "prompt" ? null : false)}>
                取消
              </button>
              <button className="btn primary" autoFocus onClick={submit}>
                确定
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}