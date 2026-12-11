import { useEffect } from "react";
import { useStore } from "./store";

/**
 * Exclusive (singleton) menu state.
 *
 * Only one context menu / popover may be open at a time app-wide: opening a
 * menu claims the global slot, which closes every other menu automatically.
 * Also closes on any outside click or Escape.
 */
export function useExclusiveMenu(id: string) {
  const activeMenu = useStore((s) => s.activeMenu);
  const setActiveMenu = useStore((s) => s.setActiveMenu);
  const open = activeMenu === id;

  const setOpen = (next: boolean) => {
    setActiveMenu(next ? id : null);
  };

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      // Clicks inside the owning menu are handled by the component itself.
      if (target?.closest(`[data-menu="${id}"]`)) return;
      setActiveMenu(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setActiveMenu(null);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, id, setActiveMenu]);

  return [open, setOpen] as const;
}