import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronRight, Circle, CircleAlert, Loader2 } from "lucide-react";
import { partialChild } from "../step-state";
import type { DeployStep } from "../deploy-plan";
import { useExtremeStore } from "@/stores/extreme-store";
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

export function LiveChildren({ steps, onOpen }: { steps: DeployStep[]; onOpen: (id: string) => void }) {
  const { t } = useTranslation();
  return (
    <ul className="my-1 ml-2 space-y-0.5 border-l border-line pl-2" aria-label={t("子代理进度")}>
      {steps.map((step) => {
        const running = step.state === "running";
        const success = step.state === "success" && !step.stale;
        const failed = step.state === "failed";
        const Icon = running ? Loader2 : success ? Check : failed ? CircleAlert : Circle;
        const activity = step.childRun?.activity;
        const current = activity?.find((item) => item.state === "running");
        const label = step.stale ? t("结果待核实") : running ? current?.title || current?.tool || t("执行中")
          : partialChild(step) ? t("部分结果") : failed ? t("失败") : success ? t("已完成") : step.state === "skipped" ? t("未执行")
          : step.childDependsOn?.some((id) => steps.some((s) => s.childId === id && s.state !== "success"))
            ? t("等待前置检查") : t("等待执行…");
        return (
          <li key={step.id}>
            <button type="button" onClick={() => onOpen(step.id)}
              className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-12 hover:bg-fg/5 focus-visible:outline-accent">
              <Icon size={12} className={running ? "shrink-0 text-accent motion-safe:animate-spin" : partialChild(step) ? "shrink-0 text-warning" : failed ? "shrink-0 text-danger" : success ? "shrink-0 text-success" : "shrink-0 text-fg-subtle"} />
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

/** Collapse routine work only when a final answer is present. Keep every
 * underlying step mounted so the timeline and right panel can still locate it. */
export function CompletedWork({ taskId, elapsed, count, agents, children }: {
  taskId: string;
  elapsed: number;
  count: number;
  agents: number;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const ref = useRef<HTMLDetailsElement>(null);
  const target = useExtremeStore((s) => s.stepReveal);
  useLayoutEffect(() => {
    if (target?.taskId === taskId && ref.current) ref.current.open = true;
  }, [target, taskId]);
  return (
    <details ref={ref} className="my-1 min-w-0 text-fg-muted">
      <summary className="cursor-pointer py-1 text-12 hover:text-fg">
        {elapsed > 0 && <>{t("用时 {{duration}}", { duration: durationText(elapsed, t) })} · </>}
        {t("{{n}} 项操作", { n: count })}
        {agents > 0 && <> · {t("{{n}} 个子任务", { n: agents })}</>}
      </summary>
      <div className="extreme-core-turn text-fg">{children}</div>
    </details>
  );
}
