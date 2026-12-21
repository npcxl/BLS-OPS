import { UsageSource } from "./view/UsageSource";
/**
 * 对话里的一行工具步骤（Codex 式：命令跟着正文走）。
 *
 * 收起时只有一行「操作名 · 状态 · 耗时」；展开才看命令、stdout / stderr 与
 * 退出码。失败的步骤**不展开也露出一行关键原因**，否则用户得点开每一行猜。
 *
 * 连续多条短命令由一个组承载（见 `AgentStepRun`）：只在**相邻**步骤之间合并，
 * 中间夹着正文就分开 —— 那说明模型在解释，不是一串机械执行。
 */
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LiveChildren, WaitDuration } from "./view/LiveRunProgress";
import { StepSkill } from "./StepSkill";
import { SqlBlock } from "./ReplyCodeBlock";
import { useStepTitle } from "./step-title-i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FileDiff,
  Loader2,
  Minus,
  Terminal,
  TriangleAlert,
  XCircle,
} from "@/components/icons";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { DatabaseInlineApproval } from "./DatabasePane";
import { AgentApprovalCard } from "./AgentApprovalCard";
import { ExtremeIconButton } from "./ExtremeIconButton";
import type { DeployStep } from "./deploy-plan";
import { durationText } from "./format-time";
import type { MessageStepPart } from "./message-parts";
import type { ApprovalEntry } from "./view/types";
import type { AgentPlanStep } from "@/api/types/agent";
import {
  distributionLabels,
  partialChild,
  outcomeStatusText,
  settledCount,
  stepOutcome,
  tallyOutcomes,
  unexecutedReason,
} from "./step-state";

function firstLine(value: string | undefined): string {
  return (
    (value ?? "")
      .split("\n")
      .map((line) => line.trim())
      .find(Boolean) ?? ""
  );
}

function clip(value: string, limit = 140): string {
  return value.length <= limit ? value : `${value.slice(0, limit)}…`;
}

/** 失败时那句话：stderr 首行 > stdout 首行 > 退出码。 */
function failureReason(step: DeployStep | undefined): string {
  if (!step || step.state !== "failed") return "";
  const reason = firstLine(step.stderr) || firstLine(step.stdout);
  if (reason) return clip(reason);
  if (step.exitCode != null) return `exit ${step.exitCode}`;
  return "";
}

function StepOutput({ value, label, copyLabel, error = false }: {
  value: string;
  label: string;
  copyLabel: string;
  error?: boolean;
}) {
  const { t } = useTranslation();
  const [showAll, setShowAll] = useState(false);
  const long = value.length > 8000;
  return (
    <div>
      <div className="mb-1 flex items-center justify-between gap-2">
        <p className="extreme-core-step-meta">{label}</p>
        <ExtremeIconButton label={copyLabel} icon={Copy} iconSize={11} className="size-6 shrink-0" onClick={() => void copyTextWithFeedback(value)} />
      </div>
      <pre data-selectable="" className={cn("extreme-core-step-code", error && "extreme-core-step-stderr")}>
        {long && !showAll ? value.slice(0, 8000) : value}
      </pre>
      {long && <button type="button" className="mt-1 text-fg-muted underline" aria-expanded={showAll} onClick={() => setShowAll(!showAll)}>
        {showAll ? t("收起长输出") : t("显示完整输出")}
      </button>}
    </div>
  );
}

