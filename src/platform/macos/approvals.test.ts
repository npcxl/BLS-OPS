import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { emitTo } from "@tauri-apps/api/event";
import type { ApprovalNotice } from "@/desktop-notification/approval";
import { approvalRows, assistantDecision, syncMacApprovals } from "./approvals";

vi.mock("@tauri-apps/api/event", () => ({emitTo:vi.fn()}));
vi.mock("./bridge", () => ({onMac:() => true}));

const notice: ApprovalNotice = {
  taskId:"task", callId:"call", risk:"danger", operation:"Operation", impact:"Impact", phase:"pending",
};
const sync = (item: ApprovalNotice, valid = () => true) => syncMacApprovals(new Map([["id",item]]), valid);
beforeEach(() => { sync(notice); });
afterEach(() => { syncMacApprovals(new Map(),() => false); vi.clearAllMocks(); });

it("never accepts a stale, altered or expired approval after identity verification", () => {
  const token = approvalRows()[0].token;
  sync({...notice,impact:"Changed"});
  assistantDecision(token,"allow");
  let active = true;
  sync(notice, () => active);
  const current = approvalRows()[0].token;
  active = false;
  assistantDecision(current,"allow");
  expect(emitTo).not.toHaveBeenCalled();
  expect(approvalRows()).toEqual([]);
});

it("routes one explicit choice to the existing decision listener", () => {
  const token = approvalRows()[0].token;
  sync({...notice});
  assistantDecision(token,"unknown");
  assistantDecision(token,"deny");
  assistantDecision(token,"allow");
  expect(emitTo).toHaveBeenCalledTimes(1);
  expect(emitTo).toHaveBeenCalledWith("main","desktop-notification:decide",{id:"id", key:"deny"});
  sync({...notice,phase:"sending"});
  expect(approvalRows()).toEqual([]);
});
