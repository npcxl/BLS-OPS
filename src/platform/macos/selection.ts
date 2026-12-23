import { useCallback, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { RemoteFileEntry } from "@/api/ops-api";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { nativeReady } from "./bridge";

export function rangePaths(entries: readonly RemoteFileEntry[], anchor: string | null, end: string) {
  const a = entries.findIndex(entry => entry.path === anchor);
  const b = entries.findIndex(entry => entry.path === end);
  if (a < 0 || b < 0) return new Set([end]);
  return new Set(entries.slice(Math.min(a, b), Math.max(a, b) + 1).map(entry => entry.path));
}

export function useFileSelection(entries: readonly RemoteFileEntry[], selected: string | null,
  choose: (entry: RemoteFileEntry) => void, clear: () => void) {
  const anchor = useRef<string | null>(null);
  const [batch, setBatch] = useState<{ entries: typeof entries; lead: string; paths: Set<string> }>();
  const paths = batch && batch.entries === entries && batch.lead === selected ? batch.paths : undefined;
  const latest = useRef({ entries, selected, choose, clear, paths });
  latest.current = { entries, selected, choose, clear, paths };
  const click = useCallback((entry: RemoteFileEntry, event?: MouseEvent) => {
    const { entries, selected, choose, clear, paths } = latest.current;
    if (!nativeReady()) return choose(entry);
    const path = entry.path;
    if (event?.shiftKey || event?.metaKey) {
      const next = event.shiftKey ? rangePaths(entries, anchor.current ?? selected, path) :
        new Set(paths ?? (selected ? [selected] : []));
      if (!event.shiftKey) {
        if (next.has(path)) next.delete(path);
        else next.add(path);
        anchor.current = path;
      }
      const lead = next.has(path) ? entry : entries.find(item => next.has(item.path));
      if (!lead) { anchor.current = null; setBatch(undefined); clear(); return; }
      setBatch({ entries, lead: lead.path, paths: next });
      choose(lead);
    } else {
      anchor.current = path;
      setBatch(undefined);
      choose(entry);
    }
  }, []);
  const reset = useCallback(() => {
    anchor.current = null;
    setBatch(undefined);
  }, []);
  function key(event: KeyboardEvent) {
    if (!nativeReady() || event.nativeEvent.isComposing || event.ctrlKey || event.altKey) return false;
    if (event.metaKey && event.key.toLowerCase() === "a" && entries.length) {
      event.preventDefault();
      const first = entries[0];
      anchor.current = first.path;
      setBatch({ entries, lead: first.path, paths: new Set(entries.map(e => e.path)) });
      choose(first);
      return true;
    }
    if (!paths || paths.size < 2) return false;
    if (event.metaKey && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void copyTextWithFeedback(entries.filter(e => paths.has(e.path)).map(e => e.path).join("\n"));
      return true;
    }
    // Do not dispatch a single-item operation on an ambiguous multi-selection.
    if (["Enter", "Backspace", "Delete", "F2", " "].includes(event.key)) {
      event.preventDefault();
      return true;
    }
    return false;
  }
  return { click, reset, key, paths };
}
