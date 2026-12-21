import { useLayoutEffect, useRef, useState } from "react";

/** Keep keyboard navigation and dismissal local to the currently open service menu. */
export function useServiceMenu() {
  const [openMenu, setOpenMenu] = useState<{
    id: string;
    trigger: HTMLButtonElement;
    flipUp: boolean;
    maxHeight: number;
    focus?: "first" | "last";
  } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const showMenu = (trigger: HTMLButtonElement, id: string, focus?: "first" | "last") => {
    const rect = trigger.getBoundingClientRect();
    const bounds = trigger.closest(".extreme-core-chat, [data-service-list-scroll]")?.getBoundingClientRect();
    const below = Math.min(bounds?.bottom || window.innerHeight, window.innerHeight) - rect.bottom;
    const above = rect.top - Math.max(bounds?.top ?? 0, 0);
    const flipUp = below < 180 && above > below;
    const maxHeight = Math.max(64, Math.floor((flipUp ? above : below) - 8));
    setOpenMenu({ id, trigger, focus, flipUp, maxHeight });
  };

  // A filtered-out row or a layout change must not reopen a previous menu.
  useLayoutEffect(() => {
    if (openMenu && (!menuRef.current || !openMenu.trigger.isConnected)) setOpenMenu(null);
  });
  useLayoutEffect(() => {
    const menu = menuRef.current;
    if (!openMenu || !menu) return;
    const { trigger, focus } = openMenu;
    const actions = () => Array.from(menu.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'));
    const closeOutside = (event: Event) => {
      const target = event.target as Node;
      if (!menu.contains(target) && !trigger.contains(target)) setOpenMenu(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpenMenu(null);
        trigger.focus({ preventScroll: true });
        return;
      }
      if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key) || !menu.contains(e.target as Node)) return;
      e.preventDefault();
      e.stopPropagation();
      const items = actions();
      if (!items.length) return;
      const i = items.findIndex(btn => btn === document.activeElement);
      const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1
        : (i + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
      items[next]?.focus();
    };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", closeOutside, true);
    document.addEventListener("focusin", closeOutside);
    if (focus) {
      const items = actions();
      items[focus === "first" ? 0 : items.length - 1]?.focus();
    }
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", closeOutside, true);
      document.removeEventListener("focusin", closeOutside);
    };
  }, [openMenu]);

  return { openMenu, setOpenMenu, showMenu, menuRef };
}
