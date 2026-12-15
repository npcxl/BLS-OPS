import { useLayoutEffect, useRef, useState, type ReactElement, type ReactNode } from "react";

export const SERVICE_PREVIEW_COUNT = 6;
const ease = "cubic-bezier(0.22, 1, 0.36, 1)";

function canAnimate(node: HTMLElement) {
  return typeof node.animate === "function" &&
    !node.closest('[data-motion="reduced"]') &&
    !window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches &&
    node.clientWidth > 0;
}

// Animate the intrinsic grid track so narrow cards, translated labels and wrapping
// summaries never need a fixed height. Clip only during motion for the row menus.
function unfold(node: HTMLElement, opening: boolean, duration: number) {
  return node.animate(
    [
      { gridTemplateRows: "0fr", overflow: "clip", opacity: 0 },
      { gridTemplateRows: "1fr", overflow: "clip", opacity: 1 },
    ],
    { duration, direction: opening ? "normal" : "reverse", fill: opening ? "none" : "forwards", easing: opening ? ease : "ease-in-out" },
  );
}

export function ServiceCardReveal({ fresh, panel, children }: {
  fresh: boolean;
  panel: boolean;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // Eligibility is captured on mount. Updating a status or filtering never replays it.
  const initial = useRef({ fresh, panel });
  useLayoutEffect(() => {
    const node = ref.current;
    const { fresh, panel } = initial.current;
    if (!node || (!fresh && !panel) || !canAnimate(node)) return;
    const animations = [panel
      ? node.animate([{ opacity: 0, transform: "translateX(5px)" }, { opacity: 1, transform: "none" }],
          { duration: 160, easing: ease })
      : unfold(node, true, 260)];
    // Only animate the leading rows. A panel with hundreds of services costs
    // the same number of animations as a short preview.
    const rows = node.querySelector('[role="list"]')?.children;
    for (let i = 0; rows && i < Math.min(rows.length, SERVICE_PREVIEW_COUNT); i++) {
      const row = rows[i];
      if (row.getAttribute("role") !== "listitem") continue;
      animations.push(row.animate(
        [{ opacity: 0, transform: "translateY(5px)" }, { opacity: 1, transform: "none" }],
        { duration: 170, delay: (panel ? 12 : 40) + i * 22, easing: ease, fill: "backwards" },
      ));
    }
    const detach = () => {
      node.removeEventListener("pointerdown", finish);
      node.removeEventListener("focusin", finish);
    };
    const finish = () => {
      detach();
      for (const animation of animations) animation.cancel();
      animations.length = 0;
    };
    node.addEventListener("pointerdown", finish, { once: true });
    node.addEventListener("focusin", finish, { once: true });
    void Promise.allSettled(animations.map((a) => a.finished)).then(() => {
      detach();
      animations.length = 0;
    });
    return finish;
  }, []);
  return <div ref={ref} className="grid min-w-0 grid-cols-[minmax(0,1fr)]">{children}</div>;
}

/** Keep the extra rows mounted only while open or during their short exit. */
export function useServiceExpansion() {
  const [expanded, setExpanded] = useState(false);
  const [transition, setTransition] = useState<"opening" | "closing" | null>(null);
  const toggle = () => {
    setTransition(expanded ? "closing" : "opening");
    setExpanded(!expanded);
  };
  return { expanded, transition, toggle, settle: setTransition };
}

export function ServiceRows({ transition, settle, panel, children }: {
  panel: boolean;
  transition: "opening" | "closing" | null;
  settle: (value: null) => void;
  children: ReactElement[];
}) {
  const ref = useRef<HTMLDivElement>(null);
  const pending = useRef<Animation | null>(null);
  const hasExtra = !panel && children.length > SERVICE_PREVIEW_COUNT;
  useLayoutEffect(() => {
    if (!transition) return;
    const node = ref.current;
    if (!node || !canAnimate(node)) {
      settle(null);
      return;
    }
    // Reverse in place when the user clicks again before the transition ends.
    const active = pending.current;
    if (active && active.playState === "running") {
      active.reverse();
      return;
    }
    const opening = transition === "opening";
    const animation = unfold(node, opening, opening ? 220 : 150);
    pending.current = animation;
    const complete = () => {
      if (pending.current === animation) settle(null);
    };
    void animation.finished.then(complete, complete);
  }, [transition, settle, hasExtra]);
  useLayoutEffect(() => () => {
    const animation = pending.current;
    pending.current = null;
    animation?.cancel();
  }, [hasExtra, transition === null]);
  if (panel) return <>{children}</>;
  return (
    <>
      {children.slice(0, SERVICE_PREVIEW_COUNT)}
      {hasExtra && <div ref={ref} role="presentation" inert={transition === "closing"} className="grid min-w-0 grid-cols-[minmax(0,1fr)]">
        <div role="presentation" className="flex min-h-0 flex-col gap-0.5">
          {children.slice(SERVICE_PREVIEW_COUNT)}
        </div>
      </div>}
    </>
  );
}
