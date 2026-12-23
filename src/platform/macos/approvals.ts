import { emitTo } from "@tauri-apps/api/event";
import { onMac } from "./bridge";
import type { ApprovalNotice } from "@/desktop-notification/approval";

// Presentation handles only. Never manufacture a decision from a task status,
// or authorize a different call if an old Touch ID prompt completes late.
interface Entry {
  id: string;
  snapshot: string;
  token: string;
  live: () => ApprovalNotice | undefined;
}
const entries = new Map<string,Entry>();
function signature(a: ApprovalNotice) {
  return JSON.stringify([a.taskId,a.callId,a.workspaceId,a.serverId,a.server,a.operation,a.impact,a.risk,a.phase,a.deadline]);
}
export function syncMacApprovals(current: Map<string,ApprovalNotice>, valid: (notice:ApprovalNotice)=>boolean) {
  if (!onMac()) return;
  const previous = new Map(entries);
  entries.clear();
  for (const [id,notice] of current) {
    if (!valid(notice) || notice.phase !== "pending") continue;
    const old = previous.get(id);
    const snapshot = signature(notice);
    const token = old?.snapshot === snapshot ? old.token : crypto.randomUUID();
    entries.set(id,{id,snapshot,token,live:() => {
      const item = current.get(id);
      return item && valid(item) && signature(item) === snapshot ? item : undefined;
    }});
  }
}
export function approvalRows() {
  return [...entries.values()].flatMap(entry => {
    const notice = entry.live();
    return notice ? [{token:entry.token, title:[notice.server,notice.operation].filter(Boolean).join(" · "),
      detail:notice.impact,danger:notice.risk === "danger"}] : [];
  });
}
export function assistantDecision(token:string, key:string) {
  if (key !== "allow" && key !== "deny") return;
  const entry = [...entries.values()].find(row => row.token === token);
  if (!entry?.live()) return;
  entries.delete(entry.id);
  void emitTo("main","desktop-notification:decide",{id:entry.id,key});
}
