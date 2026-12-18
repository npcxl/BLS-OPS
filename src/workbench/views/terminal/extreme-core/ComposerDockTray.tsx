import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ArrowUp,
  Check,
  CheckCircle2,
  ChevronDown,
  ExternalLink,
  FileDiff,
  Info,
  Minus,
  Pencil,
  Trash2,
  X,
  XCircle,
} from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import type { AgentPlan, AgentPlanStep } from "@/api/types/agent";
import { cn } from "@/lib/cn";
import { queuePreview, type QueuedSend } from "./send-queue";
import { isTerminal, type TaskStatus } from "./task";
import { planStageLabel } from "./run-state";
import { ExtremeIconButton } from "./ExtremeIconButton";
import { FileKindIcon } from "./FileKindIcon";

export type ComposerDockTab = "plan" | "queue" | "changes";

export interface DockChangedFile {
  id: string;
  taskId: string;
  path: string;
  additions: number;
  deletions: number;
  created?: boolean;
  status?: string;
}

function splitChangedPath(path: string): { name: string; dir: string } {
  const clean = path.replace(/\\/g, "/");
  const idx = clean.lastIndexOf("/");
  if (idx < 0) return { name: clean, dir: "" };
  return { name: clean.slice(idx + 1) || clean, dir: clean.slice(0, idx) || "/" };
}

/**
 * 每条任务各自的「任务列表」折叠状态。
 *
 * 放在模块级而不是组件内：切会话回来后组件会重挂载，用户手动收起的状态不能丢失。
 */
const planCollapsedByTask = new Map<string, boolean>();
const PLAN_COLLAPSED_PREFIX = "bls-ops.dock-plan-collapsed.v1:";

function savedPlanCollapsed(taskId: string): boolean | undefined {
  const inMemory = planCollapsedByTask.get(taskId);
  if (inMemory !== undefined) return inMemory;
  try {
    const saved = localStorage.getItem(PLAN_COLLAPSED_PREFIX + taskId);
    if (saved === "1" || saved === "0") return saved === "1";
  } catch { /* Keep the in-memory preference. */ }
  return undefined;
}

function savePlanCollapsed(taskId: string, collapsed: boolean) {
  planCollapsedByTask.set(taskId, collapsed);
  try { localStorage.setItem(PLAN_COLLAPSED_PREFIX + taskId, collapsed ? "1" : "0"); }
  catch { /* Keep the in-memory preference. */ }
}

/** 仅供测试清理模块级记忆。 */
export function resetComposerDockMemory() {
  planCollapsedByTask.clear();
  try {
    for (let index = localStorage.length - 1; index >= 0; index--) {
      const key = localStorage.key(index);
      if (key?.startsWith(PLAN_COLLAPSED_PREFIX)) localStorage.removeItem(key);
    }
  } catch { /* Storage may be unavailable. */ }
}

/** Antigravity 风格 8 瓣轻盈旋转加载图标。 */
function StarburstSpinner({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 16 16"
      width="14"
      height="14"
      aria-hidden="true"
      className={cn("motion-safe:animate-[spin_1.4s_linear_infinite]", className)}
    >
      {[0, 45, 90, 135, 180, 225, 270, 315].map((deg, idx) => (
        <line
          key={deg}
          x1="8"
          y1="2.2"
          x2="8"
          y2="4.9"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          opacity={0.3 + ((idx + 1) / 8) * 0.7}
          transform={`rotate(${deg} 8 8)`}
        />
      ))}
    </svg>
  );
}

function StepStatusIcon({ step, taskEnded }: { step: AgentPlanStep; taskEnded: boolean }) {
  if (
    taskEnded &&
    (step.state === "running" || step.state === "verifying" || step.state === "waiting")
  ) {
    return <span className="size-2 rounded-full bg-warning" aria-hidden="true" />;
  }
  switch (step.state) {
    case "done":
      return <CheckCircle2 size={14} className="text-success/90" />;
    case "running":
      return <StarburstSpinner className="text-accent" />;
    case "verifying":
    case "waiting":
      return <span className="size-2 rounded-full bg-warning" aria-hidden="true" />;
    case "failed":
      return <XCircle size={14} className="text-danger" />;
    case "skipped":
      return <Minus size={14} className="text-fg-subtle" />;
    default:
      return (
        <span
          className="size-3.5 rounded-full border border-fg-subtle/45"
          aria-hidden="true"
        />
      );
  }
}

function currentAttentionStep(steps: AgentPlanStep[]): AgentPlanStep | undefined {
  return (
    steps.find((step) => step.state === "running") ??
    steps.find((step) => step.state === "verifying") ??
    steps.find((step) => step.state === "waiting") ??
    steps.find((step) => step.state === "failed") ??
    steps.find((step) => step.state !== "done" && step.state !== "skipped")
  );
}

