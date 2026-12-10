import { useEffect, useRef, useState } from "react";

export interface DropdownOption {
  value: string;
  label: string;
}

/**
 * Theme-aware dropdown that replaces the native <select> popup (which the
 * WebKitGTK renderer draws with an unstyled system menu). The popup reuses the
 * app's .ctx-menu styling so it follows the dark/light theme and matches the
 * context menus.
 */
export function Dropdown({
  value,
  options,
  onChange,
  placeholder = "请选择…",
  disabled = false,
}: {
  value: string;
  options: DropdownOption[];
  onChange: (v: string) => void;
  placeholder?: string;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const close = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, []);

  const selected = options.find((o) => o.value === value);

  return (
    <div className={`dropdown ${disabled ? "disabled" : ""}`} ref={ref}>
      <button
        type="button"
        className="dropdown-trigger"
        disabled={disabled}
        onClick={() => setOpen((v) => !v)}
      >
        <span className={`dropdown-value ellipsis ${selected ? "" : "placeholder"}`}>
          {selected ? selected.label : placeholder}
        </span>
        <span className="dropdown-caret">▾</span>
      </button>
      {open && (
        <div className="ctx-menu dropdown-menu">
          {options.map((o) => (
            <div
              key={o.value}
              className={`ctx-item ${o.value === value ? "selected" : ""}`}
              onClick={() => {
                onChange(o.value);
                setOpen(false);
              }}
            >
              <span className="ellipsis">{o.label}</span>
              {o.value === value && <span className="ctx-check">✓</span>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
