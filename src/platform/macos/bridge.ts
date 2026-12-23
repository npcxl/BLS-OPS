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
export function request(kind: string, data = {}): Promise<string> {
  const token = crypto.randomUUID();
  return new Promise((resolve) => {
    const done = (reply: string) => {
      clearTimeout(timer);
      requests.delete(token);
      resolve(reply);
    };
    const timer = window.setTimeout(() => done(""), 60000);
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
  if (!handlers) return;
  menus.delete(token);
  if (kind === "context") handlers.get(index)?.();
}
export async function macMenu(
  items: (ContextMenuItem & { checked?: boolean })[],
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
        checked: "checked" in item && item.checked,
        danger: !!item.danger,
        separator: !!item.separator,
        disabled: !!item.disabled,
        reason: item.reason ?? item.hint,
        children: rows(item.children ?? []),
      };
    });
  }
  menus.set(token, handlers);
  const ok = await native("context", { token, ...point, rows: rows(items) });
  if (!ok) menus.delete(token);
  else window.setTimeout(() => menus.delete(token), 120000);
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

export const preferences = { notify: false };
