import { isWindowHidden } from "@/desktop-notification/visibility";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { playCue, type Cue } from "./operation-sound";

const cues = {
  sent: "send", queued: "queue", added: "send", accepted: "send", rejected: "queue",
  question: "attention", approval: "attention", incomplete: "attention", unverified: "attention",
  done: "success", replied: "success", failed: "failed", sendFailed: "failed", stopped: "stopped",
} as const satisfies Record<string, Cue>;
export type OperationStatus = keyof typeof cues;

type Listener = (status: OperationStatus, workspaceId: string) => void;
const listeners = new Set<Listener>();
export function listenForFeedback(listener: Listener) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

let lastPlayed = -Infinity;
let lastAlert = -Infinity;

/** Only call from live transitions. Never infer notifications from a rendered task or history. */
export function signalOperation(workspaceId: string | null | undefined, status: OperationStatus) {
  if (!workspaceId || !listeners.size || isWindowHidden()) return;
  const state = useExtremeStore.getState();
  if (!state.active || state.workspaceId !== workspaceId) return;
  for (const listener of listeners) listener(status, workspaceId);

  const { soundMode, soundVolume } = useExtremeSettingsStore.getState();
  const cue = cues[status];
  const quiet = cue === "send" || cue === "queue";
  if (soundMode === "off" || soundVolume === 0 || (quiet && soundMode !== "all")) return;
  // Keep bursts of approvals or queue submissions from stacking sounds.
  const now = performance.now();
  if (quiet ? now - lastPlayed < 500 : now - lastAlert < 300) return;
  if (playCue(cue, soundVolume)) {
    lastPlayed = now;
    if (!quiet) lastAlert = now;
  }
}
