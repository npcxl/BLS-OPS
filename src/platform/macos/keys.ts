import type { Terminal } from "@xterm/xterm";
import type { FitAddon } from "@xterm/addon-fit";
import type { KeyboardEvent } from "react";
import { hasOpenOverlay } from "@/components/ui/overlay";
import { shortcutBindings } from "@/stores/shortcut-store";
import { nativeReady } from "./bridge";

export function terminalCommand(event: globalThis.KeyboardEvent, term: Terminal, fit: Pick<FitAddon, "fit">) {
  if (!event.metaKey || event.ctrlKey || event.altKey || event.isComposing || event.type !== "keydown" ||
      !nativeReady() || hasOpenOverlay()) return false;
  const key = event.key;
  if (!["+", "=", "-", "0"].includes(key)) return false;
  if (Object.values(shortcutBindings()).includes("ctrl+" + key)) return false;
  event.preventDefault();
  event.stopPropagation();
  const size = term.options.fontSize ?? 13;
  term.options.fontSize = key === "0" ? 13 : Math.min(32, Math.max(9, size + (key === "-" ? -1 : 1)));
  fit.fit();
  return true;
}

export function itemCommand(e: KeyboardEvent, rename: () => void, remove: () => void, file = false) {
  if (e.nativeEvent.isComposing || e.altKey || e.shiftKey || e.ctrlKey || !nativeReady() || hasOpenOverlay()) return false;
  const bindings = shortcutBindings();
  let action: (() => void) | undefined;
  if (e.key === "Enter" && !e.metaKey && (!file || (bindings.file_open === "enter" && bindings.file_rename === "f2")))
    action = rename;
  if (e.key === "Backspace" && e.metaKey && (!file || bindings.file_delete === "delete")) action = remove;
  if (!action) return false;
  e.preventDefault();
  e.stopPropagation();
  if (!e.repeat) action();
  return true;
}

export function commentLines(sql: string, start: number, end: number) {
  const from = start ? sql.lastIndexOf("\n", start - 1) + 1 : 0;
  const last = end > start && sql[end - 1] === "\n" ? end - 1 : end;
  const nl = sql.indexOf("\n", last);
  const to = nl < 0 ? sql.length : nl;
  const lines = sql.slice(from, to).split("\n");
  const remove = lines.some(s => s.trim()) && lines.every(s => !s.trim() || /^\s*--/.test(s));
  const text = lines.map(s => remove ? s.replace(/^(\s*)-- ?/, "$1") :
    (lines.length > 1 && !s.trim() ? s : s.replace(/^(\s*)/, "$1-- "))).join("\n");
  return { from, to, text };
}

export function commentKey(e: KeyboardEvent) {
  if (e.key !== "/" || !e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || e.nativeEvent.isComposing || !nativeReady()) return false;
  e.preventDefault();
  e.stopPropagation();
  return true;
}
