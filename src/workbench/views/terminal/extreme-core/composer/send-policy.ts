import type { ExtremeMessage } from "@/stores/extreme-store";
import type { TaskCardModel } from "../task-view";
import { pendingQuestion } from "../workspace-attention";

export function needsDecision(task: TaskCardModel | undefined, messages: ExtremeMessage[], approvals: boolean) {
  return approvals || task?.status === "confirming" || task?.status === "waiting" ||
    Boolean(task && pendingQuestion(messages, task.id));
}

// Alt/Option is an explicit request to steer. It never reverses a preference.
// Attachments and material selections cannot travel through the text-only IPC.
export function runningSendMode(
  preferred: "queue" | "steer", decision: boolean, hasMaterials: boolean, alternate = false,
): "queue" | "steer" {
  return decision || hasMaterials ? "queue" : alternate ? "steer" : preferred;
}
