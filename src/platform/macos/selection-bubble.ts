import { useLayoutEffect, useRef, useState } from "react";
import { hasOpenOverlay } from "@/components/ui/overlay";
import { native, nativeReady } from "./bridge";

type Placement = { x: number; top: number; bottom: number; left: number; right: number };
type Action = "copy" | "quote" | "open";
type Labels = { copy: string; quote: string; open?: string };
let current: { token: string; run: (action: Action) => void } | undefined;

// Serialize replacements so delayed IPC cannot restore a dismissed selection.
let pending = Promise.resolve();
export function selectionAction(token: string, action: string) {
  if (!current || token !== current.token || hasOpenOverlay()) return;
  if (action === "copy" || action === "quote" || action === "open") current.run(action);
}

export function useSelectionBubble(
  range: Placement | null,
  locked: boolean,
  { copy, quote, open }: Labels,
  run: (action: Action) => void,
) {
  const latest = useRef(run);
  latest.current = run;
  const [failed, setFailed] = useState<Placement | null>(null);
  const enabled = !!range && failed !== range && nativeReady();
  useLayoutEffect(() => {
    if (!enabled || !range || hasOpenOverlay()) return;
    const token = crypto.randomUUID();
    const { x, top, bottom, left, right } = range;
    current = { token, run: action => latest.current(action) };
    pending = pending.then(async () => {
      if (current?.token !== token) return;
      const ok = await native("selection", {
        token, x, top, bottom, left, right, locked, labels: { copy, quote, open },
      });
      if (!ok && current?.token === token) setFailed(range);
    });
    return () => {
      if (current?.token === token) current = undefined;
      pending = pending.then(async () => { await native("hideSelection", { token }); });
    };
  }, [enabled, range, locked, copy, quote, open]);
  return enabled;
}
