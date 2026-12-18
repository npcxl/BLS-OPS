import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { ChildRunDetail, type RetryChild } from "./ChildRunDetail";
import { useTranslation } from "react-i18next";
import {
  ArrowDown,
  Bot,
  Boxes,
  Check,
  ChevronRight,
  Copy,
  CornerDownLeft,
  FileDiff,
  FileText,
  Folder,
  Loader2,
  Minus,
  Plug,
  Terminal,
  TriangleAlert,
  XCircle,
} from "@/components/icons";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { cn } from "@/lib/cn";
import { ExtremeIconButton } from "../ExtremeIconButton";
import type { DeployStep } from "../deploy-plan";
import { durationText } from "../format-time";
import { useStepTitle } from "../step-title-i18n";
import { deployStepOutcome, partialChild } from "../step-state";
import type { TaskCardModel } from "../task-view";
import { useChatScroll } from "../use-chat-scroll";
import {
  buildOutputTree,
  classifyOutputStep,
  describeFailureLayer,
  formatStepCopyText,
  isShellCommandStep,
  type OutputRecordKind,
} from "./command-output-model";

export interface CommandOutputTarget {
  workspaceId: string;
  taskId: string;
  stepId?: string;
  nonce: number;
}

function RecordStatusIcon({ step }: { step: DeployStep }) {
  const internal = step.category === "internal";
  const denied = step.category === "denied";
  if (step.stale) return <TriangleAlert size={12} className="shrink-0 text-warning" />;
  if (step.state === "running") {
    return <Loader2 size={12} className="shrink-0 text-accent motion-safe:animate-spin" />;
  }
  if (step.state === "waiting") {
    return <TriangleAlert size={12} className="shrink-0 text-warning" />;
  }
  if (internal || denied || step.state === "skipped") {
    return <Minus size={12} className="shrink-0 text-fg-subtle" />;
  }
  if (step.state === "failed") {
    return <XCircle size={12} className="shrink-0 text-danger" />;
  }
  if (step.state === "success") {
    return <Check size={12} className="shrink-0 text-success" />;
  }
  return <span className="size-1.5 shrink-0 rounded-full bg-fg-subtle/50" aria-hidden="true" />;
}

function RecordKindIcon({ kind, tool }: { kind: OutputRecordKind; tool?: string }) {
  if (kind === "parallel-group") return <Boxes size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (kind === "child-agent") return <Bot size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (kind === "mcp") return <Plug size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (kind === "shell") return <Terminal size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (tool === "read_file") return <FileText size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (tool === "list_dir") return <Folder size={12} className="shrink-0 text-fg-subtle" aria-hidden="true" />;
  if (tool === "write_file") return <FileDiff size={12} className="shrink-0 text-accent" aria-hidden="true" />;
  return null;
}

function hasTextSelectionInside(container: HTMLElement | null): boolean {
  if (!container || typeof window === "undefined") return false;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed) return false;
  return Boolean(
    (sel.anchorNode && container.contains(sel.anchorNode)) ||
      (sel.focusNode && container.contains(sel.focusNode)),
  );
}

interface OutputRecordRowProps {
  step: DeployStep;
  taskId?: string;
  childrenSteps?: DeployStep[];
  selectedStepId: string | null;
  expandedIds: Record<string, boolean>;
  flashedStepId: string | null;
  indented?: boolean;
  reserveCopyCorner?: boolean;
  onToggle: (stepId: string) => void;
  onRetryChild?: RetryChild;
  onLocateInChat?: (taskId: string, stepId: string) => void;
}

