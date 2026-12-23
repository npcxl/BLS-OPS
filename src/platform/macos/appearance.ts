import { useLayoutEffect, useRef, type RefObject } from "react";
import { nativeReady } from "./bridge";

export function accentText(rgb: string) {
  const c = rgb.split(" ").map(v => Number(v) / 255).map(v =>
    v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722 > 0.179 ? "#111" : "#fff";
}

export function useSegmentMotion(ref: RefObject<HTMLElement | null>, value: unknown) {
  const previous = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (!nativeReady() || !ref.current?.matches(".mac-task-filters, .mac-segments, .extreme-core-pane-tabs [role=tablist]")) return;
    const next = ref.current.querySelector<HTMLElement>(":scope > :is([aria-selected=true], [aria-pressed=true], [aria-checked=true])");
    const old = previous.current;
    previous.current = next;
    if (!next || !old || old === next || !old.isConnected || !next.animate ||
        document.documentElement.dataset.macMotion === "0" || old.offsetTop !== next.offsetTop || !next.offsetWidth) return;
    try {
      const move = next.animate([
        { transform: `translateX(${old.offsetLeft - next.offsetLeft}px) scaleX(${old.offsetWidth / next.offsetWidth})` },
        { transform: "none" },
      ], { duration: 170, easing: "ease-out", pseudoElement: "::after" });
      // Old WebKit ignores pseudoElement and would move the text as well.
      if ((move.effect as KeyframeEffect)?.pseudoElement !== "::after") move.cancel();
      return () => move.cancel();
    } catch { /* Earlier WebKit builds use the static highlight. */ }
  }, [ref, value]);
}
