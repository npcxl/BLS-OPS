import { memo, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";

type BodyProps = { open: boolean; children: ReactNode | (() => ReactNode) };

// Reuse the last committed body on exit. Late receipts must not rebuild a long
// list or remove its footer while the browser is measuring the closing height.
const DisclosureBody = memo(function DisclosureBody({ children }: BodyProps) {
  return typeof children === "function" ? children() : children;
}, (prev, next) => !next.open || (prev.open && prev.children === next.children));

// Keep the contents only while closing. An arriving receipt or another step
// must never restart the animation or impose a fixed height on live output.
export function StageDisclosure({ open, immediate, children }: BodyProps & { immediate?: boolean }) {
  const reduced = useExtremeSettingsStore((state) => state.motion === "reduced");
  const ref = useRef<HTMLDivElement>(null);
  const [retained, setRetained] = useState(open);
  const previous = useRef(open);
  const mounted = open || (retained && !immediate);
  const interrupted = useRef<Keyframe | undefined>(undefined);

  useLayoutEffect(() => {
    const node = ref.current;
    const changed = previous.current !== open;
    previous.current = open;
    const from = interrupted.current;
    interrupted.current = undefined;
    if (!changed || !node || immediate || reduced || !node.animate ||
        window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      setRetained(open);
      return;
    }
    const height = node.offsetHeight;
    if (!height) {
      setRetained(open);
      return;
    }
    if (open) setRetained(true);
    const full = { height: height + "px", opacity: 1 };
    const collapsed = { height: "0px", opacity: 0 };
    const animation = node.animate([
      from ?? (open ? collapsed : full),
      open ? full : collapsed,
    ], {
      duration: open ? 190 : height > 480 ? 215 : 165,
      easing: open ? "cubic-bezier(.22,1,.36,1)" : "cubic-bezier(.32,0,.3,1)",
      // onfinish schedules a React update. Keep zero height through the paint
      // before that commit, then release the animation when the node detaches.
      fill: open ? "none" : "forwards",
    });
    animation.onfinish = () => { if (!open) setRetained(false); };
    return () => {
      if (animation.playState === "running" || (!open && animation.playState === "finished")) {
        const style = getComputedStyle(node);
        interrupted.current = { height: style.height, opacity: style.opacity };
      }
      animation.onfinish = null;
      animation.cancel();
    };
  }, [open, immediate, reduced, mounted]);

  if (!mounted) return null;
  return (
    <div ref={ref} className="extreme-stage-disclosure" inert={!open}>
      <DisclosureBody open={open}>{children}</DisclosureBody>
    </div>
  );
}