function OutputRecordRow({
  step,
  taskId,
  childrenSteps = [],
  selectedStepId,
  expandedIds,
  flashedStepId,
  indented = false,
  reserveCopyCorner = false,
  onToggle,
  onRetryChild,
  onLocateInChat,
}: OutputRecordRowProps) {
  const { t } = useTranslation();
  const localize = useStepTitle();
  const detailRef = useRef<HTMLDivElement | null>(null);

  const kind = classifyOutputStep(step);
  const isGroup = kind === "parallel-group" && childrenSteps.length > 0;
  const isShell = isShellCommandStep(step);
  const isExpanded = Boolean(expandedIds[step.id]);
  const isSelected = selectedStepId === step.id;
  const isFlashed = flashedStepId === step.id;

  const title = localize(step.title || step.command || t("工具调用"));
  const failureLayer = describeFailureLayer(step, t);
  const internal = step.category === "internal";
  const denied = step.category === "denied";
  const realFailed = step.state === "failed" && !internal && !denied;
  const duration =
    step.state !== "running" && step.state !== "waiting" && step.elapsedMs
      ? durationText(step.elapsedMs, t)
      : "";

  // 进度只算真正成功过的子任务：被拦下 / 未执行不能算完成。
  const groupDoneCount = isGroup
    ? childrenSteps.filter((child) => child.state === "success" && !child.stale).length
    : 0;
  const partialCount = childrenSteps.filter(partialChild).length;
  const groupFailedCount = isGroup
    ? childrenSteps.filter(
        (child) =>
          child.state === "failed" && !partialChild(child) &&
          child.category !== "denied" &&
          child.category !== "internal",
      ).length
    : 0;

  const statusBadge = partialChild(step) ? t("部分结果") : isGroup
    ? partialCount > 0
      ? [t("{{count}} 项成功", { count: groupDoneCount }), t("{{count}} 项有部分结果", { count: partialCount }),
        groupFailedCount ? t("{{n}} 项失败", { n: groupFailedCount }) : ""].filter(Boolean).join(" · ")
      : groupFailedCount > 0
      ? t("{{done}}/{{total}} · {{failed}} 失败", {
          done: groupDoneCount,
          total: childrenSteps.length,
          failed: groupFailedCount,
        })
      : `${groupDoneCount}/${childrenSteps.length}`
    : step.stale
      ? t("待核实")
      : internal || denied
        ? t("未执行")
        : step.state === "running"
          ? t("执行中")
          : step.state === "waiting"
            ? t("待确认")
            : realFailed
              ? kind === "child-agent"
                ? t("子任务失败")
                : t("失败")
              : step.state === "skipped"
                ? // 没有证据说明命令是否发出：不能只写「已跳过」。
                  deployStepOutcome(step, { ended: true }) === "unexecuted"
                  ? t("未执行")
                  : t("结果待核实")
                : "";

  const stdout = step.stdout ?? "";
  const stderr = step.stderr ?? "";
  const showStdout =
    stdout.trim().length > 0 &&
    !(failureLayer && !stderr.trim() && failureLayer.technicalDetail === stdout.trim());
  const technicalError = failureLayer?.technicalDetail || stderr.trim();
  const hasDetailContent = Boolean(
    (isShell && step.command) ||
      showStdout ||
      technicalError ||
      failureLayer ||
      step.exitCode != null ||
      step.cwd ||
      step.childGoal,
  );

  const emptyOutputLabel =
    step.state === "running"
      ? t("执行中 · 暂无输出")
      : step.state === "success"
        ? t("已完成 · 无输出")
        : step.state === "waiting"
          ? t("等待你的确认")
          : step.state === "pending"
            ? t("等待开始")
            : t("无输出");

  const copySingleOutput = () => {
    const el = detailRef.current;
    const sel = typeof window !== "undefined" ? window.getSelection() : null;
    const selected =
      el && sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)
        ? sel.toString()
        : "";
    const payload = selected || formatStepCopyText(step, t);
    if (!payload) return;
    void copyTextWithFeedback(payload);
  };

  return (
    <div
      data-output-step={step.id}
      data-output-kind={kind}
      data-state={step.state}
      data-selected={isSelected ? "true" : undefined}
      className={cn(
        "min-w-0 rounded-[8px] transition-colors",
        isSelected && "bg-accent/[0.08] ring-1 ring-inset ring-accent/35",
        isFlashed && "extreme-core-locate-flash",
      )}
    >
      <button
        type="button"
        aria-expanded={isExpanded}
        aria-current={isSelected ? "true" : undefined}
        data-output-step-head={step.id}
        onClick={() => onToggle(step.id)}
        className={cn(
          "flex w-full min-w-0 cursor-pointer items-center gap-1.5 rounded-[8px] px-2 py-1.5 text-left transition-colors",
          "hover:bg-fg/[0.045] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-accent/70",
          indented && "py-1",
          reserveCopyCorner && "pr-8",
        )}
      >
        <span className="flex size-3.5 shrink-0 items-center justify-center">
          <RecordStatusIcon step={step} />
        </span>
        <RecordKindIcon kind={kind} tool={step.sourceTool} />
        <span
          className={cn(
            "min-w-0 flex-1 truncate text-12 leading-[1.4]",
            isSelected || step.state === "running" ? "font-medium text-fg" : "text-fg/92",
          )}
          title={title}
        >
          {title}
        </span>
        {kind === "child-agent" && step.server && (
          <span
            className="hidden max-w-[84px] shrink-0 truncate text-10 text-fg-subtle @[360px]:inline"
            title={step.server}
          >
            @{step.server}
          </span>
        )}
        {statusBadge && (
          <span
            className={cn(
              "shrink-0 text-10 tabular-nums",
              realFailed
                ? "text-danger"
                : step.state === "running"
                  ? "text-accent"
                  : step.state === "waiting" || step.stale
                    ? "text-warning"
                    : "text-fg-subtle",
            )}
          >
            {statusBadge}
          </span>
        )}
        {duration && (
          <span className="shrink-0 text-10 tabular-nums text-fg-subtle">{duration}</span>
        )}
        <ChevronRight
          size={12}
          className={cn(
            "shrink-0 text-fg-subtle transition-transform duration-150",
            isExpanded && "rotate-90",
          )}
          aria-hidden="true"
        />
      </button>

      {isExpanded && (
        <div
          ref={detailRef}
          data-output-detail={step.id}
          data-selectable=""
          className="min-w-0 space-y-2 px-2.5 pb-2 pt-1 text-[12px] leading-[1.6] text-fg select-text cursor-text"
        >
          {/* 操作条与关键元信息：点击复制或定位对话绝不触发收起 */}
          <div className="flex flex-wrap items-center justify-between gap-1.5 border-t border-line/50 pt-1.5 select-none">
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-10 text-fg-subtle">
              {step.server && <span>@{step.server}</span>}
              {step.cwd && (
                <span className="max-w-[180px] truncate font-mono" title={step.cwd}>
                  {step.cwd}
                </span>
              )}
              {isShell && step.exitCode != null && (
                <span
                  className={cn(
                    "font-mono tabular-nums",
                    step.exitCode !== 0 && "text-danger",
                  )}
                >
                  exit {step.exitCode}
                </span>
              )}
            </div>
            <div className="flex shrink-0 items-center gap-1">
              <button
                type="button"
                onClick={copySingleOutput}
                className="inline-flex cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-10 text-fg-muted transition-colors hover:bg-fg/8 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent/70"
              >
                <Copy size={11} />
                <span>{t("复制本条输出")}</span>
              </button>
              {onLocateInChat && taskId && (
                <button
                  type="button"
                  onClick={() => onLocateInChat(taskId, step.id)}
                  className="inline-flex cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-10 text-fg-muted transition-colors hover:bg-fg/8 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent/70"
                >
                  <CornerDownLeft size={11} />
                  <span>{t("定位到对话")}</span>
                </button>
              )}
            </div>
          </div>

          {step.childRun && taskId && (
            <ChildRunDetail key={step.childRun.id} step={step} taskId={taskId} onRetry={onRetryChild} />
          )}
          {/* 失败分层提示：明确区分「子任务失败 / 模型响应异常」与「服务器命令失败」 */}
          {failureLayer && (
            <div
              data-failure-layer={kind}
              className={cn(
                "rounded-md px-2 py-1 text-11 font-medium",
                failureLayer.tone === "danger"
                  ? "bg-danger/10 text-danger"
                  : "bg-fg/[0.05] text-fg-muted",
              )}
            >
              {failureLayer.headline}
            </div>
          )}

          {/* 只有真实 Shell 命令才显示 `$` 提示符 */}
          {isShell && step.command && (
            <pre
              data-shell-command=""
              className="m-0 overflow-x-auto whitespace-pre-wrap break-words rounded-md bg-surface-2/80 px-2.5 py-1.5 font-[inherit] text-fg select-text cursor-text"
            >
              <span className="mr-1.5 select-none text-accent">$</span>
              <span>{step.command}</span>
            </pre>
          )}

          {!isShell && (!step.childRun || !taskId) && step.childGoal && (
            <p className="m-0 break-words text-11 text-fg-muted select-text cursor-text">
              {step.childGoal}
            </p>
          )}

          {showStdout && (
            <div className="space-y-0.5">
              <p className="m-0 select-none text-10 text-fg-subtle">
                {kind === "child-agent"
                  ? t("已收到结果")
                  : isShell
                    ? t("标准输出")
                    : t("输出")}
              </p>
              <pre className="m-0 max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-md bg-surface-2/60 px-2.5 py-1.5 font-[inherit] text-fg/92 select-text cursor-text">
                {stdout}
              </pre>
            </div>
          )}

          {technicalError && (
            <div className="space-y-0.5">
              <p className="m-0 select-none text-10 text-fg-subtle">
                {failureLayer?.detailLabel ?? t("错误输出 (stderr)")}
              </p>
              <pre
                data-error-detail={kind === "child-agent" ? "subtask" : isShell ? "stderr" : "tool"}
                className={cn(
                  "m-0 max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-md px-2.5 py-1.5 font-[inherit] select-text cursor-text",
                  failureLayer?.tone === "muted"
                    ? "bg-surface-2/60 text-fg-muted"
                    : "bg-danger/[0.06] text-danger",
                )}
              >
                {technicalError}
              </pre>
            </div>
          )}

          {step.truncated && (
            <p className="m-0 text-10 text-warning">
              {t("输出过长，已截断（只保留前 8 MiB）")}
            </p>
          )}

          {/* 无输出时的诚实状态提示（并行分组已有子任务列表时不额外重复“无输出”） */}
          {!isGroup && !step.childRun?.activity.length && !showStdout && !technicalError && !failureLayer && (
            <p
              data-empty-output-state={step.state}
              className="m-0 flex items-center gap-1.5 rounded-md bg-surface-2/50 px-2.5 py-1.5 text-11 text-fg-subtle select-text cursor-text"
            >
              {step.state === "running" && (
                <Loader2 size={11} className="shrink-0 text-accent motion-safe:animate-spin" />
              )}
              <span>{emptyOutputLabel}</span>
            </p>
          )}

          {!isGroup && !hasDetailContent && !emptyOutputLabel && (
            <p className="m-0 text-11 text-fg-subtle">{t("无输出")}</p>
          )}

          {/* 并行检查分组下按归属缩进显示子任务 */}
          {isGroup && (
            <div
              data-parallel-children={step.id}
              className="ml-2.5 space-y-1 border-l border-line/70 pl-2 pt-0.5"
            >
              {childrenSteps.map((child) => (
                <OutputRecordRow
                  key={child.id}
                  step={child}
                  taskId={taskId}
                  selectedStepId={selectedStepId}
                  expandedIds={expandedIds}
                  flashedStepId={flashedStepId}
                  indented
                  onToggle={onToggle}
                  onRetryChild={onRetryChild}
                  onLocateInChat={onLocateInChat}
                />
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function CommandOutput({
  task,
  target,
  onRetryChild,
  onLocateInChat,
}: {
  task?: TaskCardModel;
  target?: CommandOutputTarget;
  onRetryChild?: RetryChild;
  onLocateInChat?: (taskId: string, stepId: string) => void;
}) {
  const { t } = useTranslation();
  const { ref, follow, stick, atBottom, scrollToBottom } = useChatScroll(true);
  const steps = task?.steps;

  const { entries, parentByStepId } = useMemo(
    () => buildOutputTree(steps ?? []),
    [steps],
  );

  const [selectedStepId, setSelectedStepId] = useState<string | null>(null);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});
  const [followPaused, setFollowPaused] = useState(false);
  const [flashedStepId, setFlashedStepId] = useState<string | null>(null);
  const flashTimerRef = useRef<number | null>(null);
  /** 已消费的定位请求 nonce：定位成功一次后消费，后续日志追加或索引重建不重复跳转/重展/重闪。 */
  const consumedTargetNonceRef = useRef<number | null>(null);

  const lastStepId = steps && steps.length > 0 ? steps[steps.length - 1].id : null;

  const pauseFollow = useCallback(() => {
    stick.current = false;
    setFollowPaused(true);
  }, [stick]);

  const resumeFollow = useCallback(() => {
    stick.current = true;
    setFollowPaused(false);
    scrollToBottom({ smooth: true });
  }, [scrollToBottom, stick]);

  // 滚回底部时同步解除暂停态，向上翻看时显现「回到最新」
  useEffect(() => {
    if (!atBottom) {
      setFollowPaused(true);
    } else if (stick.current) {
      setFollowPaused(false);
    }
  }, [atBottom, stick]);

  // 用户在输出区划选文字时暂停自动跟随，防止流式输出拽走选区
  useEffect(() => {
    const onSelectionChange = () => {
      if (hasTextSelectionInside(ref.current)) {
        pauseFollow();
      }
    };
    document.addEventListener("selectionchange", onSelectionChange);
    return () => document.removeEventListener("selectionchange", onSelectionChange);
  }, [pauseFollow, ref]);

  useEffect(
    () => () => {
      if (flashTimerRef.current !== null) window.clearTimeout(flashTimerRef.current);
    },
    [],
  );

  // 从对话点击「在右侧查看输出」定位并展开目标项（子任务同步展开父组）；
  // 目标尚未加载时保持等待，出现并定位后立即消费该 nonce，后续日志追加不重复触发；再次点击凭新 nonce 重新定位。
  useLayoutEffect(() => {
    if (!target?.stepId || !task || target.taskId !== task.id) return;
    if (consumedTargetNonceRef.current === target.nonce) return;
    const stepId = target.stepId;
    const loaded = Boolean(steps?.some((item) => item.id === stepId));
    if (!loaded) return;

    consumedTargetNonceRef.current = target.nonce;
    const parentId = parentByStepId.get(stepId);

    setSelectedStepId(stepId);
    setExpandedIds((prev) => ({
      ...prev,
      ...(parentId ? { [parentId]: true } : {}),
      [stepId]: true,
    }));
    pauseFollow();
    setFlashedStepId(stepId);
    if (flashTimerRef.current !== null) window.clearTimeout(flashTimerRef.current);
    flashTimerRef.current = window.setTimeout(() => {
      flashTimerRef.current = null;
      setFlashedStepId(null);
    }, 1400);

    const scrollTargetIntoView = () => {
      const box = ref.current;
      if (!box) return;
      const row = Array.from(box.querySelectorAll<HTMLElement>("[data-output-step]")).find(
        (item) => item.dataset.outputStep === stepId,
      );
      if (!row) return;
      row.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
      const delta = row.getBoundingClientRect().top - box.getBoundingClientRect().top;
      if (delta !== 0) box.scrollTop += delta;
    };

    scrollTargetIntoView();
    const frame = window.requestAnimationFrame(scrollTargetIntoView);
    return () => window.cancelAnimationFrame(frame);
  }, [target?.nonce, target?.stepId, target?.taskId, task?.id, steps, parentByStepId, pauseFollow, ref]);

  // 新输出到达时：仅在未暂停跟随且没有文本选区时平滑跟随，绝不覆盖选中项和手动展开态
  useEffect(() => {
    if (followPaused || !stick.current) return;
    if (hasTextSelectionInside(ref.current)) {
      pauseFollow();
      return;
    }
    follow();
  }, [steps, followPaused, follow, pauseFollow, ref, stick]);

  const handleToggle = useCallback(
    (stepId: string) => {
      setSelectedStepId(stepId);
      setExpandedIds((prev) => ({ ...prev, [stepId]: !prev[stepId] }));
      // 点击查看旧记录时暂停跟随，正在阅读的内容不会被新输出拽走
      if (stepId !== lastStepId) {
        pauseFollow();
      }
    },
    [lastStepId, pauseFollow],
  );

  const allOutputText = useMemo(
    () => (steps?.length ? steps.map((step) => formatStepCopyText(step, t)).join("\n\n") : ""),
    [steps, t],
  );

  const copyAllOutput = () => {
    const el = ref.current;
    const sel = typeof window !== "undefined" ? window.getSelection() : null;
    const selected =
      el && sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)
        ? sel.toString()
        : "";
    const payload = selected || allOutputText;
    if (!payload) return;
    void copyTextWithFeedback(payload);
  };

  const showJumpLatest = Boolean(steps && steps.length > 0 && (followPaused || !atBottom));

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {allOutputText && (
        <div className="absolute right-2 top-1.5 z-10">
          <ExtremeIconButton
            label={t("复制输出")}
            icon={Copy}
            iconSize={12}
            className="size-6 bg-surface-2/90 backdrop-blur-sm"
            onClick={copyAllOutput}
          />
        </div>
      )}

      <div
        ref={ref}
        tabIndex={0}
        data-selectable=""
        className="extreme-core-command-output @container min-h-0 flex-1 overflow-auto px-2 py-1.5 [overflow-anchor:none]"
      >
        {entries.length > 0 ? (
          <div className="space-y-1 pb-7">
            {entries.map((entry, index) => (
              <OutputRecordRow
                key={entry.step.id}
                step={entry.step}
                taskId={task?.id}
                childrenSteps={entry.children}
                selectedStepId={selectedStepId}
                expandedIds={expandedIds}
                flashedStepId={flashedStepId}
                reserveCopyCorner={index === 0 && Boolean(allOutputText)}
                onToggle={handleToggle}
                onRetryChild={onRetryChild}
                onLocateInChat={onLocateInChat}
              />
            ))}
          </div>
        ) : (
          <p className="select-none cursor-default px-1.5 py-2 text-12 text-fg-subtle">
            {t("还没有命令输出")}
          </p>
        )}
      </div>

      {showJumpLatest && (
        <div className="pointer-events-none absolute inset-x-0 bottom-2 z-10 flex justify-end px-3">
          <button
            type="button"
            data-testid="output-jump-latest"
            onClick={resumeFollow}
            className="pointer-events-auto inline-flex cursor-pointer items-center gap-1 rounded-full border border-line/80 bg-surface-2/95 px-2.5 py-1 text-11 font-medium text-fg shadow-sm backdrop-blur-sm transition-colors hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-accent/70"
          >
            <ArrowDown size={11} />
            <span>{t("回到最新")}</span>
          </button>
        </div>
      )}
    </div>
  );
}
