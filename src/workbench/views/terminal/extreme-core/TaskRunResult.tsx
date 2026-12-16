import { RecoveryButtons } from "./view/TaskActions";
import { useTranslation } from "react-i18next";
import type { DeployStep } from "./deploy-plan";
import { deployStepOutcome, distributionLabels, outcomeStatusText, tallyOutcomes } from "./step-state";
import { useStepTitle } from "./step-title-i18n";
import { isTerminal } from "./task";
import type { TaskCardModel } from "./task-view";

/** A check on another connection must not stand in for a check on the changed host. */
function sameServer(task: TaskCardModel, operation: DeployStep, check: DeployStep): boolean {
  const operationSession = operation.sessionId || task.sessionId;
  const checkSession = check.sessionId || task.sessionId;
  const operationServer = operation.serverId || (operationSession === task.sessionId ? task.serverId : null);
  const checkServer = check.serverId || (checkSession === task.sessionId ? task.serverId : null);
  if (operationServer && checkServer) return operationServer === checkServer;
  return Boolean(operationSession && operationSession === checkSession &&
    (operation.server || task.server) === (check.server || task.server));
}

export function TaskRunResult({
  task,
  onOpenOutput,
}: {
  task: TaskCardModel;
  onOpenOutput?: (stepId: string) => void;
}) {
  const { t } = useTranslation();
  const localize = useStepTitle();
  if (!isTerminal(task.status)) return null;

  const steps = task.steps.filter((step) => step.category !== "internal");
  const operations = steps.filter((step) =>
    step.kind === "tool" ? step.risk === "write" || step.risk === "danger"
      : task.kind === "deploy" && step.kind !== "verify",
  );
  const explicitChecks = steps.filter((step) => step.kind === "verify");
  if (operations.length === 0 && explicitChecks.length === 0) return task.status === "failed" ? <RecoveryButtons task={task}/> : null;

  const execution = distributionLabels(tallyOutcomes(operations.map((step) => deployStepOutcome(step))), t);
  const references = new Set(
    (task.outcome?.evidence ?? []).map((label) => {
      const number = label.match(/^#([1-9]\d*)\s/)?.[1];
      return number ? `agent-${Number(number) - 1}` : null;
    }).filter(Boolean),
  );
  const lastWrite = [...operations].reverse().find((step) =>
    step.kind === "tool" && deployStepOutcome(step) === "success",
  );
  const recordedChecks = lastWrite && task.outcome?.level === "verified"
    ? steps.filter((step) =>
        references.has(step.id) && step.risk === "read" && deployStepOutcome(step) === "success" &&
        Number(step.id.slice("agent-".length)) > Number(lastWrite.id.slice("agent-".length)) &&
        sameServer(task, lastWrite, step),
      )
    : [];
  const checks = explicitChecks.length ? explicitChecks : recordedChecks;
  const detailSteps = [...operations, ...checks];
  const stateLabel = (step: DeployStep, check = false) => {
    const outcome = deployStepOutcome(step);
    if (check && outcome === "success") return t("通过");
    if (check && outcome === "failed") return t("未通过");
    return outcomeStatusText(outcome, {
      step, part: { kind: "step", id: step.id, taskId: task.id, stepIndex: 0 },
    }, t);
  };

  return (
    <section className="rounded-lg border border-line/60 px-3 py-2 text-11" aria-label={t("执行与验证")}>
      {execution.length > 0 && (
        <p className="break-words text-fg-muted">
          <span className="font-medium text-fg">{t("执行情况")}</span>{" · "}{execution.join(" · ")}
        </p>
      )}
      <div className="mt-0.5 break-words text-fg-muted">
        <span className="font-medium text-fg">{t("验证结果")}</span>{" · "}
        {checks.length > 0
          ? checks.map((step) => `${localize(step.title)} (${stateLabel(step, true)})`).join(" · ")
          : (task.outcome?.level !== "verified" && task.outcome?.reason) || t("缺少可确认的验证记录")}
      </div>
      <details className="mt-1 text-fg-muted">
        <summary className="cursor-pointer">{t("查看依据")}</summary>
        <ul className="mt-1 space-y-1">
          {detailSteps.map((step) => {
            const label = `${localize(step.title)} · ${stateLabel(step, checks.includes(step))}`;
            return (
              <li key={step.id} className="break-words">
                {onOpenOutput ? (
                  <button type="button" onClick={() => onOpenOutput(step.id)} className="max-w-full break-words text-left text-accent hover:underline">
                    {label}
                  </button>
                ) : label}
                {step.server && step.server !== task.server && <span>{" · "}{step.server}</span>}
              </li>
            );
          })}
        </ul>
      </details>
      <RecoveryButtons task={task}/>
    </section>
  );
}
