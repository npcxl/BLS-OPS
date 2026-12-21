import { opsApi } from "@/api/ops-api";
import { toAppError } from "@/lib/app-error";
import type { useExtremeStore } from "@/stores/extreme-store";
import { signalOperation } from "../operation-feedback";

type Store = ReturnType<typeof useExtremeStore.getState>;
type Delivery = Pick<Store, "patchMessageIn" | "removeMessageIn"> & {
  taskId: string;
  owner: string;
  bubbleId: string;
  payload: string;
  declined: string;
  openPendingReply: (taskId: string, owner: string) => string;
  acknowledgePendingReply: (taskId: string, owner: string, replyId: string) => void;
  isCurrent?: () => boolean;
};

/** The original message owns the failure and retry controls, including after a workspace switch. */
export async function deliverSteer(input: Delivery): Promise<boolean> {
  const { taskId, owner, bubbleId } = input;
  const reply = input.openPendingReply(taskId, owner);
  let accepted = false;
  let reason = input.declined;
  try {
    accepted = await opsApi.aiAgentSteer(taskId, input.payload);
  } catch (cause) {
    reason = toAppError(cause).message || reason;
  }
  if (accepted) {
    input.acknowledgePendingReply(taskId, owner, reply);
  } else {
    input.removeMessageIn(owner, reply);
  }
  input.patchMessageIn(owner, bubbleId, { deliveryError: accepted ? null : reason });
  if (!input.isCurrent || input.isCurrent()) signalOperation(owner, accepted ? "added" : "sendFailed");
  return accepted;
}
