import { useEffect, useRef, useState } from "react";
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
        role="dialog"
        aria-modal="true"
        aria-label={req.title}
      >
        <header className="dialog-header">
          <h2>{req.title}</h2>
          <button className="icon-btn" onClick={() => close(req.kind === "prompt" ? null : false)}>
            ×
          </button>
        </header>

        <div className="dialog-body prompt-body">
          {req.kind !== "alert" && <p className="prompt-msg">{req.message ?? ""}</p>}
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
          {req.kind === "alert" && <p className="prompt-msg">{req.message ?? ""}</p>}
          {req.kind === "confirm" && <p className="prompt-msg">{req.message ?? ""}</p>}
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
              <button className="btn primary" onClick={submit}>
                确定
              </button>
            </>
          )}
        </footer>
      </div>
    </div>
  );
}