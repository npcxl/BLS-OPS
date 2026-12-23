import { createElement, useLayoutEffect, useRef, type ReactElement } from "react";
import type { TerminalPane } from "@/stores/extreme-store";
import { native, nativeReady, onMac } from "./bridge";

export type NativeSegmentsProps = {
  label?: string;
  labels: string[];
  hints?: string[];
  selected: number;
  fullWidth?: boolean;
  disabled?: boolean[];
  onSelect: (index: number) => void;
  slotAttr?: "data-terminal-switch-slot" | "data-mac-segment-slot";
  children?: ReactElement;
};

type Entry = {
  sync: () => void;
  choose: (index: number) => void;
  size: (width: number, height: number) => void;
};

const registry = new Map<string, Entry>();

function frame(slot: HTMLElement) {
  if (!slot.isConnected || !nativeReady()) return;
  const { left: x, top: y, width, height } = slot.getBoundingClientRect();
  if (width < 1 || height < 1) return;
  for (const dx of [4, width / 2, width - 4]) {
    for (const dy of [4, height - 4]) {
      if (!slot.contains(document.elementFromPoint(x + dx, y + dy))) return;
    }
  }
  return { x, y, width, height };
}

export function syncSegments() {
  for (const entry of registry.values()) entry.sync();
}

export function selectSegment(token: string, index: string) {
  if (/^(0|[1-9]\d*)$/.test(index)) registry.get(token)?.choose(Number(index));
}

export function sizeSegment(token: string, width: string, height: string) {
  const w = Number(width), h = Number(height);
  if (w > 0 && h > 0 && Number.isFinite(w + h)) registry.get(token)?.size(w, h);
}

// A Mac slot never mounts web buttons. AppKit reports its own fitting size and
// scrolls horizontally if the containing column cannot accommodate that width.
export function NativeSegments(props: NativeSegmentsProps) {
  if (!onMac()) return props.children ?? null;
  return props.labels.length ? createElement(MacNativeSegments, props) : null;
}

function MacNativeSegments(props: NativeSegmentsProps) {
  const ref = useRef<HTMLDivElement>(null);
  const latest = useRef(props);
  const entry = useRef<Entry | null>(null);
  const labels = JSON.stringify(props.labels);
  const state = JSON.stringify([props.label, props.selected, props.disabled, props.hints]);
  useLayoutEffect(() => { latest.current = props; });

  useLayoutEffect(() => {
    const slot = ref.current;
    if (!slot) return;
    const token = crypto.randomUUID();
    let last = "", pending = false, dirty = false, disposed = false;
    let retry: number | undefined, raf = 0, delay = 150, measured = false;
    const schedule = () => {
      if (!raf && !disposed) raf = requestAnimationFrame(() => { raf = 0; sync(); });
    };
    const sync = () => {
      if (disposed) return;
      if (pending) { dirty = true; return; }
      const box = frame(slot);
      const { labels, label, selected, fullWidth, disabled, hints } = latest.current;
      const data = box && { ...box, token, labels, label, selected, fullWidth, disabled, hints };
      const key = data ? JSON.stringify([document.documentElement.dataset.macGlass, data]) : "";
      if (last === key) return;
      last = key;
      pending = true;
      window.clearTimeout(retry);
      void native("segments", data ? { ...data, measure: !measured } : { token }).then(ok => {
        pending = false;
        if (disposed) {
          if (data) void native("segments", { token });
          return;
        }
        if (data && !ok) {
          last = "";
          retry = window.setTimeout(sync, delay);
          delay = Math.min(3000, delay * 2);
        } else {
          delay = 150;
        }
        if (dirty) { dirty = false; schedule(); }
      });
    };
    entry.current = {
      sync,
      choose(index) {
        if (!frame(slot)) return sync();
        const model = latest.current;
        if (index >= model.labels.length || model.disabled?.[index] || model.selected === index) return;
        model.onSelect(index);
        // Reconcile controlled selection even if the business action was cancelled.
        last = "refresh";
        schedule();
      },
      size(width, height) {
        measured = true;
        if (!latest.current.fullWidth) slot.style.width = width + "px";
        slot.style.height = Math.max(34, height) + "px";
        schedule();
      },
    };
    registry.set(token, entry.current);
    const resize = new ResizeObserver(schedule);
    resize.observe(slot);
    if (slot.parentElement) resize.observe(slot.parentElement);
    const reposition = (event: Event) => {
      if (event.target instanceof Node && event.target.contains(slot)) schedule();
    };
    document.addEventListener("scroll", reposition, true);
    document.addEventListener("animationend", reposition, true);
    document.addEventListener("transitionend", reposition, true);
    window.addEventListener("resize", schedule);
    sync();
    return () => {
      disposed = true;
      entry.current = null;
      registry.delete(token);
      resize.disconnect();
      cancelAnimationFrame(raf);
      window.clearTimeout(retry);
      window.removeEventListener("resize", schedule);
      document.removeEventListener("scroll", reposition, true);
      document.removeEventListener("animationend", reposition, true);
      document.removeEventListener("transitionend", reposition, true);
      if (!pending && last) void native("segments", { token });
    };
    // Reject actions from an obsolete option list even when indices still fit.
  }, [labels, props.fullWidth]);

  useLayoutEffect(() => { entry.current?.sync(); }, [state]);
  return createElement("div", {
    ref, [props.slotAttr ?? "data-mac-segment-slot"]: "",
    style: { width: props.fullWidth ? "100%" : Math.max(90, props.labels.length * 72),
      maxWidth: "100%", minWidth: 0, height: 34, flex: "0 1 auto", alignSelf: "center" },
  });
}

export function TerminalSegments(options: {
  label: string;
  labels: [string, string];
  value: TerminalPane;
  onChange: (value: TerminalPane) => void;
  children: ReactElement;
}) {
  return createElement(NativeSegments, {
    label: options.label,
    labels: options.labels,
    selected: options.value === "manual" ? 1 : 0,
    onSelect: (index) => options.onChange(index === 1 ? "manual" : "output"),
    slotAttr: "data-terminal-switch-slot",
    children: options.children,
  });
}
