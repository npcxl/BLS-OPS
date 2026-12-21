import ThoughtLine from "@/components/reactbits/ThoughtLine";
import { ChatStatusMark } from "./view/ChatStatusMark";
import { UsageSource } from "./view/UsageSource";
/**
 * 对话里的一行工具步骤（Codex 式：命令跟着正文走）。
 *
 * 收起时只有一行「操作名 · 状态 · 耗时」；展开才看命令、stdout / stderr 与
 * 退出码。单次失败只标记在具体步骤上，错误输出随该步骤展开。
 *
 * 连续多条短命令由一个组承载（见 `AgentStepRun`）：只在**相邻**步骤之间合并，
 * 中间夹着正文就分开 —— 那说明模型在解释，不是一串机械执行。
 */
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LiveChildren, StageDuration } from "./view/LiveRunProgress";
import { StageDisclosure } from "./view/StageDisclosure";
import { StepSkill } from "./StepSkill";
import { SqlBlock } from "./ReplyCodeBlock";
import { useStepTitle } from "./step-title-i18n";
import { compactStepTitle, progressNote } from "./step-progress";
import { activitySummary } from "./activity-summary";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import {
  ChevronRight,
  Copy,
  FileDiff,
  Pencil,
  SquareTerminal,
  Minus,
  Terminal,
  TriangleAlert,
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
  attentionLabels,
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
  initiallyOpen,
  rememberOpen,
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
  initiallyOpen?: boolean;
  rememberOpen?: (open: boolean) => void;
  onDecide?: (allow: boolean) => void;
  onOpenOutput?: () => void;
  onOpenChanges?: (changeId?: string) => void;
}) {
  const { t } = useTranslation();
  const defaultExpanded =
    useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  // 默认展开只决定**首次挂载**；当前对话里手动收起 / 展开优先。
  const [expanded, setExpanded] = useState(initiallyOpen ?? defaultExpanded);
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
  const action = defaultExpanded || part.databaseStep ? title : compactStepTitle(title, step, t);
  const duration = !running && !waiting && step?.elapsedMs
    ? durationText(step.elapsedMs, t)
    : "";
  /*
   * 未执行也要在收起状态给出**有来源**的原因（用户拒绝 / 只读拦截 / 待确认时结束），
   * 否则用户只能看到一个「未执行」去猜为什么。没有证据时返回空串，不编理由。
   */
  const skippedReason = denied && !internal && !userDenied ? unexecutedReason({ step, part, approval }, t) : "";
  const canExpand = Boolean(
    step?.detail || step?.command || step?.script || step?.stdout || step?.stderr || step?.rollback || step?.backupPath ||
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
          else if (canExpand) {
            rememberOpen?.(!expanded);
            setExpanded(!expanded);
          }
        }}
      >
        <span className="extreme-core-step-icon">
          {running ? (
            <ChatStatusMark size={15} />
          ) : state === "unverified" ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : partialChild(step) ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : failed ? (
            <ChatStatusMark status="failed" size={15} />
          ) : denied ? (
            <Minus size={12} className="text-fg-subtle" />
          ) : state === "success" ? (
            <ChatStatusMark status="done" size={15} />
          ) : waiting ? (
            <TriangleAlert size={12} className="text-warning" />
          ) : (
            <span className="extreme-core-step-dot" />
          )}
        </span>
        <StepSkill steps={[step]} />
        {running && <span className="extreme-core-step-status">{t("执行中")}</span>}
        <span className={cn("extreme-core-step-title", running && "extreme-text-sweep")} title={action}>{action}</span>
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
            <ChevronRight size={12} />
          </span>
        )}
      </button>

      {!approvalPending && skippedReason && !expanded && (
        <p className="extreme-core-step-reason extreme-core-step-reason-muted">
          {skippedReason}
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

      <StageDisclosure open={!approvalPending && expanded} immediate={Boolean(approvalPending)}>{() => (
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
      )}</StageDisclosure>
    </div>
  );
}

