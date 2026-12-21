import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight, CircleAlert } from "lucide-react";
import { ChatStatusMark } from "./ChatStatusMark";
import { partialChild } from "../step-state";
import type { DeployStep } from "../deploy-plan";
import type { MessageStepPart } from "../message-parts";
import { durationText } from "../format-time";

// Measure only the interval observed by this mounted row. Never estimate an ETA.
export function WaitDuration({ reason }: { reason: string }) {
  const { t } = useTranslation();
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    const start = Date.now();
    const timer = window.setInterval(() => setElapsed(Date.now() - start), 1000);
    return () => window.clearInterval(timer);
  }, []);
  if (elapsed < 8000) return null;
  return (
    <span className="shrink-0 text-11 tabular-nums text-fg-subtle" aria-live="off">
      {elapsed >= 20000 && <span className="mr-1">{reason}</span>}
      {durationText(elapsed, t)}
    </span>
  );
}

export function LiveChildren({ steps, parts, onOpen }: {
  steps: DeployStep[];
  parts?: MessageStepPart[];
  onOpen: (id: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <ul className="my-1 ml-2 space-y-0.5 border-l border-line pl-2" aria-label={t("子代理进度")}>
      {steps.map((step, index) => {
        const part = parts?.[index];
        const running = step.state === "running" && !step.stale;
        const success = step.state === "success" && !step.stale;
        const failed = step.state === "failed";
        const activity = step.childRun?.activity;
        const current = activity?.find((item) => item.state === "running");
        const label = step.stale ? t("结果待核实") : running ? current?.title || current?.tool || t("执行中")
          : partialChild(step) ? t("部分结果") : failed ? t("失败") : success ? t("已完成") : step.state === "skipped" ? t("未执行")
          : step.childDependsOn?.some((id) => steps.some((s) => s.childId === id && s.state !== "success"))
            ? t("等待前置检查") : t("等待执行…");
        return (
          <li key={step.id} data-step-part={part?.id} data-task-id={part?.taskId}
            data-plan-step={part?.planStepId} data-step-index={part?.stepIndex} data-state={step.state}>
            <button type="button" onClick={() => onOpen(step.id)}
              className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-12 hover:bg-fg/5 focus-visible:outline-accent">
              {step.stale || partialChild(step) ? <CircleAlert size={14} className="shrink-0 text-warning" /> :
                <ChatStatusMark size={15} status={running ? "running" : failed ? "failed" : success ? "done" :
                  step.state === "skipped" ? "cancelled" : "pending"} />}
              <span className="min-w-0 flex-1 truncate" title={step.title}>{step.title}</span>
              {step.server && <span className="max-w-[20%] truncate text-11 text-fg-subtle">{step.server}</span>}
              <span className="max-w-[40%] truncate text-11 text-fg-muted" title={label}>{label}</span>
              <ChevronRight size={11} className="shrink-0 text-fg-subtle" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

// Time the active stage locally across command handoffs. Pause outside execution.
// Receipts supply a floor on restore, where we didn't observe the earlier work.
export function StageDuration({ elapsedMs, running }: { elapsedMs: number; running: boolean }) {
  const { t } = useTranslation();
  const [observed, setObserved] = useState(0);
  const measured = useRef(0);
  useLayoutEffect(() => {
    if (!running) return;
    const started = Date.now();
    const base = Math.max(elapsedMs, measured.current);
    const read = () => base + Math.max(0, Date.now() - started);
    setObserved(base);
    const timer = window.setInterval(() => setObserved(read()), 1000);
    return () => {
      measured.current = read();
      window.clearInterval(timer);
    };
  }, [running, elapsedMs]);
  const elapsed = Math.max(elapsedMs, observed);
  if (!elapsed) return null;
  return (
    <span className="extreme-core-step-duration extreme-core-step-group-duration" aria-live="off">
      {durationText(elapsed, t)}
    </span>
  );
}