export interface ComposerDockTrayProps {
  /** 当前对话 ID：切对话只更新数据与计数，不因队列/计划变化抢切用户已选页签。 */
  workspaceId?: string | null;
  /** 仅在前台对话由用户主动入队时递增，用于区分前台入队与后台入队。 */
  foregroundEnqueueNonce?: number;
  /** 当前对话的最近一版执行计划（任务列表）。 */
  planCard: { taskId: string; plan: AgentPlan } | null;
  planTaskStatus?: TaskStatus;
  planOperations?: readonly import("./deploy-plan").DeployStep[];
  onFocusStep?: (taskId: string, planStepId: string) => void;
  /** 当前对话的排队消息。 */
  queueItems: QueuedSend[];
  running?: boolean;
  waitingLabel?: string | null;
  onMoveUp: (id: string) => void;
  onEdit: (item: QueuedSend) => void;
  /** 原地编辑队列消息正文（保留队列位置与附件快照）；不传时回退到 onEdit。 */
  onInlineEdit?: (id: string, text: string) => void;
  onDrop: (id: string) => void;
  onRetry: (id: string) => void;
  onSteerNow?: (item: QueuedSend) => void;
  /** 当前对话涉及的变更文件数量；大于 0 时展示「变更文件 N」快捷标签。 */
  changedFilesCount?: number;
  /** 变更文件明细；传入后点击「变更文件」在托盘内直接展开列表预览，点击单项直达右侧 Diff。 */
  changedFiles?: DockChangedFile[];
  onSelectChangedFile?: (taskId: string, changeId: string) => void;
  onOpenChangesPane?: () => void;
}

/**
 * 输入框上方统一停靠托盘（Antigravity 风格）：
 * - 上方为可折叠的内容区（任务列表 checklist / 队列消息列表）；
 * - 下方为胶囊 Tab 栏：`任务列表 done/total`、`队列消息 N`、`变更文件 N`；
 * - 优先级：队列消息 > 任务列表。发送新队列消息时自动切到「队列消息」并展开；
 *   队列清空后自动回到「任务列表」（若有）。
 */
