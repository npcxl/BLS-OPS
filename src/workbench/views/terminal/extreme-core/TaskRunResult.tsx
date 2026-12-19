import { RecoveryButtons } from "./view/TaskActions";
import { useTranslation } from "react-i18next";
import type { DeployStep } from "./deploy-plan";
import { deployStepOutcome, distributionLabels, outcomeStatusText, tallyOutcomes } from "./step-state";
import { useStepTitle } from "./step-title-i18n";
import { isTerminal } from "./task";
import type { TaskCardModel } from "./task-view";

// 部署步骤继承计划的连接。子任务或异机记录不能仅凭名称借用主任务的连接。
function targetOf(task: TaskCardModel, step: DeployStep): string | undefined {
  const serverId = step.serverId?.trim();
  if (serverId) return "server:" + serverId;
  const session = step.sessionId?.trim();
  const differentHost = step.server && step.server !== task.server;
  if (differentHost || step.childId || (session && session !== task.sessionId)) {
    return session && session !== task.sessionId ? "session:" + session : undefined;
  }
  if (task.serverId?.trim()) return "server:" + task.serverId.trim();
  return task.sessionId?.trim() ? "session:" + task.sessionId.trim() : undefined;
}

function verificationGroups(
  task: TaskCardModel,
  steps: DeployStep[],
  operations: DeployStep[],
  checks: DeployStep[],
) {
  if (!operations.length) return [{ server: undefined, checks }];

  // runPlan 串行执行计划数组。Agent 事件可能乱序到达，只认原始步骤序号。
  const plan = task.source !== "agent" && steps.every((step) => step.kind !== "tool");
  const order = new Map<string, number | undefined>();
  steps.forEach((step, index) => {
    const n = plan ? index : Number(/^agent-(0|[1-9]\d*)$/.exec(step.id)?.[1]);
    const unique = typeof step.id === "string" && step.id.trim() && !order.has(step.id);
    order.set(step.id, unique && Number.isSafeInteger(n) ? n : undefined);
  });

  // 目标不明时单独保留缺口。任一次写入的顺序不明，不能凭数组末项推断最新变更。
  const targets = new Map<string | DeployStep, DeployStep[]>();
  for (const operation of operations) {
    const target = targetOf(task, operation) ?? operation;
    const writes = targets.get(target) ?? [];
    writes.push(operation);
    targets.set(target, writes);
  }
  return Array.from(targets, ([target, writes]) => {
    const server = writes.find((step) => step.server)?.server;
    let last: DeployStep | undefined;
    let latest = -1;
    for (const write of writes) {
      if (deployStepOutcome(write) === "unexecuted") continue;
      const position = order.get(write.id);
      if (position === undefined) return { server, checks: [] };
      if (position > latest) {
        last = write;
        latest = position;
      }
    }
    if (!last || deployStepOutcome(last) !== "success") return { server, checks: [] };
    return {
      server,
      checks: checks.filter((check) =>
        targetOf(task, check) === target && (order.get(check.id) ?? -1) > latest,
      ),
    };
  });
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
  // 历史任务可能按用户目标重新分类，部署计划仍保留原始步骤类型。
  const operations = steps.filter((step) =>
    step.kind === "tool" ? step.risk === "write" || step.risk === "danger"
      : step.kind === "up" || step.kind === "upload" || step.kind === "pull",
  );
  if (!operations.length && !steps.some((step) => step.kind === "verify")) {
    return task.status === "failed" ? <RecoveryButtons task={task}/> : null;
  }

  const execution = distributionLabels(tallyOutcomes(operations.map((step) => deployStepOutcome(step))), t);
  const references = new Set<string>();
  if (operations.length && task.outcome?.level === "verified" && Array.isArray(task.outcome.evidence)) {
    for (const label of task.outcome.evidence) {
      if (typeof label !== "string") continue;
      const number = Number(label.match(/^#([1-9]\d*)\s/)?.[1]);
      if (Number.isSafeInteger(number)) references.add(`agent-${number - 1}`);
    }
  }
  const checks = steps.filter((step) =>
    step.kind === "verify" ||
    (step.kind === "tool" && references.has(step.id) && step.risk === "read" &&
      deployStepOutcome(step) === "success"),
  );
  const groups = verificationGroups(task, steps, operations, checks);
  const matched = new Set(groups.flatMap((group) => group.checks));
  const checkSet = new Set(checks);
  const detailSet = new Set([...operations, ...checks]);
  const detailSteps = steps.filter((step) => detailSet.has(step));
  const stateLabel = (step: DeployStep) => {
    const outcome = deployStepOutcome(step);
    if (matched.has(step) && outcome === "success") return t("通过");
    if (checkSet.has(step) && outcome === "failed") return t("未通过");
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
        {groups.map(({ server, checks: relevant }, index) => {
          const target = groups.length > 1 ? (server || t("目标 {{n}}", { n: index + 1 })) + " · " : "";
          const result = relevant.map((step) => `${localize(step.title)} (${stateLabel(step)})`).join(" · ");
          return target + (result || t("缺少可确认的验证记录"));
        }).join(" · ")}
        {!matched.size && task.outcome?.level !== "verified" && task.outcome?.reason &&
          <span>{" · "}{task.outcome.reason}</span>}
      </div>
      <details className="mt-1 text-fg-muted">
        <summary className="cursor-pointer">{t("查看依据")}</summary>
        <ul className="mt-1 space-y-1">
          {detailSteps.map((step, index) => {
            const independent = checkSet.has(step) && !matched.has(step);
            const label = `${localize(step.title)} · ${stateLabel(step)}`;
            return (
              <li key={step.id + ":" + index} className="break-words">
                {onOpenOutput ? (
                  <button type="button" onClick={() => onOpenOutput(step.id)} className="max-w-full break-words text-left text-accent hover:underline">
                    {label}
                  </button>
                ) : label}
                {step.server && step.server !== task.server && <span>{" · "}{step.server}</span>}
                {independent && <span>{" · "}{t("独立检查，不作为本次变更依据")}</span>}
              </li>
            );
          })}
        </ul>
      </details>
      <RecoveryButtons task={task}/>
    </section>
  );
}
