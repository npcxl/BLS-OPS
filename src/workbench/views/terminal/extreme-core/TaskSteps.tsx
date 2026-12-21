import { UsageSource } from "./view/UsageSource";
import { ThoughtChain, type ThoughtChainItemType } from "@ant-design/x";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { i18n } from "@/i18n";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import type { DeployStep } from "./deploy-plan";
import { deployStepOutcome, type StepOutcome } from "./step-state";
import { useStepTitle } from "./step-title-i18n";

const OUTCOME_LABEL = {
  pending: "待执行",
  waiting: "等待你的确认",
  approved: "已批准，等待执行",
  running: "执行中",
  success: "已完成",
  failed: "执行失败",
  unexecuted: "未执行",
  unverified: "结果待核实",
} as const;

const RISK_LABEL = {
  read: "只读",
  write: "写入",
  danger: "危险",
} as const;

interface Attempt {
  id: string;
  outcome: StepOutcome;
  exitCode?: number | null;
}

export interface StepGroup {
  step: DeployStep;
  repeat: number;
  attempts: Attempt[];
}

// id 标识某一次尝试。比较动作本身时仍须区分任务、目标与执行上下文。
const ACTION_FIELDS = [
  "kind", "title", "command", "script", "risk", "category", "blocked", "stale",
  "groupId", "planStepId", "sourceTool", "skillId", "childId", "childGoal",
  "server", "serverId", "sessionId", "cwd", "remotePath", "sourcePath",
  "attachmentId", "text", "data",
] as const;

function sameDetail(a: DeployStep, b: DeployStep) {
  if (a.detail === b.detail) return true;
  // toDeploySteps 在命令说明前拼接「风险 · 状态」。历史可能来自另一种语言。
  // 仅忽略与实际状态吻合的前缀，路径、影响说明等差异仍应分行。
  if (a.kind !== "tool" || !a.sourceTool || !a.command || a.blocked || a.stale) return false;
  const activeNote = (state: DeployStep["state"]) =>
    state === "success" || state === "failed" || state === "running" ? OUTCOME_LABEL[state] : null;
  const first = activeNote(a.state);
  const next = activeNote(b.state);
  if (!first || !next || first === next) return false;
  return ["zh-CN", "en"].some((lang) => {
    const tr = i18n.getFixedT(lang);
    const risk = tr(RISK_LABEL[a.risk ?? "read"]);
    const prefix = risk + " · " + tr(first);
    return (a.detail === prefix || a.detail?.startsWith(prefix + " · ")) &&
      b.detail === risk + " · " + tr(next) + a.detail.slice(prefix.length);
  });
}

export function groupSteps(steps: DeployStep[]): StepGroup[] {
  const groups: StepGroup[] = [];
  for (const step of steps) {
    const previous = groups[groups.length - 1];
    const last = previous?.step;
    const outcome = deployStepOutcome(step, { ended: false });
    const attempt = {
      id: step.id,
      outcome,
      exitCode: outcome === "success" || outcome === "failed" ? step.exitCode : undefined,
    };
    if (
      last &&
      ACTION_FIELDS.every((key) => last[key] === step[key]) &&
      last.childRun?.id === step.childRun?.id &&
      sameDetail(last, step)
    ) {
      previous.step = step;
      previous.attempts.push(attempt);
      previous.repeat += 1;
    } else {
      groups.push({ step, repeat: 1, attempts: [attempt] });
    }
  }
  return groups;
}