/** 按工具类型给一枚轻图标，让读/列/写/命令/MCP 一眼可辨。 */
export function AgentStepRow({
  step,
  part,
  approval,
  goal,
  server,
  taskId,
  taskEnded = false,
  uncertain = false,
  onDecide,
  onOpenOutput,
  onOpenChanges,
}: {
  step?: DeployStep;
  part: MessageStepPart;
  approval?: ApprovalEntry;
  goal?: string | null;
  server?: string;
  /** 只有同一任务里的步骤才能被计划卡命中（两轮都叫 s1 时靠它区分）。 */
  taskId?: string;
  /** 所属任务已进入终态（已停止 / 已中断 / 完成 / 失败）：不再允许步骤继续显示「运行中」。 */
  taskEnded?: boolean;
  uncertain?: boolean;
  onDecide?: (allow: boolean) => void;
  onOpenOutput?: () => void;
  onOpenChanges?: (changeId?: string) => void;
}) {
  const { t } = useTranslation();
  const defaultExpanded =
    useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  // 默认展开只决定**首次挂载**；当前对话里手动收起 / 展开优先。
  const [expanded, setExpanded] = useState(defaultExpanded);
  const state = stepOutcome({ step, part, approval, taskEnded, uncertain });
  const running = state === "running";
  const waiting = state === "waiting";
  /*
   * 类别来自后端的结构化字段（旧记录没有 → 按真实执行保守展示）：
   * * `internal` 平台内部纠错：命令没执行，不是服务器失败；
   * * `denied`   权限 / 审批 / 安全边界拦下，或用户拒绝。
   */
  const internal = step?.category === "internal" || Boolean(part.internal);
  const userDenied = state === "unexecuted" && step?.blocked !== "withdrawn" &&
    (Boolean(part.denied) || approval?.phase === "denied");
  // 未执行（含待确认时取消）不是红色"失败"。是否被权限拦下由展开里的原因说明。
  const denied = state === "unexecuted";
  const failed = state === "failed";
  // `DeployStep.title` 已经是后端 summary / 命令首行算出来的操作名。
  const localize = useStepTitle();
  const title = localize(part.label?.trim() || step?.title || t("工具调用"));
  const duration = !running && !waiting && step?.elapsedMs
    ? durationText(step.elapsedMs, t)
    : "";
  // 只有真实执行失败才在收起状态露一行红色原因；内部纠错的原因留在展开详情里。
  const childInvestigation = step?.sourceTool === "child_agent" || step?.sourceTool === "parallel_readonly_agents";
  const reason = failed && !childInvestigation ? failureReason(step) : "";
  /*
   * 未执行也要在收起状态给出**有来源**的原因（用户拒绝 / 只读拦截 / 待确认时结束），
   * 否则用户只能看到一个「未执行」去猜为什么。没有证据时返回空串，不编理由。
   */
  const skippedReason = denied && !internal && !userDenied ? unexecutedReason({ step, part, approval }, t) : "";
  const note = reason || skippedReason;
  const canExpand = Boolean(
    part.databaseStep?.detail || step?.command || step?.script || step?.stdout || step?.stderr || step?.rollback || step?.backupPath ||
      step?.cwd || step?.server || step?.exitCode != null || onOpenOutput,
  );
  const approvalPending = waiting && approval && onDecide;
  const canOpenDiff = Boolean(
    !approvalPending &&
      onOpenChanges &&
      step?.remotePath &&
      step.sourceTool === "write_file" &&
      step.state === "success",
  );
  /*
   * 状态文案只有一处来源：未执行 / 结果待核实 / 已完成 / 失败 / 待确认。
   * 任务卡还没接回来（`step` 缺失）时不写「待执行」——
   * 那会让一条已经跑完的历史命令看起来像还没开始。
   */
  const statusText = partialChild(step) ? t("部分结果") : outcomeStatusText(state, { step, part, approval }, t);

  return (
    <div
      className={cn(
        "extreme-core-step",
        running && "extreme-core-step-running",
        approvalPending && "extreme-core-step-with-approval",
      )}
      role="listitem"
      data-step-part={part.id}
      data-step-index={part.stepIndex}
      data-task-id={taskId ?? part.taskId ?? undefined}
      data-plan-step={part.planStepId}
      data-plan-group={part.groupId}
      data-state={state}
    >
      <button
        hidden={Boolean(approvalPending)}
        type="button"
        className="extreme-core-step-head"
        aria-expanded={canExpand && !(step?.childRun && onOpenOutput) ? expanded : undefined}
        onClick={() => {
          if (step?.childRun && onOpenOutput) onOpenOutput();
          else if (canExpand) setExpanded((value) => !value);
        }}
      >
        <span className="extreme-core-step-icon">
          {running ? (
            <Loader2 size={12} className="motion-safe:animate-spin" />
          ) : state === "unverified" ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : partialChild(step) ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : failed ? (
            <XCircle size={12} className="text-danger" />
          ) : denied ? (
            <Minus size={12} className="text-fg-subtle" />
          ) : state === "success" ? (
            <Check size={12} className="text-success" />
          ) : waiting ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : (
            <span className="extreme-core-step-dot" />
          )}
        </span>
        <StepSkill steps={[step]} />
        {running && <span className="extreme-core-step-status">{t("执行中")}</span>}
        <span className={cn("extreme-core-step-title", running && "extreme-text-sweep")} title={title}>{title}</span>
        {step?.server && step.sourceTool === "child_agent" && (
          <span className="extreme-core-step-status text-fg-subtle" title={t("子任务服务器")}>
            @{step.server}
          </span>
        )}
        {statusText && !running && (
          <span
            className={cn(
              "extreme-core-step-status",
              failed && (partialChild(step) ? "text-warning" : "text-danger"),
              waiting && !denied && "text-warning",
              (denied || internal) && "text-fg-subtle",
            )}
          >
            {statusText}
          </span>
        )}
        {duration && <span className="extreme-core-step-duration">{duration}</span>}
        {canOpenDiff && (
          <span
            role="button"
            tabIndex={0}
            className="extreme-core-step-diff-link"
            onClick={(event) => {
              event.stopPropagation();
              onOpenChanges?.();
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                event.stopPropagation();
                onOpenChanges?.();
              }
            }}
          >
            <FileDiff size={11} />
            <span>{t("查看变更")}</span>
          </span>
        )}
        {canExpand && (
          <span className="extreme-core-step-chevron">
            {expanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
          </span>
        )}
      </button>

      {/* 失败不展开也给出关键原因；未执行给出有来源的原因：一行，够判断要不要点开。 */}
      {!approvalPending && note && !expanded && (
        <p className={cn("extreme-core-step-reason", !reason && "extreme-core-step-reason-muted")}>
          {note}
        </p>
      )}

      {waiting && part.databaseStep && <DatabaseInlineApproval turnId={part.taskId}/>}
      {approvalPending && (
        <div className="extreme-core-step-approval">
          <AgentApprovalCard
            approval={approval.approval}
            goal={goal}
            phase={approval.phase}
            failure={approval.failure}
            stepState={step?.state ?? null}
            onDecide={onDecide}
            onOpenChanges={onOpenChanges && approval.approval.changeId
              ? () => onOpenChanges(approval.approval.changeId ?? undefined)
              : undefined}
            onOpenOutput={onOpenOutput}
          />
        </div>
      )}

      {!approvalPending && expanded && (
        <div className="extreme-core-step-detail">
          {!part.databaseStep && (step?.server || server) && <p className="extreme-core-step-meta">{t("服务器")} · {step?.server || server}</p>}
          {step?.cwd && <p className="extreme-core-step-meta break-all">{t("工作目录")} · <code>{step.cwd}</code></p>}
          {step?.detail && <p className="extreme-core-step-meta">{step.detail}</p>}
          {step?.risk && step.risk !== "read" && (
            <p className="extreme-core-step-meta">
              {t("风险")}：{step.risk === "danger" ? t("危险") : t("写入")}
            </p>
          )}
          {step?.command && part.databaseStep && <SqlBlock sql={step.command}/>}
          {step?.command && !part.databaseStep && (
            <div className="flex items-start gap-1">
              <pre className="extreme-core-step-code min-w-0 flex-1">{step.command}</pre>
              <ExtremeIconButton
                label={t("复制命令")}
                icon={Copy}
                iconSize={11}
                className="size-6 shrink-0"
                onClick={() => void copyTextWithFeedback(step.command!)}
              />
            </div>
          )}
          {step?.script && step.script !== step.command && (
            <details>
              <summary className="cursor-pointer select-none text-fg-subtle">
                {t("实际执行脚本（含 cd 包装与退出码）")}
              </summary>
              <pre className="extreme-core-step-code mt-1">{step.script}</pre>
            </details>
          )}
          {step?.exitCode != null && <p className="extreme-core-step-meta">exit {step.exitCode}</p>}
          {step?.childUsage && (
            /* token 是模型内部账本，不当成执行结果摆出来；要看再展开。 */
            <details>
              <summary className="cursor-pointer select-none text-fg-subtle">
                <UsageSource child usage={step.childUsage} />
              </summary>
              <p className="extreme-core-step-meta mt-1">
                {t("输入 {{input}}，输出 {{output}}", {
                  input: step.childUsage.inputTokens.toLocaleString(),
                  output: step.childUsage.outputTokens.toLocaleString(),
                })}
              </p>
            </details>
          )}
          {step?.stale && (
            <p className="text-warning">
              {t("结果来自中断前，服务器状态可能已变化；使用前请重新核实。")}
            </p>
          )}
          {step?.stdout && <StepOutput value={step.stdout} label={t("输出")} copyLabel={t("复制输出")} />}
          {step?.stderr && <StepOutput value={step.stderr} label={internal ? t("诊断详情") : t("错误输出")} copyLabel={t("复制错误输出")} error={!internal} />}
          {step?.truncated && (
            <p className="text-warning">{t("输出过长，已截断（只保留前 8 MiB）")}</p>
          )}
          {step?.backupPath && (
            <p className="break-all">
              {t("备份")}：<code>{step.backupPath}</code>
            </p>
          )}
          {step?.rollback && (
            <p className="break-all text-warning">
              {t("回滚")} · <code>{step.rollback}</code>
            </p>
          )}
          {onOpenOutput && !internal && (
            <Button variant="ghost" size="xs" className="gap-1.5 rounded-full bg-surface-2 px-3 text-fg-muted hover:bg-surface-hover hover:text-fg" onClick={onOpenOutput}>
              {!part.databaseStep && <Terminal size={12} />}
              {t(part.databaseStep ? "在右侧查看" : "在右侧终端查看")}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

export interface AgentStepItem {
  part: MessageStepPart;
  step?: DeployStep;
  approval?: ApprovalEntry;
}

const ACTIVE = new Set(["running", "waiting", "approved"]);

/** 按时间顺序选出当前最值得展示的焦点步骤：待确认 > 正在运行 > 已批准 > 即将执行 > 末条。 */
function pickFocusRow<T extends { outcome: string }>(rows: T[]): T | undefined {
  return (
    rows.find((row) => row.outcome === "waiting") ??
    rows.find((row) => row.outcome === "running") ??
    rows.find((row) => row.outcome === "approved") ??
    rows.find((row) => row.outcome === "pending") ??
    rows[rows.length - 1]
  );
}

/** The enclosing plan stage is linked by ID. Tool output can update independently. */
export function AgentStepRun({
  items,
  goal,
  server,
  taskId,
  taskEnded = false,
  uncertain = false,
  batchInProgress = false,
  showLatestFinding = false,
  planStep,
  onDecide,
  onOpenOutput,
  onOpenChanges,
}: {
  items: AgentStepItem[];
  goal?: string | null;
  server?: string;
  taskId: string;
  taskEnded?: boolean;
  uncertain?: boolean;
  batchInProgress?: boolean;
  showLatestFinding?: boolean;
  planStep?: AgentPlanStep;
  onDecide?: (entry: ApprovalEntry, allow: boolean) => void;
  onOpenOutput?: (stepId: string) => void;
  onOpenChanges?: (changeId?: string) => void;
}) {
  const { t } = useTranslation();
  const defaultExpanded =
    useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  const [userExpanded, setUserExpanded] = useState<boolean>();
  const reveal = useExtremeStore((state) => state.stepReveal);
  const currentWorkspace = useExtremeStore((state) => state.workspaceId);
  const revealHere = Boolean(
    reveal &&
      reveal.workspaceId === currentWorkspace &&
      reveal.taskId === taskId &&
      ((reveal.planStepId && items.some((item) => item.part.planStepId === reveal.planStepId)) ||
        (reveal.stepIndex !== undefined &&
          items.some((item) => item.part.stepIndex === reveal.stepIndex))),
  );
  useEffect(() => {
    if (revealHere) setUserExpanded(true);
  }, [revealHere]);

  const rows = items.map((item) => ({
    ...item,
    outcome: stepOutcome({
      step: item.step,
      part: item.part,
      approval: item.approval,
      taskEnded,
      uncertain,
    }),
  }));
  const activeRows = rows.filter((row) => ACTIVE.has(row.outcome));
  const waitingRows = rows.filter((row) => row.outcome === "waiting");
  const running = rows.some((row) => row.outcome === "running");
  const executing = !taskEnded && (activeRows.length > 0 ||
    (!uncertain && batchInProgress && rows.some((row) => row.outcome === "pending")));
  // 默认始终保持单行安静展示，绝不自动展开/收起造成画面跳动；
  // 仅在用户主动点开（或开启详细模式 / 计划定位）时展开，审批卡则始终可见。
  const expanded = userExpanded ?? defaultExpanded;
  const visibleRows = expanded ? rows : waitingRows;
  const children = rows.filter((row) => row.step?.sourceTool === "child_agent");
  const childGroups = new Set(children.map((child) => child.part.groupId));
  /*
   * 统计口径这里只有一份：内部纠错不占分母（命令没发到服务器），并行派发的
   * 父行与子任务不重复计数。其余按真实结果分四类，没执行 / 结果未知不混进
   * "已执行"里 —— 那正是「已执行 6 个步骤 · 6 个未执行」的来源。
   */
  const countedRows = rows.filter(
    (row) =>
      !row.step || (row.step.category !== "internal" && !row.part.internal),
  ).filter(
    (row) =>
      row.step?.sourceTool !== "parallel_readonly_agents" ||
      !childGroups.has(row.part.groupId),
  );
  const tally = tallyOutcomes(countedRows.map((row) => row.outcome));
  const totalCount = tally.total;
  const succeeded = tally.success;
  const partial = countedRows.filter((row) => row.outcome === "failed" && partialChild(row.step)).length;
  const failed = tally.failed - partial;
  const unexecuted = tally.unexecuted;
  const unverified = tally.unverified;
  const completedCount = settledCount(tally);
  const waiting = activeRows.some((row) => row.outcome === "waiting");
  const approved = activeRows.some((row) => row.outcome === "approved");
  const parallelGroups = new Set(rows.filter((row) => row.step?.sourceTool === "parallel_readonly_agents").map((row) => row.part.groupId));
  // A parallel dispatch already records its wall time. Do not add each child's duration again.
  const elapsedMs = rows.reduce((total, row) => {
    if (row.step?.sourceTool === "child_agent" && parallelGroups.has(row.part.groupId)) return total;
    return total + (row.step?.elapsedMs ?? 0);
  }, 0);
  const localizedTitle = useStepTitle();
  const first = countedRows[0] ?? rows[0];
  const focusRow = pickFocusRow(countedRows);
  const childGroup = children.length > 0 && countedRows.length === children.length;
  const liveChildren = children.flatMap(({ step }) => step?.childRun ? [step] : []);
  const hasLiveChildren = childGroup && executing && !uncertain;
  const allSucceeded = !executing && totalCount > 0 && succeeded === totalCount;
  // 事件决定当前步骤。批次尚未关闭时保留最后一项标题，回执直接更新状态。
  const showFocus = !expanded && (executing || (batchInProgress && !taskEnded && !uncertain));
  const focusTitle = showFocus && focusRow
    ? localizedTitle(focusRow.part.label || focusRow.step?.title || t("工具调用"))
    : "";
  const title = hasLiveChildren ? t("{{n}} 个子任务", { n: children.length })
    : focusTitle || (childGroup
    ? t("{{n}} 个子任务", { n: children.length })
    : totalCount === 1
      ? localizedTitle(first.part.label || first.step?.title || t("工具调用"))
      : executing
        ? waiting ? t("等待确认") : t("正在执行步骤")
        : t("本批操作"));
  const progressMeta = hasLiveChildren ? t("已结束 {{done}}/{{total}}", { done: completedCount, total: totalCount }) : "";
  /*
   * 单个步骤直接说结果；多个步骤给完整分布。全被拦下时只剩「N 项未执行」，
   * 不会再出现标题说"已执行"、后面又说"未执行"的自相矛盾。
   */
  const distribution = !executing && totalCount === 1
    ? [
        succeeded === 1
          ? t("已完成")
          : failed === 1
            ? t("失败")
            : unexecuted === 1
              ? t("未执行")
              : unverified === 1
                ? t("结果待核实")
                : "",
      ]
    : distributionLabels({ ...tally, failed }, t);
  const summary = [
    progressMeta,
    ...(hasLiveChildren ? (failed ? [t("{{n}} 项失败", { n: failed })] : []) : distribution),
    partial ? t("{{count}} 项有部分结果", { count: partial }) : "",
    planStep?.superseded ? t("已撤回") : "",
  ].filter(Boolean);
  const runningChildren = children.filter((row) => row.outcome === "running").length;
  const currentStatus = !expanded && waiting
    ? t("等待你的确认")
    : !expanded && approved
      ? t("已批准")
      : runningChildren > 1 || (hasLiveChildren && runningChildren > 0)
        ? t("{{n}} 个子任务执行中", { n: runningChildren })
        : !expanded && running
          ? t("执行中")
          : "";
  const meta = [...new Set([currentStatus, ...summary].filter(Boolean))].join(" · ");
  const quiet = showFocus && !waiting && !approved;
  const showSummary = !expanded && !showFocus;
  const stage = planStep?.title && planStep.title !== title ? planStep.title : null;
  const finding = showLatestFinding && !running && !uncertain && !waiting && !expanded
    ? [...rows].reverse().find((row) =>
        row.outcome === "success" && row.step?.risk === "read" &&
        row.step.sourceTool === "run_shell" && Boolean(row.step.stdout?.trim()),
      )
    : undefined;

  return (
    <div
      className="extreme-core-step-group"
      data-step-group={items.length}
      data-expanded={expanded ? "true" : "false"}
      data-state={waiting ? "waiting" : executing ? "running" : undefined}
      data-task-id={taskId}
    >
      <button
        type="button"
        className="extreme-core-step-group-head"
        data-live-line={quiet ? "true" : undefined}
        title={quiet ? [stage, title, meta].filter(Boolean).join(" · ") : undefined}
        aria-expanded={expanded}
        data-plan-steps={items.map((item) => item.part.planStepId).filter(Boolean).join(" ")}
        data-step-indices={items.map((item) => item.part.stepIndex).join(" ")}
        onClick={() => setUserExpanded(!expanded)}
      >
        <span className="extreme-core-step-icon">
          {waiting ? (
            <TriangleAlert size={13} className="shrink-0 text-warning" />
          ) : quiet && executing ? (
            <Terminal size={14} className="extreme-busy-terminal shrink-0" aria-hidden="true" />
          ) : executing ? (
            <Loader2 size={13} className="shrink-0 text-accent motion-safe:animate-spin" />
          ) : failed ? (
            <XCircle size={13} className="shrink-0 text-danger" />
          ) : partial || unverified || planStep?.state === "verifying" ? (
            <TriangleAlert size={13} className="shrink-0 text-warning" />
          ) : allSucceeded ? (
            <Check size={13} className="shrink-0 text-success" />
          ) : (
            <Terminal size={13} className="shrink-0 text-fg-subtle" />
          )}
        </span>
        <span className="extreme-core-step-track" data-summary={showSummary || hasLiveChildren || undefined}>
          {stage && (!quiet || !focusRow?.step?.skillId) && (
            <span className="extreme-core-step-stage" title={stage}>{stage} · </span>
          )}
          <span className="extreme-step-caption">
            {showFocus && <StepSkill inline={quiet} steps={[focusRow?.step]} />}
            <span className={cn("extreme-core-step-group-title", quiet && executing && "extreme-text-sweep")} title={title}>{title}</span>
          </span>
          {meta && <span className="extreme-core-step-summary-meta" title={meta}>{" · "}{meta}</span>}
          {showSummary && <StepSkill summary steps={countedRows.map((row) => row.step)} />}
        </span>
        {executing && !waiting && !uncertain && (
          <WaitDuration key={taskId + (hasLiveChildren ? "children" : focusRow?.part.id ?? "")}
            reason={hasLiveChildren ? t("等待子代理") : t("等待工具返回")} />
        )}
        {!executing && elapsedMs > 0 && (
          <span className="extreme-core-step-duration extreme-core-step-group-duration">
            {durationText(elapsedMs, t)}
          </span>
        )}
        <ChevronRight size={12} className="shrink-0 extreme-core-step-chevron-icon" />
      </button>
      {hasLiveChildren && liveChildren.length > 0 && !expanded && userExpanded === undefined && onOpenOutput && (
        <LiveChildren steps={liveChildren} onOpen={onOpenOutput} />
      )}
      {finding?.step && (
        <div className="flex flex-wrap items-baseline gap-x-2 px-6 pb-1 text-11 text-fg-muted">
          <p role="status" className="min-w-0 flex-1 break-words">
            <span className="font-medium">{t("最近检查")}</span>
            {" · "}{clip(firstLine(finding.step.stdout), 160)}
          </p>
          <button
            type="button"
            className="shrink-0 rounded text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent"
            onClick={() => onOpenOutput ? onOpenOutput(finding.step!.id) : setUserExpanded(true)}
          >
            {t("查看依据")}
          </button>
        </div>
      )}
      {visibleRows.length > 0 && (
        <div className="extreme-core-step-group-rows" role="list">
          {visibleRows.map((item) => (
            <AgentStepRow
              key={item.part.id}
              part={item.part}
              step={item.step}
              approval={item.approval}
              goal={goal}
              server={server}
              taskId={taskId}
              taskEnded={taskEnded}
              uncertain={uncertain}
              onDecide={item.approval && onDecide ? (allow) => onDecide(item.approval!, allow) : undefined}
              onOpenOutput={item.step && onOpenOutput ? () => onOpenOutput(item.step!.id) : undefined}
              onOpenChanges={onOpenChanges}
            />
          ))}
        </div>
      )}
    </div>
  );
}
