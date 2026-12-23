import { invoke, isTauri } from "@tauri-apps/api/core";
import { isMacOS } from "@/lib/platform";
import type { ContextMenuItem } from "@/components/ui/context-menu";

export const onMac = () => isMacOS() && typeof isTauri === "function" && isTauri();
export const nativeReady = () => onMac() && document.documentElement.dataset.opsMac === "ready";
export async function native(kind: string, extra: Record<string, unknown> = {}) {
  if (!onMac()) return false;
  try {
    return await invoke<boolean>("mac_ui", { payload: { kind, ...extra } });
  } catch {
    return false;
  }
}

const requests = new Map<string, (reply: string) => void>();
export function deliver(message: string) {
  const colon = message.indexOf(":");
  requests.get(message.slice(0, colon))?.(message.slice(colon + 1));
}
const sheets = new Set(["creation", "alert", "messageSheet", "updateAlert", "dateInput", "nameInput"]);
let sheetQueue = Promise.resolve();

// Wait for the action listener before opening anything that needs a reply.
// Do not hold an open sheet on a timer. Dismissal belongs to the owner.
async function waitForShell() {
  if (nativeReady() || !onMac()) return nativeReady();
  return new Promise<boolean>(resolve => {
    const done = () => {
      window.removeEventListener("ops-mac-ready", done);
      window.clearTimeout(timer);
      resolve(nativeReady());
    };
    const timer = window.setTimeout(done, 5000);
    window.addEventListener("ops-mac-ready", done);
  });
}

export function request(kind: string, data = {}, signal?: AbortSignal): Promise<string> {
  if (!sheets.has(kind)) {
    if (kind === "picker" && !nativeReady()) return Promise.resolve("");
    return dispatchRequest(kind, data);
  }
  const run = async () => {
    if (signal?.aborted || !(await waitForShell()) || signal?.aborted) return "";
    return dispatchRequest(kind, data, signal);
  };
  const result = sheetQueue.then(run);
  sheetQueue = result.then(() => {}, () => {});
  return result;
}

function dispatchRequest(kind: string, data: object, signal?: AbortSignal): Promise<string> {
  const token = crypto.randomUUID();
  return new Promise((resolve) => {
    const done = (reply: string) => {
      signal?.removeEventListener("abort", cancel);
      clearTimeout(timer);
      requests.delete(token);
      resolve(reply);
    };
    const cancel = () => {
      void native("cancelSheet", { token }).then(() => done("cancel"));
    };
    const timer = sheets.has(kind) || kind === "picker" ? undefined : window.setTimeout(() => done(""), 60000);
    signal?.addEventListener("abort", cancel, { once:true });
    requests.set(token, done);
    void native(kind, { ...data, token }).then((ok) => {
      if (!ok) done("");
    });
  });
}

const menus = new Map<string, Map<string, () => void>>();
export function menuEvent(message: string) {
  const [kind, token, index] = message.split(":");
  const handlers = menus.get(token);
  if (!handlers || (kind !== "context" && kind !== "contextEnd")) return;
  menus.delete(token);
  if (kind === "context") handlers.get(index)?.();
}
export async function macMenu(
  items: (ContextMenuItem & { checked?: boolean; subtitle?: string; symbol?: string })[],
  point: { x: number; y: number },
) {
  const token = crypto.randomUUID();
  let i = 0;
  const handlers = new Map<string, () => void>();
  function rows(list: ContextMenuItem[]): Record<string, unknown>[] {
    return list.map((item) => {
      const index = String(++i);
      if (!item.disabled && item.onSelect && !item.children?.length) handlers.set(index, item.onSelect);
      return {
        id: token + ":" + index,
        title: item.label ?? "",
        checked: "checked" in item ? item.checked : item.hint === "✓",
        subtitle: "subtitle" in item ? item.subtitle : undefined,
        symbol: "symbol" in item ? item.symbol : undefined,
        danger: !!item.danger,
        separator: !!item.separator,
        disabled: !!item.disabled,
        reason: item.reason ?? (item.hint === "✓" ? undefined : item.hint),
        children: rows(item.children ?? []),
      };
    });
  }
  menus.set(token, handlers);
  const ok = await native("context", { token, ...point, rows: rows(items) });
  // Exactly one terminal event: context for a choice or contextEnd for cancellation.
  if (!ok) menus.delete(token);
  return ok;
}

export const workPages = new EventTarget();
export function goWork(page: string, id?: string) {
  workPages.dispatchEvent(new CustomEvent("navigate", { detail: { page, id } }));
}
export type WorkIndex = { jobs: { id: string; title: string; status: string }[]; incidents: number | null };
export let workIndex: WorkIndex = { jobs: [], incidents: null };
export function indexWork(value: WorkIndex) {
  workIndex = value;
}