export interface AgentStepItem {
  part: MessageStepPart;
  note?: string;
  continuation?: boolean;
  hasLaterGroup?: boolean;
  step?: DeployStep;
  approval?: ApprovalEntry;
}

// Count parallel work once, even inside a collapsed multi-section objective.
function groupElapsed(group: AgentStepItem[]) {
  let serial = 0, parallel = 0;
  const dispatch = group.find(item => item.step?.sourceTool === "parallel_readonly_agents");
  for (const { step } of group) {
    if (step?.sourceTool === "child_agent") parallel = Math.max(parallel, step.elapsedMs ?? 0);
    else if (step !== dispatch?.step) serial += step?.elapsedMs ?? 0;
  }
  return serial + (dispatch?.step?.elapsedMs || parallel);
}

const ACTIVE = new Set(["running", "waiting", "approved"]);

const activityIcons = {
  edit: <Pencil size={14} />,
  command: <SquareTerminal size={14} />,
  read: <FileDiff size={14} />,
  other: <Terminal size={14} />,
};

/** The enclosing plan stage is linked by ID. Tool output can update independently. */
export function AgentStepRun({
  items,
  sections,
  objective,
  planSteps,
  afterProse,
  nextLabel,
  nested,
  expansion,
  goal,
  server,
  taskId,
  taskEnded = false,
  uncertain = false,
  batchInProgress = false,
  liveTail = false,
  showLatestFinding = false,
  planStep,
  onDecide,
  onOpenOutput,
  onOpenChanges,
}: {
  items: AgentStepItem[];
  sections?: AgentStepItem[][];
  objective?: string;
  planSteps?: AgentPlanStep[];
  afterProse?: boolean;
  nextLabel?: string;
  nested?: boolean;
  expansion?: Map<string, boolean>;
  goal?: string | null;
  server?: string;
  taskId: string;
  taskEnded?: boolean;
  uncertain?: boolean;
  batchInProgress?: boolean;
  liveTail?: boolean;
  showLatestFinding?: boolean;
  planStep?: AgentPlanStep;
  onDecide?: (entry: ApprovalEntry, allow: boolean) => void;
  onOpenOutput?: (stepId: string) => void;
  onOpenChanges?: (changeId?: string) => void;
}): React.ReactElement {
  const { t } = useTranslation();
  const defaultExpanded =
    useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  const reduced = useExtremeSettingsStore((state) => state.motion === "reduced");
  const localExpansion = useRef(new Map<string, boolean>());
  const openSteps = expansion ?? localExpansion.current;
  const sectionKey = "section:" + items[0].part.id;
  const [userExpanded, setUserExpanded] = useState<boolean | undefined>(() => expansion?.get(sectionKey));
  const reveal = useExtremeStore((state) => state.stepReveal);
  const currentWorkspace = useExtremeStore((state) => state.workspaceId);
  const revealHere = Boolean(
    reveal &&
      reveal.workspaceId === currentWorkspace &&
      reveal.taskId === taskId &&
      (reveal.stepIndex !== undefined
        ? items.some((item) => item.part.stepIndex === reveal.stepIndex)
        : reveal.planStepId && (sections ?? [items]).some(group => !group[0].hasLaterGroup &&
          group.some(item => item.part.planStepId === reveal.planStepId))),
  );
  useEffect(() => {
    if (revealHere) {
      setUserExpanded(true);
      if (nested) openSteps.set(sectionKey, true);
    }
  }, [revealHere, nested, openSteps, sectionKey]);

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
  const localizedTitle = useStepTitle();
  const first = countedRows[0] ?? rows[0];
  const childGroup = !sections && children.length > 0 && countedRows.length === children.length;
  const liveChildren = children.flatMap(({ step }) => step?.childRun ? [step] : []);
  const hasLiveChildren = childGroup && executing && !uncertain;
  const detailRows = childGroup && !defaultExpanded ? countedRows : rows;
  const useChildLinks = childGroup && !defaultExpanded && !uncertain && !waiting &&
    liveChildren.length === children.length && !liveChildren.some(step => taskEnded &&
      (step.state === "running" || step.state === "pending"));

  // Label the whole phase, independent of the tool currently emitting output.
  // If no phase is available, summarize the first actions rather than chasing
  // the latest stdout, executable or skill on every receipt.
  const action = (item: AgentStepItem) => compactStepTitle(
    localizedTitle(item.part.label || item.step?.title || t("工具调用")), item.step, t,
  );
  const note = !afterProse && first.step?.sourceTool && !first.part.databaseStep && !planStep?.superseded
    ? progressNote(first.note, first.step) : undefined;
  const stage = (!items[0].continuation && (!afterProse || objective || nested) && planStep?.title.trim()) || note;
  const purpose = childGroup ? [stage, t("{{n}} 个子任务", { n: children.length })].filter(Boolean).join(" · ")
    : stage || (unexecuted === totalCount && totalCount > 1 ? t("本批操作")
      : [...new Set(countedRows.slice(0, 2).map(action))].join(" · ") || action(first));
  const summary = !defaultExpanded && !nested && !childGroup && !waiting && !approved && !first.part.databaseStep &&
    (sections || afterProse || (!stage && countedRows.length > 1 && first.step?.sourceTool))
    ? activitySummary(countedRows, t) : undefined;
  const compact = Boolean(summary?.label);
  const heading = !waiting && !approved && !nested ? objective : undefined;
  const title = heading || summary?.label || purpose;
  const runningChildren = children.filter(row => row.outcome === "running").length;
  const inlineDecision = waiting && waitingRows.every(row => (row.approval && onDecide) || row.part.databaseStep);
  const status = waiting ? (inlineDecision ? "" : t("等待你的确认")) : approved ? t("已批准")
    : hasLiveChildren && runningChildren ? t("{{n}} 个子任务执行中", { n: runningChildren })
    : running ? t("执行中") : "";
  // A failed attempt can be retried. Show its result in the details only.
  const distribution = !expanded
    ? attentionLabels(tally, t)
    : !executing && totalCount === 1
      ? [succeeded ? t("已完成") : failed ? t("失败") : unexecuted ? t("未执行") : unverified ? t("结果待核实") : ""]
      : distributionLabels({ ...tally, failed }, t);
  const meta = [
    heading && summary?.label ? summary.label : "",
    nested && !expanded && !childGroup && totalCount > 1 ? t("{{n}} 次调用", { n: totalCount }) : "",
    compact && running && summary?.active && !heading ? "" : status,
    ...(hasLiveChildren ? [
      t("已结束 {{done}}/{{total}}", { done: completedCount, total: totalCount }),
      expanded && failed ? t("{{n}} 项失败", { n: failed }) : "",
    ] : distribution),
    expanded && partial ? t("{{count}} 项有部分结果", { count: partial }) : "",
    planStep?.superseded ? t("已撤回") : "",
  ].filter(Boolean).join(" · ");

  const dispatch = rows.find(row => row.step?.sourceTool === "parallel_readonly_agents");
  const elapsedMs = sections
    ? sections.reduce((total, group) => total + groupElapsed(group), 0)
    : groupElapsed(items);
  const working = executing && !waiting && !uncertain && !approved;
  const quiet = !expanded && (working || liveTail) && !childGroup && !waiting && !approved &&
    !unverified && !unexecuted && !planStep?.superseded;
  const dispatchTarget = expanded && childGroup && !defaultExpanded ? dispatch?.part : undefined;
  const glyph = (waiting && !inlineDecision) || unverified || planStep?.state === "verifying"
    ? <TriangleAlert size={14} className="text-warning" />
    : compact && summary ? activityIcons[summary.icon] : "none";
  const finding = expanded && showLatestFinding && !running && !uncertain && !waiting
    ? [...rows].reverse().find(row =>
      row.outcome === "success" && row.step?.risk === "read" &&
      row.step.sourceTool === "run_shell" && Boolean(row.step.stdout?.trim()))
    : undefined;

  const renderRows = (list: typeof rows) => (
    <div className="extreme-core-step-group-rows" role="list">
      {list.map(item => (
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
          initiallyOpen={openSteps.get(item.part.id)}
          rememberOpen={open => openSteps.set(item.part.id, open)}
          onDecide={item.approval && onDecide ? (allow) => onDecide(item.approval!, allow) : undefined}
          onOpenOutput={item.step && onOpenOutput ? () => onOpenOutput(item.step!.id) : undefined}
          onOpenChanges={onOpenChanges}
        />
      ))}
    </div>
  );

  return (
    <div
      className="extreme-core-step-group"
      data-step-group={items.length}
      data-activity-summary={compact || undefined}
      data-objective={heading ? "true" : undefined}
      data-section-count={sections?.length}
      data-expanded={expanded}
      data-live-tail={liveTail || undefined}
      data-state={waiting ? "waiting" : executing ? "running" : undefined}
      data-task-id={taskId}
    >
      {!(inlineDecision && waitingRows.length === rows.length) && <ThoughtLine
        working={working && !(expanded && sections)}
        shimmer={!reduced}
        glyph={glyph}
        timing={<StageDuration elapsedMs={elapsedMs} running={working && running} />}
        className="extreme-core-step-group-head"
        data-task-id={dispatchTarget?.taskId}
        data-step-index={dispatchTarget?.stepIndex}
        data-plan-step={dispatchTarget?.planStepId}
        data-live-line={working || undefined}
        title={[heading || (sections ? summary?.detail : purpose), meta, nextLabel].filter(Boolean).join(" · ")}
        aria-expanded={expanded}
        data-plan-steps={items.map((item) => item.part.planStepId).filter(Boolean).join(" ")}
        data-step-indices={items.map((item) => item.part.stepIndex).join(" ")}
        onClick={() => {
          if (!sections) openSteps.set(sectionKey, !expanded);
          setUserExpanded(!expanded);
        }}
      >
        <span className="extreme-step-caption">
          <span className="extreme-core-step-group-title thought-line__text">{title}</span>
        </span>
        {meta && <span className={quiet || (heading && !expanded && !waiting && !unverified && !unexecuted && !approved && !planStep?.superseded) ? "sr-only" : "extreme-core-step-summary-meta"} title={meta}> · {meta}</span>}
      </ThoughtLine>}
      {/* Requests requiring a decision must never be gated by a disclosure. */}
      {waiting ? renderRows(expanded ? detailRows : waitingRows) : (
        <StageDisclosure open={expanded}>
          {() => sections ? (
            <div className="extreme-activity-sections">
              {sections.map((group, index) => (
                <AgentStepRun
                  key={group[0].part.id}
                  nested
                  items={group}
                  taskId={taskId}
                  goal={goal}
                  server={server}
                  expansion={openSteps}
                  planStep={planSteps?.find(step => step.id === group[0].part.planStepId)}
                  taskEnded={taskEnded}
                  uncertain={uncertain}
                  batchInProgress={batchInProgress && index === sections.length - 1}
                  showLatestFinding={showLatestFinding && index === sections.length - 1}
                  onDecide={onDecide}
                  onOpenOutput={onOpenOutput}
                  onOpenChanges={onOpenChanges}
                />
              ))}
            </div>
          ) : <>
            {useChildLinks && onOpenOutput
              ? <LiveChildren steps={liveChildren} parts={children.map(row => row.part)} onOpen={onOpenOutput} />
              : renderRows(detailRows)}
            {finding?.step && onOpenOutput && (
              <div className="extreme-progress-evidence text-11 text-fg-muted">
                <p role="status" className="min-w-0 truncate">
                  {t("最近检查")} · {clip(firstLine(finding.step.stdout), 160)}
                </p>
                <button type="button" className="shrink-0 hover:underline" onClick={() => onOpenOutput(finding.step!.id)}>
                  {t("查看依据")}
                </button>
              </div>
            )}
          </>}
        </StageDisclosure>
      )}
      {expanded && nextLabel && (
        <div className="ml-6 truncate text-12 text-fg-muted extreme-progress-next" title={nextLabel} data-testid="planned-next-step">
          {nextLabel}
        </div>
      )}
    </div>
  );
}
