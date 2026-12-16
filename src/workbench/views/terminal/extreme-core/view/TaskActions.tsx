import { createContext, useContext } from "react";
import type { TaskCardModel } from "../task-view";
import { canResumeFromCheckpoint } from "../task-view";
import { deployStepOutcome } from "../step-state";
import { isTerminal } from "../task";
import { useOpsLanguage } from "./ops-language";

export interface TaskActions {
  verify: (task: TaskCardModel) => void;
  resume: (task: TaskCardModel) => void;
  blocked: boolean;
}
export const ChatActions = createContext<TaskActions | null>(null);
export function RecoveryButtons({ task }: { task: TaskCardModel }) {
  const actions = useContext(ChatActions);
  const l = useOpsLanguage();
  if (!actions || !isTerminal(task.status)) return null;
  const canResume = task.status === "failed" && canResumeFromCheckpoint(task);
  const verify =
    task.outcome?.level !== "verified" &&
    task.steps.some(
      (s) =>
        !s.stale &&
        s.category !== "internal" &&
        (s.risk === "write" || s.risk === "danger" || (task.kind === "deploy" && s.kind !== "verify")) &&
        deployStepOutcome(s) === "success",
    );
  if (!verify && !canResume) return null;
  return (
    <div className="mt-1 flex flex-wrap gap-3 text-11 text-accent">
      {verify && (
        <button
          type="button"
          className="disabled:opacity-50"
          disabled={actions.blocked}
          onClick={() => actions.verify(task)}
        >
          {l("只读补充验证", "Verify read-only")}
        </button>
      )}
      {canResume && (
        <button
          type="button"
          className="disabled:opacity-50"
          disabled={actions.blocked}
          onClick={() => actions.resume(task)}
        >
          {l("从失败处继续", "Continue from failure")}
        </button>
      )}
    </div>
  );
}
