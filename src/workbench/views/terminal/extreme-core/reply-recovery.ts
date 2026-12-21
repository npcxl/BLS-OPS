import type { ExtremeMessage } from "@/stores/extreme-store";
import { canResumeFromCheckpoint, type TaskCardModel } from "./task-view";

// Never infer a billing problem from a generic 403, 429, or quota limit.
export function hasInsufficientBalance(reason?: string | null): boolean {
  return /余额不足|余额已用完|\binsufficient[ _-](?:balance|credits?|funds)\b|\bcredit balance is too low\b|\bnot enough credits\b/i.test(reason ?? "");
}

export function modelErrorLabel(reason: string, t: (key: string) => string): string {
  if (hasInsufficientBalance(reason)) return t("模型账户余额不足，请充值后重试。");
  if (/无法连接到模型服务|模型服务返回|模型服务限流|请求模型超时|认证失败（API Key|error (?:sending request|decoding response)|https?:\/\/|^HTTP \d{3}|fetch failed/i.test(reason)) {
    return t("回复中断");
  }
  // Keep actionable local checks (SSH, permissions, missing configuration).
  return reason;
}

export function latestCheckpoint(
  text: string,
  state: {
    messages: ExtremeMessage[];
    tasks: Record<string, TaskCardModel>;
    workspaceId: string | null;
    serverId: string | null;
  },
): TaskCardModel | undefined {
  // Only a complete request to resume unfinished work may bind to a checkpoint.
  if (!/^(?:继续(?:执行|完成|处理)?(?:我(?:的)?|上次|刚才)?(?:未完成的?任务|剩下的任务|剩余任务)|resume (?:my |the )?unfinished task)[。.!！]*$/i.test(text.trim())) return;
  for (let i = state.messages.length - 1; i >= 0; i--) {
    const message = state.messages[i];
    if (message.local) continue;
    if (message.role !== "assistant") return;
    const task = message.taskId ? state.tasks[message.taskId] : undefined;
    if (!task || task.workspaceId !== state.workspaceId ||
        (task.serverId && task.serverId !== state.serverId)) return;
    return canResumeFromCheckpoint(task) ? task : undefined;
  }
}