export function ComposerDockTray({
  workspaceId,
  foregroundEnqueueNonce,
  planCard,
  planTaskStatus,
  planOperations = [],
  onFocusStep,
  queueItems,
  running = false,
  waitingLabel,
  onMoveUp,
  onEdit,
  onInlineEdit,
  onDrop,
  onRetry,
  onSteerNow,
  changedFilesCount = 0,
  changedFiles,
  onSelectChangedFile,
  onOpenChangesPane,
}: ComposerDockTrayProps) {
  const { t } = useTranslation();
  const activeSteps = useMemo(
    () => (planCard ? planCard.plan.steps.filter((step) => !step.superseded) : []),
    [planCard],
  );
  const historySteps = useMemo(
    () => (planCard ? planCard.plan.steps.filter((step) => step.superseded) : []),
    [planCard],
  );

  const hasPlan = Boolean(planCard && activeSteps.length > 0);
  const hasQueue = queueItems.length > 0;
  const resolvedChangedFiles = changedFiles ?? [];
  const effectiveChangesCount =
    resolvedChangedFiles.length > 0 ? resolvedChangedFiles.length : changedFilesCount;
  const canExpandChanges = resolvedChangedFiles.length > 0;
  const hasChanges =
    effectiveChangesCount > 0 && Boolean(canExpandChanges || onOpenChangesPane);
  const planTaskId = planCard?.taskId ?? "";

  const defaultPlanExpanded = (taskId: string) => {
    const known = taskId ? savedPlanCollapsed(taskId) : undefined;
    if (known !== undefined) return !known;
    return Boolean(planTaskStatus && !isTerminal(planTaskStatus));
  };

  const [activeTab, setActiveTab] = useState<ComposerDockTab>(() =>
    hasQueue ? "queue" : "plan",
  );
  const [expanded, setExpanded] = useState<boolean>(() => {
    if (hasQueue) return true;
    if (hasPlan) return defaultPlanExpanded(planTaskId);
    return false;
  });
  const [editingQueueId, setEditingQueueId] = useState<string | null>(null);
  const [editingQueueDraft, setEditingQueueDraft] = useState("");
  const [notesOpen, setNotesOpen] = useState(false);
  const queueInputRef = useRef<HTMLInputElement>(null);
  const notesWrapRef = useRef<HTMLDivElement>(null);
  /** 任务列表 / 队列列表内部滚动容器：步骤推进或新消息入队时自动跟进，且不干扰外层聊天滚动。 */
  const planListRef = useRef<HTMLUListElement>(null);
  const queueListRef = useRef<HTMLUListElement>(null);
  /** 用户手动滚动任务列表查看历史步骤后暂停自动跟进；切换任务 / 重新展开时恢复。 */
  const planUserScrolledRef = useRef(false);

  const prevWorkspaceIdRef = useRef(workspaceId);
  const prevForegroundEnqueueNonceRef = useRef(foregroundEnqueueNonce);
  const prevQueueCountRef = useRef(queueItems.length);
  const prevPlanTaskIdRef = useRef(planTaskId);
  /** 用户是否已手动选定过页签：非前台入队（后台入队 / 新计划 / 切对话）不抢占用户当前选择。 */
  const userSelectedTabRef = useRef<ComposerDockTab | null>(null);

  // 正在行内编辑的队列项如果已被自动派发或删除，自动退出编辑态。
  useEffect(() => {
    if (!editingQueueId) return;
    if (!queueItems.some((item) => item.id === editingQueueId)) {
      setEditingQueueId(null);
      setEditingQueueDraft("");
    }
  }, [editingQueueId, queueItems]);

  useEffect(() => {
    if (!editingQueueId) return;
    const input = queueInputRef.current;
    if (!input) return;
    input.focus();
    input.select();
  }, [editingQueueId]);

  // 统一协调页签切换与回退：
  // 1) 切对话只同步引用并校验当前页签是否仍可用，不抢切用户已选页签；
  // 2) 仅当前台明确入队（foregroundEnqueueNonce 递增；或未传该 prop 时同对话队列增长）才切到「队列消息」并展开；
  // 3) 后台入队、新计划到达只更新数据与计数；仅当当前页签不可用时才回退到可用项。
  useEffect(() => {
    const workspaceChanged = prevWorkspaceIdRef.current !== workspaceId;
    const prevQueue = prevQueueCountRef.current;
    const prevPlan = prevPlanTaskIdRef.current;
    const prevNonce = prevForegroundEnqueueNonceRef.current;

    prevWorkspaceIdRef.current = workspaceId;
    prevQueueCountRef.current = queueItems.length;
    prevPlanTaskIdRef.current = planTaskId;
    prevForegroundEnqueueNonceRef.current = foregroundEnqueueNonce;

    const tabAvailable = (tab: ComposerDockTab) =>
      tab === "queue" ? hasQueue : tab === "plan" ? hasPlan : canExpandChanges;

    const fallbackToAvailable = () => {
      if (hasQueue) {
        setActiveTab("queue");
        setExpanded(true);
      } else if (hasPlan) {
        setActiveTab("plan");
        setExpanded(defaultPlanExpanded(planTaskId));
      } else if (canExpandChanges) {
        setActiveTab("changes");
        setExpanded(true);
      } else {
        setExpanded(false);
      }
    };

    if (workspaceChanged) {
      setNotesOpen(false);
      if (foregroundEnqueueNonce !== undefined && foregroundEnqueueNonce !== prevNonce && hasQueue) {
        setActiveTab("queue");
        setExpanded(true);
        return;
      }
      if (!tabAvailable(activeTab)) {
        fallbackToAvailable();
      }
      return;
    }

    const explicitForegroundEnqueue =
      foregroundEnqueueNonce !== undefined
        ? foregroundEnqueueNonce !== prevNonce && hasQueue
        : queueItems.length > prevQueue;

    if (explicitForegroundEnqueue) {
      setActiveTab("queue");
      setExpanded(true);
      return;
    }

    if (prevPlan !== planTaskId) {
      setNotesOpen(false);
      if (!tabAvailable(activeTab)) {
        fallbackToAvailable();
      } else if (
        hasPlan &&
        activeTab === "plan" &&
        userSelectedTabRef.current === null
      ) {
        setExpanded(defaultPlanExpanded(planTaskId));
      }
      return;
    }

    if (!tabAvailable(activeTab)) {
      fallbackToAvailable();
    }
  }, [
    workspaceId,
    foregroundEnqueueNonce,
    queueItems.length,
    planTaskId,
    planTaskStatus,
    hasPlan,
    hasQueue,
    canExpandChanges,
    activeTab,
  ]);

  // 点击外部或按 Esc 收起计划说明浮层。
  useEffect(() => {
    if (!notesOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (notesWrapRef.current && !notesWrapRef.current.contains(event.target as Node)) {
        setNotesOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setNotesOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [notesOpen]);

  // Automatic expansion follows this plan's own status until the user chooses.
  useEffect(() => {
    if (!hasPlan || hasQueue || activeTab !== "plan" || savedPlanCollapsed(planTaskId) !== undefined) return;
    setExpanded(defaultPlanExpanded(planTaskId));
  }, [planTaskId, planTaskStatus, hasPlan, hasQueue, activeTab]);

  const prevQueueLenForScrollRef = useRef(queueItems.length);
  const activeStepId = currentAttentionStep(activeSteps)?.id ?? null;

  // 切换任务或重新展开任务列表时恢复自动跟随当前执行步骤。
  useEffect(() => {
    planUserScrolledRef.current = false;
  }, [planTaskId, expanded, activeTab]);

  // 任务面板内部自动跟进当前执行步骤：只调整 ul 自身 scrollTop，不触发外层聊天容器滚动。
  useEffect(() => {
    if (!expanded || !hasPlan || !activeStepId || planUserScrolledRef.current) return;
    const list = planListRef.current;
    if (!list || list.scrollHeight <= list.clientHeight + 1) return;
    const item = Array.from(list.children).find(
      (child): child is HTMLElement =>
        child instanceof HTMLElement && child.dataset.stepId === activeStepId,
    );
    if (!item) return;
    const listRect = list.getBoundingClientRect();
    const itemRect = item.getBoundingClientRect();
    const relativeTop = itemRect.top - listRect.top + list.scrollTop;
    const relativeBottom = relativeTop + itemRect.height;
    const padding = 8;
    if (relativeTop < list.scrollTop + padding) {
      list.scrollTop = Math.max(0, relativeTop - padding);
    } else if (relativeBottom > list.scrollTop + list.clientHeight - padding) {
      list.scrollTop = Math.min(
        list.scrollHeight - list.clientHeight,
        relativeBottom - list.clientHeight + padding,
      );
    }
  }, [activeStepId, activeSteps.length, expanded, hasPlan, activeTab]);

  // 队列新增消息时自动滚到列表底部，让用户直接看到刚入队的那一条。
  useEffect(() => {
    const prev = prevQueueLenForScrollRef.current;
    prevQueueLenForScrollRef.current = queueItems.length;
    if (queueItems.length > prev && expanded) {
      const list = queueListRef.current;
      if (list) list.scrollTop = list.scrollHeight;
    }
  }, [queueItems.length, expanded]);

  if (!hasPlan && !hasQueue && !hasChanges) return null;

  const effectiveTab: ComposerDockTab | null =
    activeTab === "queue" && hasQueue
      ? "queue"
      : activeTab === "changes" && canExpandChanges
        ? "changes"
        : activeTab === "plan" && hasPlan
          ? "plan"
          : hasQueue
            ? "queue"
            : hasPlan
              ? "plan"
              : canExpandChanges
                ? "changes"
                : null;

  const showBody = expanded && effectiveTab !== null;

  // A plan stage may need multiple tool batches. Only count actual parent
  // operations here. Child investigations are separate, not extra commands.
  const operationCounts = new Map<string, number>();
  let childCount = 0;
  for (const step of planOperations) {
    if (step.category === "internal" || step.category === "denied" || step.sourceTool === "parallel_readonly_agents") continue;
    if (step.sourceTool === "child_agent") { childCount++; continue; }
    if (!step.planStepId || !["running", "success", "failed"].includes(step.state)) continue;
    operationCounts.set(step.planStepId, (operationCounts.get(step.planStepId) ?? 0) + 1);
  }
  const operationCount = [...operationCounts.values()].reduce((sum, n) => sum + n, 0);
  const doneCount = activeSteps.filter((step) => step.state === "done").length;
  const totalCount = activeSteps.length;
  const skippedCount = activeSteps.filter((step) => step.state === "skipped").length;
  const taskEnded = planTaskStatus ? isTerminal(planTaskStatus) : true;
  const attentionStep = currentAttentionStep(activeSteps);
  const planStatusNote =
    hasPlan && taskEnded && attentionStep
      ? planTaskStatus
        ? t("任务已结束，部分步骤状态待核对")
        : t("任务状态待核对")
      : hasPlan && taskEnded && !attentionStep && skippedCount > 0
        ? t("已结束，{{count}} 步未执行", { count: skippedCount })
        : null;
  const planPrerequisites = hasPlan && planCard ? planCard.plan.prerequisites : [];
  const planNoteCount = (planStatusNote ? 1 : 0) + planPrerequisites.length;
  const hasPlanNotes = planNoteCount > 0;
  const needsCheckAttention = Boolean(hasPlan && taskEnded && attentionStep);
  const queueHasError = queueItems.some((item) => Boolean(item.error));
  const cleanWaiting = waitingLabel?.trim() || "";
  const queueStatusText = queueHasError
    ? t("有消息发送失败，请重试")
    : running
      ? cleanWaiting
        ? t("已排队，任务「{{task}}」结束后自动发送", { task: cleanWaiting })
        : t("已排队，当前任务结束后自动发送")
      : t("已排队，等待按顺序发送");

  const handlePlanTabClick = () => {
    if (!hasPlan) return;
    userSelectedTabRef.current = "plan";
    if (effectiveTab === "plan") {
      const next = !expanded;
      setExpanded(next);
      if (planTaskId) savePlanCollapsed(planTaskId, !next);
    } else {
      setActiveTab("plan");
      setExpanded(true);
      if (planTaskId) savePlanCollapsed(planTaskId, false);
    }
  };

  const handleQueueTabClick = () => {
    if (!hasQueue) return;
    userSelectedTabRef.current = "queue";
    if (effectiveTab === "queue") {
      setExpanded((prev) => !prev);
    } else {
      setActiveTab("queue");
      setExpanded(true);
    }
  };

  const handleChangesTabClick = () => {
    if (!hasChanges) return;
    if (!canExpandChanges) {
      onOpenChangesPane?.();
      return;
    }
    userSelectedTabRef.current = "changes";
    if (effectiveTab === "changes") {
      setExpanded((prev) => !prev);
    } else {
      setActiveTab("changes");
      setExpanded(true);
    }
  };

  const startInlineEdit = (item: QueuedSend) => {
    if (!onInlineEdit) {
      onEdit(item);
      return;
    }
    setEditingQueueId(item.id);
    setEditingQueueDraft(item.text);
  };

  const cancelInlineEdit = () => {
    setEditingQueueId(null);
    setEditingQueueDraft("");
  };

  const commitInlineEdit = () => {
    if (!editingQueueId || !onInlineEdit) {
      cancelInlineEdit();
      return;
    }
    const next = editingQueueDraft.trim();
    const id = editingQueueId;
    setEditingQueueId(null);
    setEditingQueueDraft("");
    if (next) onInlineEdit(id, next);
  };

  return (
    <div ref={notesWrapRef} className="extreme-core-send-queue relative w-full shrink-0">
      {notesOpen && hasPlanNotes && (
        <div
          role="dialog"
          aria-label={t("任务说明")}
          data-testid="dock-plan-notes-popover"
          className="absolute bottom-full right-0 z-30 mb-1.5 w-[min(380px,calc(100%-8px))] rounded-xl border border-line/60 bg-surface-1/95 p-3 shadow-lg backdrop-blur-md"
        >
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="flex items-center gap-1.5 text-11 font-medium text-fg">
              <Info size={13} className="shrink-0 text-fg-muted" />
              <span>{t("任务说明")}</span>
            </span>
            <button
              type="button"
              aria-label={t("关闭")}
              onClick={() => setNotesOpen(false)}
              className="grid size-5 cursor-pointer place-items-center rounded-md text-fg-subtle transition-colors hover:bg-fg/[0.06] hover:text-fg"
            >
              <X size={12} />
            </button>
          </div>
          <div className="space-y-1.5 text-11 leading-5 text-fg-muted select-text">
            {planStatusNote && (
              <p className="flex items-start gap-2 rounded-lg bg-fg/[0.04] px-2.5 py-1.5 text-fg/85">
                {needsCheckAttention && (
                  <span className="mt-1.5 size-1.5 shrink-0 rounded-full bg-warning" aria-hidden="true" />
                )}
                <span className="min-w-0 flex-1 break-words">{planStatusNote}</span>
              </p>
            )}
            {planPrerequisites.length > 0 && (
              <ul className="space-y-1 pl-1">
                {planPrerequisites.map((note) => (
                  <li key={note} className="flex items-start gap-2 break-words">
                    <span className="mt-2 size-1 shrink-0 rounded-full bg-fg-subtle/70" aria-hidden="true" />
                    <span className="min-w-0 flex-1">{note}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>
      )}
      <div
        className="extreme-core-queue-tray overflow-hidden rounded-xl border border-line/55 bg-surface-1/95 backdrop-blur-md"
        data-testid="composer-dock-tray"
        data-active-tab={effectiveTab ?? "none"}
      >
        {showBody && effectiveTab === "plan" && planCard && (
          <div
            className="border-b border-line/45"
            role="region"
            aria-label={t("任务列表")}
            data-testid="dock-plan-body"
          >
            <ul
              ref={planListRef}
              onWheel={() => {
                planUserScrolledRef.current = true;
              }}
              onTouchMove={() => {
                planUserScrolledRef.current = true;
              }}
              className="max-h-[216px] space-y-0.5 overflow-y-auto px-2.5 py-2"
            >
              {activeSteps.map((step) => {
                const isRunning =
                  !taskEnded && (step.state === "running" || step.state === "verifying");
                const isCurrent = attentionStep?.id === step.id && isRunning;
                const label = step.title || step.action || step.id;
                const status = taskEnded && step.state === "running" ? "verifying" : step.state;
                return (
                  <li key={step.id} data-step-id={step.id}>
                    <button
                      type="button"
                      aria-current={isCurrent ? "step" : undefined}
                      onClick={() => onFocusStep?.(planCard.taskId, step.id)}
                      title={step.action && step.action !== label ? `${label} — ${step.action}` : label}
                      className="flex w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left transition-colors duration-100 hover:bg-fg/[0.045] focus-visible:outline-2 focus-visible:outline-accent"
                    >
                      <span className="grid size-4 shrink-0 place-items-center">
                        <StepStatusIcon step={step} taskEnded={taskEnded} />
                      </span>
                      <span
                        className={cn(
                          "min-w-0 flex-1 truncate text-[13px] leading-5",
                          isRunning
                            ? "font-medium text-fg"
                            : step.state === "done"
                              ? "text-fg-muted"
                              : step.state === "failed"
                                ? "text-danger"
                                : step.state === "skipped"
                                  ? "text-fg-subtle line-through"
                                  : "text-fg/85",
                        )}
                      >
                        {label}
                      </span>
                      {operationCounts.has(step.id) && (
                        <span className="shrink-0 text-11 text-fg-subtle">{t("{{n}} 次调用", { n: operationCounts.get(step.id) })}</span>
                      )}
                      <span className="shrink-0 text-11 text-fg-subtle">{planStageLabel(status, t)}</span>
                    </button>
                  </li>
                );
              })}

              {historySteps.map((step) => {
                const label = step.title || step.action || step.id;
                return (
                  <li key={`hist-${step.id}`}>
                    <button
                      type="button"
                      onClick={() => onFocusStep?.(planCard.taskId, step.id)}
                      className="flex w-full items-center gap-2.5 rounded-lg px-2 py-1 text-left text-fg-subtle transition-colors duration-100 hover:bg-fg/[0.035]"
                    >
                      <span className="grid size-4 shrink-0 place-items-center">
                        <Minus size={12} className="text-fg-subtle" />
                      </span>
                      <span className="min-w-0 flex-1 truncate text-12 leading-4">
                        {t("历史 · {{title}}", { title: label })}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        )}

        {showBody && effectiveTab === "queue" && (
          <div
            className="border-b border-line/45"
            role="region"
            aria-label={t("队列消息")}
            data-testid="send-queue-panel"
          >
            <div className="flex items-center gap-2 px-4 pt-2.5 pb-1">
              <span
                className={cn(
                  "min-w-0 flex-1 truncate text-11",
                  queueHasError ? "text-danger" : "text-fg-subtle",
                )}
                title={queueStatusText}
                role="status"
              >
                {queueStatusText}
              </span>
            </div>
            <ul
              ref={queueListRef}
              className="max-h-[200px] space-y-0.5 overflow-y-auto px-2 pb-2 pt-0.5"
            >
              {queueItems.map((item, index) => {
                const isEditing = editingQueueId === item.id;
                return (
                  <li
                    key={item.id}
                    data-queue-id={item.id}
                    className={cn(
                      "group/qitem flex min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 transition-colors",
                      item.error ? "bg-danger/[0.06] hover:bg-danger/10" : "hover:bg-fg/[0.035]",
                    )}
                  >
                    {isEditing ? (
                      <>
                        <input
                          ref={queueInputRef}
                          type="text"
                          value={editingQueueDraft}
                          aria-label={t("编辑排队消息")}
                          data-testid={`queue-inline-input-${item.id}`}
                          onChange={(event) => setEditingQueueDraft(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                            if (event.key === "Enter") {
                              event.preventDefault();
                              commitInlineEdit();
                            } else if (event.key === "Escape") {
                              event.preventDefault();
                              cancelInlineEdit();
                            }
                          }}
                          className="h-7 min-w-0 flex-1 rounded-md border border-accent/60 bg-surface-2 px-2 text-[13px] text-fg outline-none focus:border-accent"
                        />
                        <div className="flex shrink-0 items-center gap-0.5">
                          <ExtremeIconButton
                            label={t("保存")}
                            icon={Check}
                            iconSize={13}
                            className="size-7 text-success"
                            onClick={commitInlineEdit}
                          />
                          <ExtremeIconButton
                            label={t("取消")}
                            icon={X}
                            iconSize={13}
                            className="size-7"
                            onClick={cancelInlineEdit}
                          />
                        </div>
                      </>
                    ) : (
                      <>
                        <span
                          className="min-w-0 flex-1"
                          onDoubleClick={() => {
                            if (onInlineEdit) startInlineEdit(item);
                          }}
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span
                              className="min-w-0 truncate text-[13px] leading-5 text-fg"
                              title={queuePreview(item)}
                            >
                              {queuePreview(item)}
                            </span>
                            {item.attachments.length > 0 && (
                              <span className="shrink-0 rounded-full border border-line/60 bg-surface-2 px-2 py-0.5 text-10 leading-none text-fg-muted">
                                {t("{{n}} 个附件", { n: item.attachments.length })}
                              </span>
                            )}
                          </span>
                          {item.error && (
                            <span className="mt-0.5 block truncate text-11 text-danger" title={item.error}>
                              {item.error}
                            </span>
                          )}
                        </span>

                        <div className="flex shrink-0 items-center gap-0.5">
                          {item.error && (
                            <button
                              type="button"
                              className="mr-1 rounded-full bg-accent/12 px-2.5 py-0.5 text-11 font-medium text-accent transition-colors hover:bg-accent/20"
                              onClick={() => onRetry(item.id)}
                            >
                              {t("Retry")}
                            </button>
                          )}
                          {queueItems.length > 1 && index > 0 && (
                            <ExtremeIconButton
                              label={t("Move up")}
                              icon={ArrowUp}
                              iconSize={13}
                              className="size-7 opacity-0 transition-opacity group-hover/qitem:opacity-100 group-focus-within/qitem:opacity-100"
                              onClick={() => onMoveUp(item.id)}
                            />
                          )}
                          {running && !item.error && item.attachments.length === 0 && onSteerNow && (
                            /* 队列项右侧的唯一"发送"入口：点了才把这条补充给正在跑的任务。 */
                            <button
                              type="button"
                              aria-label={t("立即补充给当前任务")}
                              title={t("立即补充给当前任务")}
                              className="shrink-0 rounded-full px-2 py-0.5 text-11 font-medium text-fg-muted transition-colors hover:bg-fg/[0.08] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
                              onClick={() => onSteerNow(item)}
                            >
                              {t("补充并发送")}
                            </button>
                          )}
                          <ExtremeIconButton
                            label={t("Edit")}
                            icon={Pencil}
                            iconSize={13}
                            className="size-7"
                            onClick={() => startInlineEdit(item)}
                          />
                          <ExtremeIconButton
                            label={t("Delete")}
                            icon={Trash2}
                            iconSize={13}
                            className="size-7"
                            danger
                            onClick={() => onDrop(item.id)}
                          />
                        </div>
                      </>
                    )}
                  </li>
                );
              })}
            </ul>
          </div>
        )}

        {showBody && effectiveTab === "changes" && canExpandChanges && (
          <div
            className="border-b border-line/45"
            role="region"
            aria-label={t("变更文件")}
            data-testid="dock-changes-body"
          >
            <div className="flex items-center justify-between gap-2 px-4 pt-2 pb-1">
              <span className="text-11 text-fg-subtle">
                {t("点击文件直达右侧 Diff")}
              </span>
              {onOpenChangesPane && (
                <button
                  type="button"
                  data-testid="dock-changes-open-all"
                  onClick={() => onOpenChangesPane()}
                  className="inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-0.5 text-11 font-medium text-accent transition-colors hover:bg-accent/10"
                >
                  <span>{t("打开全部 Diff")}</span>
                  <ExternalLink size={11} />
                </button>
              )}
            </div>
            <ul className="max-h-[200px] space-y-0.5 overflow-y-auto px-2 pb-2 pt-0.5">
              {resolvedChangedFiles.map((file) => {
                const { name, dir } = splitChangedPath(file.path);
                const pending = file.status === "proposed";
                return (
                  <li key={file.id}>
                    <button
                      type="button"
                      data-testid={`dock-change-item-${file.id}`}
                      onClick={() => {
                        if (onSelectChangedFile) {
                          onSelectChangedFile(file.taskId, file.id);
                        } else {
                          onOpenChangesPane?.();
                        }
                      }}
                      title={file.path}
                      className="flex w-full cursor-pointer items-center gap-2 rounded-lg px-2 py-1.5 text-left transition-colors duration-100 hover:bg-fg/[0.045] focus-visible:outline-2 focus-visible:outline-accent"
                    >
                      <FileKindIcon name={name} size={13} className="shrink-0 text-fg-muted" />
                      <span className="min-w-0 flex-1 truncate text-[13px] leading-5 text-fg">
                        {name}
                        {dir && (
                          <span className="ml-2 text-11 font-normal text-fg-subtle">{dir}</span>
                        )}
                      </span>
                      {pending && (
                        <span className="shrink-0 rounded-full bg-warning/12 px-1.5 py-0.5 text-10 leading-none text-warning">
                          {t("待确认")}
                        </span>
                      )}
                      {file.created && !pending && (
                        <span className="shrink-0 rounded-full bg-success/12 px-1.5 py-0.5 text-10 leading-none text-success">
                          {t("新增")}
                        </span>
                      )}
                      {(file.additions > 0 || file.deletions > 0) && (
                        <span className="flex shrink-0 items-center gap-1 font-mono text-11 tabular-nums">
                          {file.additions > 0 && (
                            <span className="text-success">+{file.additions}</span>
                          )}
                          {file.deletions > 0 && (
                            <span className="text-danger">-{file.deletions}</span>
                          )}
                        </span>
                      )}
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        )}

        {/* 底部胶囊切换栏（对齐 Antigravity：任务列表 / 队列消息 / 变更文件） */}
        <div className="flex flex-wrap items-center gap-1.5 px-2.5 py-1.5">
          {hasPlan && (
            <button
              type="button"
              data-testid="dock-tab-plan"
              title={t("计划进度按阶段统计，实际工具调用次数按需增加。")}
              aria-expanded={showBody && effectiveTab === "plan"}
              onClick={handlePlanTabClick}
              className={cn(
                "inline-flex cursor-pointer items-center gap-1.5 rounded-full px-2.5 py-1 text-12 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-accent",
                showBody && effectiveTab === "plan"
                  ? "bg-surface-2/95 font-medium text-fg"
                  : "text-fg-muted hover:bg-fg/[0.05] hover:text-fg",
              )}
            >
              <ChevronDown
                size={13}
                className={cn(
                  "shrink-0 transition-transform duration-150",
                  !(showBody && effectiveTab === "plan") && "rotate-180",
                )}
              />
              <span>{t("计划步骤")}</span>
              <span className="tabular-nums text-fg-subtle">
                {doneCount}/{totalCount}
              </span>
              {(operationCount > 0 || childCount > 0) && (
                <span className="max-w-[34cqi] truncate text-11 tabular-nums text-fg-subtle">
                  {[operationCount ? t("{{n}} 次调用", { n: operationCount }) : "",
                    childCount ? t("{{n}} 个子任务", { n: childCount }) : ""].filter(Boolean).join(" · ")}
                </span>
              )}
            </button>
          )}

          {hasQueue && (
            <button
              type="button"
              data-testid="dock-tab-queue"
              aria-expanded={showBody && effectiveTab === "queue"}
              onClick={handleQueueTabClick}
              className={cn(
                "inline-flex cursor-pointer items-center gap-1.5 rounded-full px-2.5 py-1 text-12 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-accent",
                showBody && effectiveTab === "queue"
                  ? "bg-surface-2/95 font-medium text-fg"
                  : "text-fg-muted hover:bg-fg/[0.05] hover:text-fg",
              )}
            >
              <ChevronDown
                size={13}
                className={cn(
                  "shrink-0 transition-transform duration-150",
                  !(showBody && effectiveTab === "queue") && "rotate-180",
                )}
              />
              <span>{t("队列消息")}</span>
              <span
                className={cn(
                  "tabular-nums",
                  queueHasError ? "font-medium text-danger" : "text-fg-subtle",
                )}
              >
                {queueItems.length}
              </span>
            </button>
          )}

          {hasChanges && (
            <button
              type="button"
              data-testid="dock-tab-changes"
              aria-expanded={canExpandChanges ? showBody && effectiveTab === "changes" : undefined}
              onClick={handleChangesTabClick}
              className={cn(
                "inline-flex cursor-pointer items-center gap-1.5 rounded-full px-2.5 py-1 text-12 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-accent",
                canExpandChanges && showBody && effectiveTab === "changes"
                  ? "bg-surface-2/95 font-medium text-fg"
                  : "text-fg-muted hover:bg-fg/[0.05] hover:text-fg",
              )}
            >
              {canExpandChanges ? (
                <ChevronDown
                  size={13}
                  className={cn(
                    "shrink-0 transition-transform duration-150",
                    !(showBody && effectiveTab === "changes") && "rotate-180",
                  )}
                />
              ) : (
                <FileDiff size={13} className="shrink-0" />
              )}
              <span>{t("变更文件")}</span>
              <span className="tabular-nums text-fg-subtle">{effectiveChangesCount}</span>
            </button>
          )}

          {(hasPlanNotes || (hasPlan && planCard && planCard.plan.revision > 1 && effectiveTab === "plan")) && (
            <div className="ml-auto flex items-center gap-1.5">
              {hasPlan && planCard && planCard.plan.revision > 1 && effectiveTab === "plan" && (
                <span className="pr-0.5 text-10 text-fg-subtle">
                  {t("第 {{n}} 版", { n: planCard.plan.revision })}
                </span>
              )}
              {hasPlanNotes && (
                <Tooltip
                  side="top"
                  delay={260}
                  label={
                    notesOpen ? "" : (
                      <span className="flex max-w-[300px] flex-col gap-1">
                        {planStatusNote && <span className="text-11 font-medium text-fg">{planStatusNote}</span>}
                        {planPrerequisites.map((note) => (
                          <span key={note} className="text-11 leading-4 text-fg-muted">
                            · {note}
                          </span>
                        ))}
                      </span>
                    )
                  }
                >
                  <button
                    type="button"
                    data-testid="dock-plan-notes-trigger"
                    aria-expanded={notesOpen}
                    aria-haspopup="dialog"
                    onClick={() => setNotesOpen((prev) => !prev)}
                    className={cn(
                      "inline-flex cursor-pointer items-center gap-1 rounded-full px-2 py-1 text-11 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-accent",
                      notesOpen
                        ? "bg-fg/[0.085] font-medium text-fg"
                        : "text-fg-subtle hover:bg-fg/[0.055] hover:text-fg",
                    )}
                  >
                    <Info size={12} className="shrink-0" />
                    <span>{t("计划说明")}</span>
                    {planNoteCount > 1 && (
                      <span className="tabular-nums opacity-75">{planNoteCount}</span>
                    )}
                    {needsCheckAttention && (
                      <span className="size-1.5 shrink-0 rounded-full bg-warning" aria-hidden="true" />
                    )}
                  </button>
                </Tooltip>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
