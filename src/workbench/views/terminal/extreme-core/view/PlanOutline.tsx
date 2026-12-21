import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight, Minus } from "@/components/icons";
import type { AgentPlan, AgentPlanStep } from "@/api/types/agent";
import { cn } from "@/lib/cn";

// Parent objectives have no executable IDs or model-assigned completion.
// Only the current leaves count. Previous attempts remain addressable by ID.
export function planOutline(plan: AgentPlan) {
  const history = new Map(plan.steps.filter((s) => s.superseded).map((s) => [s.id, s]));
  const phases = new Map<string, { title: string; steps: AgentPlanStep[]; done: number }>();
  const attempts = new Map<string, AgentPlanStep[]>();
  const grouped = plan.steps.some((s) => !s.superseded && (s.phase?.trim() || s.fallbackFor));
  for (const step of plan.steps) {
    if (step.superseded) continue;
    const chain: AgentPlanStep[] = [];
    let id = step.fallbackFor;
    while (id) {
      const old = history.get(id);
      if (!old) break;
      history.delete(id);
      chain.push(old);
      id = old.fallbackFor;
    }
    if (chain.length) attempts.set(step.id, chain.reverse());
    const title = step.phase?.trim() || "";
    const key = title ? "phase:" + title : "leaf:" + step.id;
    let phase = phases.get(key);
    if (!phase) {
      phase = { title, steps: [], done: 0 };
      phases.set(key, phase);
    }
    phase.steps.push(step);
    if (step.state === "done") phase.done++;
  }
  const groups = [...phases.values()];
  return {
    grouped,
    groups,
    attempts,
    history: [...history.values()],
    done: groups.filter((g) => g.steps.length === g.done).length,
  };
}

export function PlanOutline({
  outline,
  summary,
  currentId,
  onFocus,
  children,
}: {
  outline: ReturnType<typeof planOutline>;
  summary: string;
  currentId?: string | null;
  onFocus: (id: string) => void;
  children: (step: AgentPlanStep) => ReactNode;
}) {
  const { t } = useTranslation();
  const [toggles, setToggles] = useState(new Map<string, boolean>());
  const historyRow = (step: AgentPlanStep) => (
    <li key={step.id} data-step-id={step.id}>
      <button
        type="button"
        onClick={() => onFocus(step.id)}
        title={step.evidence || step.action}
        className="flex w-full items-center gap-2 rounded-lg px-2 py-1 text-left text-12 text-fg-subtle hover:bg-fg/5"
      >
        <Minus size={12} className="shrink-0" />
        <span className="truncate">{t("历史 · {{title}}", { title: step.title || step.action || step.id })}</span>
      </button>
    </li>
  );
  return (
    <>
      {outline.grouped && summary.trim() && (
        <li className="px-2 pb-1.5 text-12 leading-5 text-fg-muted break-words">{summary}</li>
      )}
      {outline.groups.map((group) => {
        const steps = group.steps.map((step) => {
          const prior = outline.attempts.get(step.id);
          if (!prior) return children(step);
          return (
            <li key={step.id}>
              <ul>{children(step)}</ul>
              <details className="ml-8 text-11 text-fg-subtle">
                <summary className="cursor-pointer py-1 hover:text-fg">
                  {t("替代方案 · 查看之前的 {{n}} 次尝试", { n: prior.length })}
                </summary>
                <ul className="border-l border-line pl-1">{prior.map(historyRow)}</ul>
              </details>
            </li>
          );
        });
        if (!group.title) return steps;
        const active = group.steps.some((step) => step.id === currentId);
        const open = toggles.get(group.title) ?? active;
        const failed = group.steps.some((step) => step.state === "failed");
        return (
          <li key={"phase:" + group.title} data-plan-phase={group.title}>
            <button
              type="button"
              aria-expanded={open}
              onClick={() => setToggles((old) => new Map(old).set(group.title, !open))}
              className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-13 hover:bg-fg/5 focus-visible:outline-accent"
            >
              <ChevronRight size={13} className={cn("shrink-0 text-fg-muted", open && "rotate-90")} />
              <span className={cn("min-w-0 flex-1 truncate font-medium", active && "text-fg")}>{group.title}</span>
              {failed && <span className="text-11 text-danger">{t("失败")}</span>}
              <span className="shrink-0 text-11 tabular-nums text-fg-muted">
                {group.done}/{group.steps.length}
              </span>
            </button>
            {open && <ul className="ml-3.5 border-l border-line pl-1">{steps}</ul>}
          </li>
        );
      })}
      {outline.history.map(historyRow)}
    </>
  );
}
