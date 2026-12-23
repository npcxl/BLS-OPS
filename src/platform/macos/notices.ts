import { emitTo } from "@tauri-apps/api/event";
import type { DesktopNotificationPayload } from "@/desktop-notification/bridge";
import { i18n } from "@/i18n";
import { native, nativeReady } from "./bridge";

type Delivery = { token: string; payload: DesktopNotificationPayload; fallback: () => void };
const deliveries = new Map<string, Delivery>();
export function dismissMacNotice(id?: string) {
  if (id && !deliveries.has(id)) return;
  if (!deliveries.size) return;
  if (id) deliveries.delete(id);
  else deliveries.clear();
  void native("dismissNotice", id ? { id } : {});
}
export function macNotice(payload: DesktopNotificationPayload, fallback: () => void) {
  if (!nativeReady()) return false;
  const zh = i18n.language.startsWith("zh");
  const isExtreme = payload.id.startsWith("extreme-");
  const approval = payload.id.startsWith("extreme-approval-");
  const actionable = payload.buttons?.some(b => b.key === "allow") && payload.buttons.some(b => b.key === "deny");
  dismissMacNotice(payload.id);
  // A resolved approval invalidates the previously offered actions.
  if (approval && !actionable) return true;
  const token = crypto.randomUUID();
  deliveries.set(payload.id, { token, payload, fallback });
  // Don't put command output, passwords, or entire AI responses on the lock screen.
  const status = payload.tone === "danger" ? (zh ? "任务失败" : "Task failed") : (zh ? "任务已完成" : "Task completed");
  if (!document.hasFocus() && (isExtreme || approval || payload.tone === "danger")) {
    void native("attention");
  }
  void native("notice", {
    id: payload.id, token, zh, approval,
    title: approval || !isExtreme ? payload.title : status,
    body: approval || !isExtreme ? (payload.body ?? "") : payload.title,
  }).then(ok => { if (!ok) noticeAction("fallback", token); });
  return true;
}
export function noticeAction(key: string, token: string) {
  const delivery = [...deliveries.values()].find(item => item.token === token);
  if (!delivery) return;
  const { payload, fallback } = delivery;
  const { id, action } = payload;
  deliveries.delete(id);
  if (key === "fallback") fallback();
  else if (key === "open") {
    void native("showMain").then(() => emitTo("main", "desktop-notification:activate", { id, action }));
  } else if ((key === "allow" || key === "deny") && payload.buttons?.some(b => b.key === key)) {
    void emitTo("main", "desktop-notification:decide", { id, key });
  }
}
