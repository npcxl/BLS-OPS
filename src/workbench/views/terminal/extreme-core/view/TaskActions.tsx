import { createContext, useContext, useEffect, useState } from "react";
import type { AgentPlan } from "@/api/types/agent";
import type { TaskCardModel } from "../task-view";
import { canResumeFromCheckpoint, stepProgress } from "../task-view";
import { deployStepOutcome } from "../step-state";
import { isTerminal } from "../task";
import { useOpsLanguage } from "./ops-language";

export interface TaskActions {
  verify: (task: TaskCardModel) => void;
  resume: (task: TaskCardModel) => void;
  details: (task: TaskCardModel) => void;
  insidePanel?: boolean;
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
      {!actions.insidePanel && (
        <button type="button" onClick={() => actions.details(task)}>
          {l("操作记录与报告", "Activity and report")}
        </button>
      )}
    </div>
  );
}

export function LiveProgress({
  task,
  plan,
  open,
}: {
  task: TaskCardModel;
  plan?: AgentPlan;
  open: () => void;
}) {
  const l = useOpsLanguage();
  const [now, tick] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => tick(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, []);
  if (isTerminal(task.status) || task.status === "waiting" || task.status === "confirming") return null;
  const progress = stepProgress(task.steps);
  const steps = plan?.steps.filter((s) => !s.superseded) ?? [];
  const current = steps.find((s) => ["running", "verifying", "waiting"].includes(s.state));
  const next = steps.find((s, i) => s.state === "pending" && (!current || i > steps.indexOf(current)));
  const completed = steps.filter((s) => s.state === "done").length;
  const seconds = Math.floor((now - task.updatedAt) / 1000);
  const phase =
    task.runtimePhase === "model_requesting"
      ? l("等待模型响应", "Waiting for model")
      : task.runtimePhase === "queued"
        ? l("排队中", "Queued")
        : task.runtimePhase === "executing"
          ? l("等待工具返回", "Waiting for tool")
          : task.runtimePhase === "waiting"
            ? l("等待输入", "Waiting for input")
            : l("等待新事件", "Waiting for updates");
  const label = progress.current?.title || current?.title || phase;
  const goal = task.goal || task.title;
  return (
    <div className="extreme-core-approval-navigation shrink-0">
      <button
        type="button"
        className="extreme-core-column mx-auto flex w-full min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 rounded-lg bg-accent/[0.05] px-3 py-1 text-left text-11 hover:bg-accent/10"
        onClick={open}
        title={[goal, label, next?.title].filter(Boolean).join("\n")}
      >
        <span className="max-w-[32%] truncate font-medium text-fg">{goal}</span>
        <span className="shrink-0 tabular-nums text-accent">
          {steps.length ? completed + "/" + steps.length : l("已完成 ", "Completed ") + progress.done}
        </span>
        <span className="min-w-0 flex-1 truncate text-fg-muted">{label}</span>
        {next && (
          <span className="max-w-[36%] truncate text-fg-muted">
            {l("下一步 · ", "Next · ")}
            {next.title}
          </span>
        )}
        {seconds >= 30 && (
          <span className="text-warning">
            {phase} · {seconds}s {l("无更新", "without updates")}
          </span>
        )}
      </button>
    </div>
  );
}