function AttemptList({ attempts, onLocateStep }: {
  attempts: Attempt[];
  onLocateStep?: (id: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <ol className="space-y-1 text-12 tabular-nums text-fg-muted">
      {attempts.map(({ id, outcome, exitCode }, index) => {
        const label = t("第 {{n}} 次", { n: index + 1 });
        return (
          <li key={id} className="flex flex-wrap items-center gap-x-3">
            {onLocateStep ? (
              <button
                type="button"
                title={t("在聊天里定位这一步")}
                className="underline underline-offset-2 hover:text-fg"
                onClick={() => onLocateStep(id)}
              >
                {label}
              </button>
            ) : <span>{label}</span>}
            <span className={cn(outcome === "failed" && "text-danger")}>{t(OUTCOME_LABEL[outcome])}</span>
            {Number.isInteger(exitCode) && <span>{t("退出码 {{code}}", { code: exitCode })}</span>}
          </li>
        );
      })}
    </ol>
  );
}

type TaskStepsProps = ({ steps: DeployStep[] } | { groups: StepGroup[] }) & {
  /** 可用时在聊天里定位单步或某一次尝试。 */
  onLocateStep?: (stepId: string) => void;
};

export function TaskSteps(props: TaskStepsProps) {
  const { onLocateStep } = props;
  const { t } = useTranslation();
  // 步骤标题是 Rust 拼的（"解压归档" / "重启服务 nginx"），英文界面要兜底。
  const localize = useStepTitle();
  const [expandedKeys, setExpandedKeys] = useState<string[]>([]);
  // 先分组，再隐藏内部步骤，避免合并实际不相邻的操作。
  const groups = "groups" in props ? props.groups : groupSteps(props.steps);
  const items = groups
    .filter(({ step }) => step.category !== "internal")
    .map(({ step, repeat, attempts }): ThoughtChainItemType => {
      const key = attempts[0].id;
      const outcome = attempts[repeat - 1].outcome;
      const recovered = outcome === "success" && attempts.some((a) => a.outcome === "failed");
      const repeated = repeat > 1;
      // 旧记录的标题可能直接取自命令首行。
      const title = repeated && step.command && (
        step.title.includes(step.command) || step.command.trimStart().startsWith(step.title.replace(/…$/, ""))
      ) ? t("执行命令") : localize(step.title);
      return {
        key,
        title: (
          <button
            type="button"
            aria-expanded={repeated ? expandedKeys.includes(key) : undefined}
            title={!repeated && onLocateStep ? t("在聊天里定位这一步") : undefined}
            onClick={(event) => {
              // 重试组交给 ThoughtChain 展开，定位入口在每次尝试上。
              if (repeated || !onLocateStep) return;
              event.stopPropagation();
              onLocateStep(step.id);
            }}
            className={cn(
              "inline-flex min-w-0 max-w-full items-center gap-2 rounded-[4px] text-left hover:text-fg",
              outcome === "running" && "extreme-step-sweep",
            )}
          >
            <span className="truncate">{title}</span>
            {repeated && (
              <span className="shrink-0 whitespace-nowrap text-12 text-fg-muted">
                ×{repeat} · {t(recovered ? "重试后成功" : OUTCOME_LABEL[outcome])}
              </span>
            )}
          </button>
        ),
        description: repeated ? undefined : step.detail || undefined,
        status: outcome === "running" ? "loading" : outcome === "success" ? "success" :
          outcome === "failed" ? "error" : undefined,
        collapsible: repeated || Boolean(
          step.command || step.script || step.stdout || step.stderr || step.rollback || step.backupPath || step.childUsage,
        ),
        content: repeated ? (
          <div className="space-y-1 text-12 text-fg-muted">
            {step.risk && <p>{t("风险")}：{t(RISK_LABEL[step.risk])}</p>}
            <AttemptList attempts={attempts} onLocateStep={onLocateStep} />
          </div>
        ) : (
          <div className="min-w-0 space-y-1 text-11 text-fg-muted">
            {/* Agent 步骤标出风险：危险操作即使执行完了也要看得见。 */}
            {step.risk && (
              <p>
                {t("风险")}：{t(RISK_LABEL[step.risk])}
              </p>
            )}
            {step.command && <pre className="overflow-x-auto rounded-md bg-surface-2 px-2 py-1">{step.command}</pre>}
            {/* `cd` 包装、退出码回传与内部标记：调试用，默认收起。 */}
            {step.script && step.script !== step.command && (
              <details>
                <summary className="cursor-pointer select-none text-fg-subtle">
                  {t("实际执行脚本（含 cd 包装与退出码）")}
                </summary>
                <pre className="mt-1 overflow-x-auto rounded-md bg-surface-2 px-2 py-1">
                  {step.script}
                </pre>
              </details>
            )}
            {step.exitCode != null && <p>exit {step.exitCode}</p>}
            {step.childUsage && (
              <details>
                <summary className="cursor-pointer select-none text-fg-subtle">
                  <UsageSource child usage={step.childUsage} />
                </summary>
                <p className="mt-1">
                  {t("输入 {{input}}，输出 {{output}}", {
                    input: step.childUsage.inputTokens.toLocaleString(),
                    output: step.childUsage.outputTokens.toLocaleString(),
                  })}
                </p>
              </details>
            )}
            {(step.stdout || step.stderr) && (
              <pre className="max-h-44 overflow-auto whitespace-pre-wrap rounded-md bg-surface-2 px-2 py-1">
                {[step.stdout, step.stderr].filter(Boolean).join("\n")}
              </pre>
            )}
            {step.truncated && (
              <p className="text-warning">{t("输出过长，已截断（只保留前 8 MiB）")}</p>
            )}
            {/* 写文件的备份：路径与回滚命令都要能被复制出来。 */}
            {step.backupPath && (
              <p className="break-all">
                {t("备份")}：<code>{step.backupPath}</code>
              </p>
            )}
            {step.rollback && (
              <p className="break-all text-warning">
                {t("回滚")} · <code>{step.rollback}</code>
                <button
                  type="button"
                  className="ml-1.5 hover:text-fg"
                  onClick={() => void copyTextWithFeedback(step.rollback ?? "")}
                >
                  {t("复制")}
                </button>
              </p>
            )}
          </div>
        ),
      };
    });
  return (
    <ThoughtChain
      className="px-3 py-2.5"
      line="solid"
      expandedKeys={expandedKeys}
      onExpand={setExpandedKeys}
      items={items}
    />
  );
}
