import { createElement, useLayoutEffect, useRef, useState, type ReactElement } from "react";
import type { TerminalPane } from "@/stores/extreme-store";
import { native, nativeReady, onMac } from "./bridge";

type Options = {
  label: string;
  labels: [string, string];
  value: TerminalPane;
  onChange: (value: TerminalPane) => void;
};

let current: { token: string; sync: () => void; choose: (index: string) => void } | undefined;

function frame(slot: HTMLElement) {
  if (!slot.isConnected || !nativeReady()) return;
  const { left: x, top: y, width, height } = slot.getBoundingClientRect();
  if (width < 90 || height < 20) return;
  for (const dx of [4, width / 2, width - 4]) {
    for (const dy of [4, height - 4]) {
      if (!slot.contains(document.elementFromPoint(x + dx, y + dy))) return;
    }
  }
  return { x, y, width, height };
}

export function syncSegments() {
  current?.sync();
}

export function selectSegment(token: string, index: string) {
  if (current?.token === token && /^[01]$/.test(index)) current.choose(index);
}

export function TerminalSegments(options: Options & { children: ReactElement }) {
  if (!onMac()) return options.children;
  return createElement(MacTerminalSegments, options);
}

function MacTerminalSegments(options: Options & { children: ReactElement }) {
  const ref = useRef<HTMLDivElement>(null);
  const latest = useRef(options);
  const [installed, setInstalled] = useState(false);
  useLayoutEffect(() => {
    latest.current = options;
    syncSegments();
  }, [options.label, options.labels[0], options.labels[1], options.value, options.onChange]);

  useLayoutEffect(() => {
    const slot = ref.current;
    if (!slot) return;
    const token = crypto.randomUUID();
    let last = "", revision = 0;
    const sync = () => {
      if (current?.token !== token) return;
      const box = frame(slot);
      const { labels, label, value } = latest.current;
      const data = box && { ...box, token, labels, label, selected: value === "manual" ? 1 : 0 };
      const key = data ? JSON.stringify(data) : "";
      if (last === key) return;
      last = key;
      const version = ++revision;
      void native("segments", data).then(ok => {
        if (current?.token === token && version === revision) setInstalled(Boolean(data && ok));
      });
    };
    current = { token, sync, choose(index) {
      if (!frame(slot)) return sync();
      const next = index === "1" ? "manual" : "output";
      if (latest.current.value !== next) latest.current.onChange(next);
    } };
    const resize = new ResizeObserver(sync);
    resize.observe(slot);
    const pane = slot.closest("[data-extreme-right-pane]");
    if (pane) resize.observe(pane);
    sync();
    return () => {
      resize.disconnect();
      if (current?.token === token) {
        current = undefined;
        if (last) void native("segments");
      }
    };
  }, []);
  return createElement("div", { ref, "data-terminal-switch-slot": "" }, installed ? null : options.children);
}
