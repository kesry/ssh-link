import { useAnchoredPopover } from "../useAnchoredPopover";

export interface DropdownOption {
  value: string;
  label: string;
}

/**
 * Theme-aware dropdown that replaces the native <select> popup (which the
 * WebKitGTK renderer draws with an unstyled system menu). The popup reuses the
 * app's .ctx-menu styling so it follows the dark/light theme and matches the
 * context menus.
 *
 * The popup is positioned in viewport coordinates (see useAnchoredPopover), so
 * it is never clipped by a scrolling ancestor — that is what used to make the
 * dropdown in the system panel appear to "not open".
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
  const pop = useAnchoredPopover<HTMLButtonElement>({ align: "left", matchWidth: true });

  const selected = options.find((o) => o.value === value);

  return (
    <div className={`dropdown ${disabled ? "disabled" : ""}`}>
      <button
        ref={pop.anchorRef}
        type="button"
        className="dropdown-trigger"
        disabled={disabled}
        onClick={pop.toggle}
      >
        <span className={`dropdown-value ellipsis ${selected ? "" : "placeholder"}`}>
          {selected ? selected.label : placeholder}
        </span>
        <span className="dropdown-caret">▾</span>
      </button>
      {pop.open && (
        <div
          ref={pop.panelRef}
          className="ctx-menu dropdown-menu"
          style={pop.panelStyle()}
        >
          {options.map((o) => (
            <div
              key={o.value}
              className={`ctx-item ${o.value === value ? "selected" : ""}`}
              onClick={() => {
                onChange(o.value);
                pop.close();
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
