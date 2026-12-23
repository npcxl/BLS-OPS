import { useLayoutEffect, type RefObject } from "react";
import { onMac } from "./bridge";
import { presentationFailed } from "./presentation";

// A tracking NSMenu consumes typing. WebKit's manual popover keeps the IME
// and caret in the originating editor while suggestions change.
export function useSuggestionPopover(
  ref: RefObject<HTMLDivElement | null>, anchor: RefObject<HTMLElement | null>,
  key: string | null, dismiss: () => void,
) {
  const enabled = onMac() && !!key;
  useLayoutEffect(() => {
    const node = ref.current;
    const field = anchor.current;
    if (!node || !field || !enabled) return;
    const viewport = field.ownerDocument.defaultView ?? window;
    const place = () => {
      const box = field.getBoundingClientRect();
      const above = box.top - 8;
      const below = viewport.innerHeight - box.bottom - 8;
      const up = above > below;
      node.style.width = Math.min(Math.max(168, box.width), viewport.innerWidth - 16) + "px";
      node.style.left = Math.max(8, Math.min(box.left, viewport.innerWidth - node.offsetWidth - 8)) + "px";
      node.style.maxHeight = Math.max(0, Math.min(320, up ? above : below)) + "px";
      node.style.top = up ? "auto" : box.bottom + 4 + "px";
      node.style.bottom = up ? viewport.innerHeight - box.top + 4 + "px" : "auto";
    };
    try {
      node.showPopover();
    } catch {
      dismiss();
      presentationFailed();
      return;
    }
    place();
    const observer = new ResizeObserver(place);
    observer.observe(field);
    viewport.addEventListener("resize", place);
    viewport.addEventListener("scroll", place, true);
    return () => {
      observer.disconnect();
      viewport.removeEventListener("resize", place);
      viewport.removeEventListener("scroll", place, true);
      if (node.isConnected) node.hidePopover();
    };
  }, [ref, anchor, enabled, key]);
  return enabled ? {
    popover: "manual" as const,
    className: "fixed m-0 overflow-y-auto",
    style: { background: "revert", border: 0, color: "revert", padding: "revert" },
  } : undefined;
}
