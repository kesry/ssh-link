import { useEffect } from "react";
import { useStore } from "./store";

/**
 * Exclusive (singleton) menu state.
 *
 * Only one context menu / popover may be open at a time app-wide: opening a
 * menu claims the global slot, which closes every other menu automatically.
 * Also closes on any outside click or Escape.
 *
 * NOTE: closing is driven by `click` (NOT `mousedown`). A mousedown-driven
 * closer unmounts the menu before the click lands, so menu items silently stop
 * working — that bug hit every context menu in the app.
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
    const onClick = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      // Clicks on any menu element (own menu or another trigger) are handled by
      // the owning component; closing here would cancel the new selection.
      if (target?.closest("[data-menu]")) return;
      setActiveMenu(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setActiveMenu(null);
    };
    // `click` on window runs after React's own handlers (root container), so
    // item actions always get a chance to run first.
    window.addEventListener("click", onClick);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", onClick);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, id, setActiveMenu]);

  return [open, setOpen] as const;
}