import { createElement, useLayoutEffect, useRef, useState, type CSSProperties, type ReactElement } from "react";
import type { TerminalPane } from "@/stores/extreme-store";
import { native, nativeReady, onMac } from "./bridge";

type TerminalOptions = {
  label: string;
  labels: [string, string];
  value: TerminalPane;
  onChange: (value: TerminalPane) => void;
};

export type NativeSegmentsProps = {
  label?: string;
  labels: string[];
  selected: number;
  small?: boolean;
  fullWidth?: boolean;
  disabled?: boolean[];
  onSelect: (index: number) => void;
  slotAttr?: "data-terminal-switch-slot" | "data-mac-segment-slot";
  reserveSpace?: boolean;
  children: ReactElement;
};

type SegmentEntry = {
  sync: () => void;
  choose: (index: string) => void;
};

const registry = new Map<string, SegmentEntry>();

function frame(slot: HTMLElement) {
  if (!slot.isConnected || !nativeReady()) return;
  const { left: x, top: y, width, height } = slot.getBoundingClientRect();
  if (width < 48 || height < 18) return;
  for (const dx of [4, width / 2, width - 4]) {
    for (const dy of [4, height - 4]) {
      const hit = document.elementFromPoint(x + dx, y + dy);
      if (!hit || !slot.contains(hit)) return;
    }
  }
  return { x, y, width, height };
}

export function syncSegments() {
  for (const entry of registry.values()) entry.sync();
}

export function selectSegment(token: string, index: string) {
  const entry = registry.get(token);
  if (entry && /^\d+$/.test(index)) entry.choose(index);
}

export function NativeSegments(props: NativeSegmentsProps) {
  if (!onMac() || props.labels.length < 2 || props.labels.length > 6) return props.children;
  return createElement(MacNativeSegments, props);
}

function MacNativeSegments(props: NativeSegmentsProps) {
  const ref = useRef<HTMLDivElement>(null);
  const latest = useRef(props);
  const [installed, setInstalled] = useState(false);
  const [reserved, setReserved] = useState<CSSProperties | undefined>(undefined);
  const labelsKey = props.labels.join("\0");
  const disabledKey = (props.disabled ?? []).map(Number).join("");

  useLayoutEffect(() => {
    latest.current = props;
    syncSegments();
  }, [props.label, labelsKey, props.selected, props.small, props.fullWidth, disabledKey, props.onSelect]);

  useLayoutEffect(() => {
    const slot = ref.current;
    if (!slot) return;
    const token = crypto.randomUUID();
    let last = "", revision = 0;
    const sync = () => {
      if (!registry.has(token)) return;
      const box = frame(slot);
      const { labels, label, selected, small, fullWidth, disabled, reserveSpace } = latest.current;
      const data = box && {
        ...box,
        token,
        labels,
        label,
        selected,
        ...(small ? { small: true } : {}),
        ...(fullWidth ? { fullWidth: true } : {}),
        ...(reserveSpace && !fullWidth ? { center: true } : {}),
        ...(disabled?.some(Boolean) ? { disabled } : {}),
      };
      const key = data ? JSON.stringify(data) : "";
      if (last === key) return;
      last = key;
      const version = ++revision;
      void native("segments", data ? data : { token }).then(ok => {
        if (!registry.has(token) || version !== revision) return;
        const active = Boolean(data && ok);
        if (active && reserveSpace && box) {
          setReserved({ width: Math.ceil(box.width), height: Math.ceil(box.height) });
        } else if (!active) {
          setReserved(undefined);
        }
        setInstalled(active);
      });
    };
    registry.set(token, {
      sync,
      choose(index) {
        if (!frame(slot)) return sync();
        const next = Number(index);
        if (next >= 0 && next < latest.current.labels.length && latest.current.selected !== next) {
          latest.current.onSelect(next);
        }
      },
    });
    const resize = new ResizeObserver(sync);
    resize.observe(slot);
    const pane = slot.closest("[data-extreme-right-pane]");
    if (pane) resize.observe(pane);
    window.addEventListener("scroll", sync, true);
    window.addEventListener("resize", sync);
    sync();
    return () => {
      resize.disconnect();
      window.removeEventListener("scroll", sync, true);
      window.removeEventListener("resize", sync);
      registry.delete(token);
      if (last) void native("segments", { token });
    };
  }, []);

  const attr = props.slotAttr ?? "data-mac-segment-slot";
  const slotClass = props.fullWidth
    ? "flex w-full items-center"
    : props.reserveSpace
      ? "inline-flex shrink-0 items-center justify-center"
      : undefined;
  const slotStyle = installed && props.reserveSpace
    ? props.fullWidth
      ? { height: reserved?.height }
      : reserved
    : undefined;
  return createElement(
    "div",
    {
      ref,
      [attr]: "",
      className: slotClass,
      style: slotStyle,
    },
    installed ? null : props.children,
  );
}

export function TerminalSegments(options: TerminalOptions & { children: ReactElement }) {
  return createElement(NativeSegments, {
    label: options.label,
    labels: options.labels,
    selected: options.value === "manual" ? 1 : 0,
    onSelect: (index) => options.onChange(index === 1 ? "manual" : "output"),
    slotAttr: "data-terminal-switch-slot",
    children: options.children,
  });
}
