import type { ExtremeMessage } from "@/stores/extreme-store";
import type { ApprovalEntry } from "./view/types";

export type WorkspaceAttention = "waiting" | "question" | "upload_failed" | "send_failed" | "disconnected" | "failed";

export function approvalMessage(messages: ExtremeMessage[], entry: ApprovalEntry): ExtremeMessage | undefined {
  const { taskId, stepIndex } = entry.approval;
  return messages.find((message) => message.role === "assistant" && message.parts?.some((part) =>
    part.kind === "step" && part.taskId === taskId && part.stepIndex === stepIndex && !part.internal && !part.denied,
  ));
}

export function pendingQuestion(messages: ExtremeMessage[], taskId?: string) {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    for (const part of message.parts ?? []) {
      if (part.kind === "question" && (!taskId || part.taskId === taskId) &&
        part.status !== "answered" && part.status !== "expired") {
        return { messageId: message.id, questionId: part.question.questionId };
      }
    }
  }
  return null;
}
