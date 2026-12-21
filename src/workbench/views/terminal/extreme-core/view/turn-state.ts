import type { ExtremeMessage } from "@/stores/extreme-store";
import { isTerminal } from "../task";
import { latestPlan } from "../message-parts";
import type { TaskCardModel } from "../task-view";
import { syncPlanWithSteps } from "./command-output-model";

export function turnInProgress(task?: TaskCardModel) {
  // A saved deployment awaiting an explicit click has no live agent to steer.
  if (task?.kind === "deploy" && !task.source && (task.status === "confirming" || task.status === "waiting")) return false;
  return Boolean(task && !isTerminal(task.status));
}

export function workspaceTask(tasks: Record<string, TaskCardModel>, owner: string | null) {
  if (!owner) return undefined;
  let latest: TaskCardModel | undefined;
  for (const task of Object.values(tasks)) {
    if (task.workspaceId !== owner || !turnInProgress(task)) continue;
    if (!latest || task.updatedAt >= latest.updatedAt) latest = task;
  }
  return latest;
}

/** Consume only the current conversation. Old plans remain available in history. */
export function turnPresentation(messages: ExtremeMessage[], tasks: Record<string, TaskCardModel>) {
  let activeTaskId: string | null = null;
  for (let i = messages.length - 1; i >= 0; i--) {
    const id = messages[i].taskId;
    if (!id) continue;
    activeTaskId ??= id;
    if (turnInProgress(tasks[id])) { activeTaskId = id; break; }
  }
  const activeTask = activeTaskId ? tasks[activeTaskId] : undefined;
  const found = latestPlan(messages);
  const noPlan = { activeTaskId, activeTask, planCard: null };
  if (!found) return noPlan;
  const owner = tasks[found.taskId];
  const ended = !turnInProgress(owner);
  if (ended) {
    for (let i = messages.length - 1; i >= 0; i--) {
      const message = messages[i];
      if (message.parts?.some(part => part.kind === "plan" && part.taskId === found.taskId)) break;
      if (message.role === "user") return noPlan;
    }
  }
  const plan = syncPlanWithSteps(found.plan, owner?.steps, ended);
  return { activeTaskId, activeTask, planCard: { taskId: found.taskId, plan } };
}
