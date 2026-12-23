import { useEffect, useRef, type RefObject, type PointerEvent as ReactPointerEvent } from "react";
import { opsApi, type RemoteFileEntry } from "@/api/ops-api";
import { ensureTransferListening, useTransferStore } from "@/stores/transfer-store";
import { pushErrorToast } from "@/components/ui/toast";
import { native, nativeReady, onMac } from "./bridge";

export function useFileHistory(ref: RefObject<HTMLElement | null>, session: string, cwd: string | null | undefined,
  navigate: (path: string) => void, up: () => void, connected: boolean) {
  const forward = useRef<string[]>([]);
  useEffect(() => { forward.current = []; }, [session]);
  useEffect(() => {
    const panel = ref.current;
    if (!onMac() || !panel || !connected || !cwd) return;
    const history = (e: Event) => {
      if ((e as CustomEvent).detail < 0) {
        if (cwd !== "/") { forward.current.push(cwd); up(); }
      } else {
        const next = forward.current.pop();
        if (next && next.slice(0, next.lastIndexOf("/")) === (cwd === "/" ? "" : cwd)) navigate(next);
        else forward.current = [];
      }
    };
    panel.dataset.macFiles = "";
    panel.addEventListener("ops-file-history", history);
    return () => {
      delete panel.dataset.macFiles;
      panel.removeEventListener("ops-file-history", history);
    };
  }, [ref, connected, cwd, navigate, up]);
}

const pending = new Map<string, { session: string; path: string }>();
export function startFileDrag(event: ReactPointerEvent, session: string, entry: RemoteFileEntry) {
  if (!nativeReady() || event.button !== 0 || entry.kind !== "file" || !session ||
      !entry.name || /[/:\0]/.test(entry.name) || entry.name.startsWith(".")) return;
  const { clientX, clientY } = event;
  const row = event.currentTarget;
  const stop = () => {
    window.removeEventListener("pointermove", move, true);
    window.removeEventListener("pointerup", stop, true);
    window.removeEventListener("pointercancel", stop, true);
    window.removeEventListener("blur", stop);
  };
  const move = (e: PointerEvent) => {
    if (!row.isConnected || !(e.buttons & 1)) { stop(); return; }
    if (Math.hypot(e.clientX - clientX, e.clientY - clientY) < 6) return;
    stop();
    const token = crypto.randomUUID();
    pending.set(token, { session, path: entry.path });
    void native("drag", { name: entry.name, token }).then(ok => { if (!ok) pending.delete(token); });
  };
  window.addEventListener("pointermove", move, true);
  window.addEventListener("pointerup", stop, true);
  window.addEventListener("pointercancel", stop, true);
  window.addEventListener("blur", stop);
}

export async function receiveDrop(token: string, destination?: string) {
  const source = pending.get(token);
  pending.delete(token);
  if (!source || !destination) return;
  let ok = false;
  try {
    await ensureTransferListening();
    const task = await opsApi.transferDownload(source.session, source.path, destination, "skip");
    useTransferStore.getState().applyRemote(task);
    ok = await new Promise<boolean>(resolve => {
      const check = () => {
        const t = useTransferStore.getState().tasks[task.id];
        if (t && !["completed", "cancelled", "failed", "skipped"].includes(t.state)) return;
        unsubscribe();
        resolve(t?.state === "completed" && t.target === destination);
      };
      const unsubscribe = useTransferStore.subscribe(check);
      check();
    });
  } catch (error) {
    pushErrorToast(error);
  } finally {
    void native("dropResult", { token, ok });
  }
}
