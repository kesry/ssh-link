import { useEffect, useRef, useState } from "react";
import { useStore } from "./store";

export interface PopoverPos {
  top: number;
  right: number;
}

/**
 * Self-contained anchored popover.
 *
 * Why not the global exclusive-menu slot: the shared closer is registered during
 * the very click that opens a popover, and React flushes passive effects inside
 * that same event dispatch — so the click could close the popover again before it
 * ever became visible ("clicking does nothing").
 *
 * Here visibility is plain component state and the outside-click listener is
 * attached on the next tick, so the opening click can never close it. Opening
 * still clears the global slot so other menus get dismissed, and any menu that
 * claims the slot closes this one.
 */
export function useAnchoredPopover<T extends HTMLElement = HTMLButtonElement>() {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<PopoverPos>({ top: 0, right: 8 });
  const anchorRef = useRef<T | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const activeMenu = useStore((s) => s.activeMenu);

  const close = () => setOpen(false);

  const toggle = () => {
    if (open) {
      setOpen(false);
      return;
    }
    const el = anchorRef.current;
    if (el) {
      const r = el.getBoundingClientRect();
      setPos({
        top: Math.round(r.bottom + 6),
        right: Math.max(8, Math.round(window.innerWidth - r.right)),
      });
    }
    // Dismiss whatever other menu is open.
    useStore.getState().setActiveMenu(null);
    setOpen(true);
  };

  // Another menu claimed the global slot → close this one.
  useEffect(() => {
    if (open && activeMenu !== null) setOpen(false);
  }, [activeMenu, open]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node | null;
      if (!t) return;
      if (panelRef.current?.contains(t) || anchorRef.current?.contains(t)) return;
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    // Attach on the next tick: the click that opened us is still dispatching.
    const id = window.setTimeout(() => {
      window.addEventListener("mousedown", onDown, true);
      window.addEventListener("keydown", onKey);
    }, 0);
    return () => {
      window.clearTimeout(id);
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return { open, toggle, close, pos, anchorRef, panelRef };
}