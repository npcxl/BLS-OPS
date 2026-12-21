import { XMarkdown } from "@ant-design/x-markdown";
import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
  type RefObject,
} from "react";
import { useTranslation } from "react-i18next";
import { Copy, Pencil, Quote } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { AutomationChatCard } from "./automation/AutomationChatCard";
import { ComposerContextCard } from "./ComposerContextCard";
import { CollapsedMessageText } from "./InlineMessageText";
import { isInlineTextContext, messageWithInlineText } from "./chat-context";
import { FileKindIcon } from "./FileKindIcon";
import { cn } from "@/lib/cn";
import { selectedWebsite } from "./browser-address";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { formatSize } from "@/lib/format";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import { replayProse } from "./chat-actions";
import { AgentActivity, isAgentActivity } from "./AgentActivity";
import { commandPresentation, genericCommandTitle, workModeCopy } from "./command-presentation";
import type { Translate } from "./agent-steps";
import { WaitDuration } from "./view/LiveRunProgress";
import { ChatStatusMark } from "./view/ChatStatusMark";
import { compactTimeline, type TurnBlock } from "./phase-groups";
import { AgentStepRow, AgentStepRun, type AgentStepItem } from "./AgentStepRow";
import { continuesStage } from "./step-progress";
import { chatTime } from "./format-time";
import { QuestionCard } from "./QuestionCard";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { DatabaseContext } from "./database-context";
import { DatabaseListCard } from "./DatabaseListCard";
import { ServiceListCard } from "./ServiceListCard";
import { stripDuplicateServiceTables } from "./service-list-dedup";
import {
  hasStepParts,
  isPendingSteer,
  type MessagePart,
} from "./message-parts";
import type { AgentPlan, ServiceListItem } from "@/api/types/agent";
import { splitStableBlocks, splitStreamingMarkdown } from "./stream-markdown";
import { healStreamingTail, REVEAL_SETTLE_MS } from "./stream-reveal";
import { useBatchedStreamReveal } from "./use-stream-reveal";
import { isStopPlaceholder, stoppedReplyPatch } from "./reply-authority";
import { syncPlanWithSteps } from "./view/command-output-model";
import { EC } from "./theme";
import type { ApprovalEntry } from "./view/types";
import { TaskCardView } from "./TaskCardView";
import { isTerminal } from "./task";
import { canResumeFromCheckpoint, type TaskArtifact, type TaskCardModel } from "./task-view";
import { hasInsufficientBalance, modelErrorLabel } from "./reply-recovery";
import {
  hasVisibleProse,
  nextPlannedAction,
  resolveTurnWaitLabel,
  stripInternalPlanChatter,
  summarizeUnfinishedPlan,
} from "./turn-wait-state";
import type { WorkspaceTarget } from "./RemoteWorkspacePanel";
import { RemotePathLink, type OpenTarget } from "./RemotePathLink";
import { ExtremeIconButton } from "./ExtremeIconButton";
import { IntegrityBadge } from "./IntegrityBadge";
import { ReplyCodeBlock } from "./ReplyCodeBlock";
import { groupMessagesIntoTurns, type MessageTurn } from "./message-window";
import {
  useMessageWindow,
  type MessageWindowController,
  type MessageWindowStats,
} from "./use-message-window";

/**
 * **已定稿**的那半段 Markdown。
 *
 * 流式正文以空行 / 闭合代码块为界切成两半：前面交给它（只在越过边界时重解析
 * 一次），后面那截还在长的按纯文本显示。这样一条 20 KB 的回复不会再每来一个
 * 字就整篇重排一遍。
 */
/**
 * 正文、列表与表格由对话样式统一排版，避免默认的高优先级间距覆盖流式块间距。
 * `@ant-design/x-markdown` 默认以 (0,3,2) 高优先级给 `table` 注入
 * `display: block; width: max-content; max-width: 100%; overflow: auto`，
 * 会把外层 `.extreme-core-reply-table` 的横向滚动拆成双层滚动并截断/挤窄末列。
 */
const MARKDOWN_DISABLED_STYLES: ComponentProps<typeof XMarkdown>["disableDefaultStyles"] = [
  "p",
  "ul",
  "ol",
  "li",
  "table",
  "th",
  "td",
];

const StableMarkdown = memo(function StableMarkdown({
  content,
  sessionId,
  onOpen,
}: {
  content: string;
  sessionId?: string;
  onOpen?: OpenTarget;
}) {
  return (
    <XMarkdown
      className="extreme-core-markdown"
      content={content}
      streaming={false}
      escapeRawHtml
      config={MARKDOWN_CONFIG}
      disableDefaultStyles={MARKDOWN_DISABLED_STYLES}
      components={workspaceComponents}
      componentsProps={{
        a: { sessionId, onOpen },
        code: { sessionId, onOpen },
      }}
      dompurifyConfig={MARKDOWN_SANITIZE}
    />
  );
});

const STREAMING_TAIL_OPTIONS: ComponentProps<typeof XMarkdown>["streaming"] = {
  hasNextChunk: false,
  enableAnimation: true,
  animationConfig: {
    fadeDuration: REVEAL_SETTLE_MS,
    easing: "cubic-bezier(0.22, 1, 0.36, 1)",
    splitBy: "chunk",
  },
};

const LARGE_TAIL_THROTTLE_CHARS = 1800;
const LARGE_TAIL_THROTTLE_MS = 64;


/**
 * 正在增长的末尾 Markdown 块：实时渲染富文本（标题 / 加粗 / 列表 / 表格 / 代码块），
 * 不再长期停留在原始纯文本直到空行或结束才整块弹跳。
 */
const StreamingTailMarkdown = memo(function StreamingTailMarkdown({
  content,
  sessionId,
  onOpen,
}: {
  content: string;
  sessionId?: string;
  onOpen?: OpenTarget;
}) {
  const [throttled, setThrottled] = useState(content);
  const latestRef = useRef(content);
  const lastCommitRef = useRef(0);
  const timerRef = useRef<number | null>(null);
  latestRef.current = content;

  const isLarge = content.length > LARGE_TAIL_THROTTLE_CHARS;

  useEffect(() => {
    if (!isLarge) {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      return;
    }
    const now = typeof performance !== "undefined" ? performance.now() : Date.now();
    if (now - lastCommitRef.current >= LARGE_TAIL_THROTTLE_MS) {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      lastCommitRef.current = now;
      setThrottled(content);
      return;
    }
    if (timerRef.current === null) {
      const wait = Math.max(16, LARGE_TAIL_THROTTLE_MS - (now - lastCommitRef.current));
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        lastCommitRef.current = typeof performance !== "undefined" ? performance.now() : Date.now();
        setThrottled(latestRef.current);
      }, wait);
    }
  }, [content, isLarge]);

  useEffect(() => () => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
  }, []);

  // Throttle only appends to the same large block. A replacement or a newly
  // large block must never render the previous tail, even for a single frame.
  const activeContent = isLarge && throttled.length > LARGE_TAIL_THROTTLE_CHARS && content.startsWith(throttled)
    ? throttled : content;
  const healed = useMemo(() => healStreamingTail(activeContent), [activeContent]);

  return (
    <XMarkdown
      className="extreme-core-markdown extreme-core-stream-tail"
      content={healed}
      streaming={STREAMING_TAIL_OPTIONS}
      escapeRawHtml
      config={MARKDOWN_CONFIG}
      disableDefaultStyles={MARKDOWN_DISABLED_STYLES}
      components={workspaceComponents}
      componentsProps={{
        a: { sessionId, onOpen },
        code: { sessionId, onOpen },
      }}
      dompurifyConfig={MARKDOWN_SANITIZE}
    />
  );
});

/**
 * 一条回复的 Markdown 正文。
 *
 * **必须 memo**：流式回答每来一个 token，父组件就会重渲染一次；没有这层缓存
 * 时，整段历史里**每一条**回复都会重新解析 Markdown + DOMPurify 消毒一遍，
 * 长对话下直接卡到点不动。现在只有正文真的变了的那条会重算。
 */
const MarkdownBody = memo(function MarkdownBody({
  content,
  streaming,
  phase,
  revealFresh = false,
  onRevealingChange,
  sessionId,
  onOpen,
}: {
  content: string;
  streaming: boolean;
  phase?: string;
  /** 实时收到的段落立即渲染；远离视口的长历史可延迟解析。 */
  revealFresh?: boolean;
  /** 通知外层当前正文段的前端分批缓冲是否仍在逐字释放。 */
  onRevealingChange?: (revealing: boolean) => void;
  sessionId?: string;
  onOpen?: OpenTarget;
}) {
  const ref = useRef<HTMLDivElement>(null);
  /**
   * 只有**接近视口**的历史长回复才延迟解析 Markdown；
   * 正在流式或刚收到的新鲜回复始终直接富文本呈现，避免长总结首帧闪出裸 Markdown 符号。
   */
  const [ready, setReady] = useState(streaming || revealFresh || content.length < 1200);

  useEffect(() => {
    if (ready) return undefined;
    if (content.length < 1200) {
      setReady(true);
      return undefined;
    }
    const node = ref.current;
    if (!node) return undefined;
    // 测试 / 不支持 IntersectionObserver 的环境：直接全量渲染。
    if (typeof IntersectionObserver === "undefined") {
      setReady(true);
      return undefined;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        observer.disconnect();
        setReady(true);
      },
      { rootMargin: "400px 0px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [ready, content.length]);

  const reveal = useBatchedStreamReveal(content, streaming, revealFresh);
  const live = reveal.active;
  const activeSource = useMemo(() => workModeCopy(reveal.text), [reveal.text]);
  useEffect(() => {
    onRevealingChange?.(reveal.revealing);
  }, [onRevealingChange, reveal.revealing]);
  useEffect(
    () => () => {
      onRevealingChange?.(false);
    },
    [onRevealingChange],
  );
  const { stable, tail } = useMemo(
    () => (live ? splitStreamingMarkdown(activeSource) : { stable: activeSource, tail: "" }),
    [live, activeSource],
  );
  const stableBlocks = useMemo(() => splitStableBlocks(stable), [stable]);

  if (!ready) {
    // 纯文本预览：保留换行，不解析语法（成本几乎为零）。
    return (
      <div ref={ref} className="extreme-core-markdown min-w-0 w-full max-w-full whitespace-pre-wrap">
        {workModeCopy(content)}
      </div>
    );
  }

  /*
   * 统一使用「按块 memo 的 StableMarkdown + 末尾 StreamingTailMarkdown」结构：
   * - 流式与排空期：每批文字在末尾流式块里按统一节奏朦胧浮现，定稿段落转入不可变 StableMarkdown（O(1)）；
   * - 落稳后：无痕去掉末尾流式壳，前文所有已定稿块零卸载、零全篇重解析闪跳。
   */
  return (
    <div
      ref={ref}
      className={cn(
        "extreme-core-markdown-blocks min-w-0 w-full max-w-full",
        live && "extreme-core-markdown-live",
      )}
      data-streaming={live ? "true" : undefined}
      data-reply-phase={phase}
    >
      {stableBlocks.map((block, idx) => (
        <StableMarkdown key={idx} content={block} sessionId={sessionId} onOpen={onOpen} />
      ))}
      {live && tail && <StreamingTailMarkdown content={tail} sessionId={sessionId} onOpen={onOpen} />}
    </div>
  );
});

/** 任务卡与执行活动也是"历史"，没必要跟着每个 token 重算。 */
const MemoAgentActivity = memo(AgentActivity);
const MemoTaskCardView = memo(TaskCardView);

/* ---------------- 一轮回复里的有序片段 ---------------- */

function childBatch(row: AgentStepItem) {
  if (row.part.groupId?.startsWith("children-")) return row.part.groupId;
  if (row.step?.sourceTool === "child_agent" || row.step?.sourceTool === "parallel_readonly_agents") {
    return row.part.groupId ?? "children";
  }
}

/**
 * 把片段切成「正文块」与「相邻步骤组」：中间隔着正文就不再合并。
 *
 * 步骤按片段自带的 `taskId` 找任务卡（不依赖"这条消息是不是任务归属"）：
 * 旧记录里任务卡挂在用户消息上，回复上的步骤行仍要能读到状态与输出。
 */
function turnBlocks(
  parts: MessagePart[],
  taskFor: (id: string) => TaskCardModel | undefined,
  approvalByStep: Map<string, ApprovalEntry>,
  t: Translate,
  verbose = false,
): TurnBlock[] {
  const blocks: TurnBlock[] = [];
  const notes = new Map<string, string>();
  const lastPlanGroup = new Map<string, AgentStepItem>();
  const stepsByTask = new Map<string, Map<string, TaskCardModel["steps"][number]>>();
  for (const part of parts) {
    if (part.kind === "tool-batch-end") {
      const tail = blocks[blocks.length - 1];
      if (tail?.kind === "steps" && tail.items[0].part.taskId === part.taskId) tail.closed = true;
      continue;
    }
    if (part.kind === "text") {
      // 私有推理、纯空白增量与非详细模式下被过滤的内部计划播报都不算正文，不进入可见块。
      if (!hasVisibleProse(part.text, { verbose, phase: part.phase })) continue;
      const prose = replayProse(part.text);
      const text = verbose ? prose : stripInternalPlanChatter(prose);
      if (!text.trim()) continue;
      blocks.push({ kind: "text", part: text === part.text ? part : { ...part, text } });
      continue;
    }
    // 计划是卡片数据，不占聊天正文的位置。
    if (part.kind === "plan") continue;
    if (part.kind === "note") {
      // Bind the explanation to its group without splitting adjacent operations.
      if (!verbose) {
        notes.set(part.groupId, part.text);
        continue;
      }
      blocks.push({ kind: "note", part });
      continue;
    }
    if (part.kind === "question") {
      blocks.push({ kind: "question", part });
      continue;
    }
    if (part.kind === "database-card") {
      blocks.push({ kind: "database-card", part });
      continue;
    }
    if (part.kind === "service-list") {
      blocks.push({ kind: "service-list", part });
      continue;
    }
    let taskSteps = stepsByTask.get(part.taskId);
    if (!taskSteps) {
      taskSteps = new Map(taskFor(part.taskId)?.steps.map((step) => [step.id, step]));
      stepsByTask.set(part.taskId, taskSteps);
    }
    const step = taskSteps.get(`agent-${part.stepIndex}`) ?? part.databaseStep;
    const approval = approvalByStep.get(`${part.taskId}:${part.stepIndex}`);
    const previous = blocks[blocks.length - 1];
    // A restored snapshot can carry the stage IDs before the message is backfilled.
    const groupId = part.groupId || step?.groupId;
    const planStepId = part.planStepId || step?.planStepId;
    const item: AgentStepItem = {
      part: { ...part, groupId, planStepId }, step, approval, note: groupId ? notes.get(groupId) : undefined,
    };
    // 历史消息的 label 可能早于步骤的用途说明，不能让旧标题盖过后到的说明。
    if (genericCommandTitle(part.label) || genericCommandTitle(step?.title)) {
      const copy = commandPresentation(step?.title || part.label, step?.detail, t);
      const pending = approval?.approval;
      const action = pending && commandPresentation(pending.summary, pending.impact, t);
      const title = action?.hasPurpose ? action.title : copy.title;
      if (title && genericCommandTitle(part.label)) item.part.label = title;
      if (step && copy.hasPurpose) item.step = { ...step, title: copy.title, detail: copy.detail };
    }
    /*
     * 内部纠错（声明冲突 / 看不懂 / 参数不合法）不是用户要读的操作：
     * 非详细模式跳过以免打断真实操作合并；详细模式下相邻合并成默认收起的诊断组（审计不丢）。
     * 判定优先用消息上落盘的标记，任务卡还没装回来时也能正确分类；
     * 两者都没有 = 旧记录，按真实执行展示。
     */
    if (part.internal || step?.category === "internal") {
      if (!verbose) continue;
      if (previous?.kind === "internal" && previous.items[0].part.taskId === part.taskId) previous.items.push(item);
      else blocks.push({ kind: "internal", items: [item] });
      continue;
    }
    // A batch boundary ends the live indicator. It needn't create another heading
    // for the next tool in the same stage. Keep the recorded boundaries for detail mode.
    const first = previous?.kind === "steps" ? previous.items[0] : undefined;
    const child = childBatch(item);
    // The dispatcher carries the plan ID. Its child receipts share the batch
    // ID but may have no plan ID, especially when restoring a snapshot.
    const sameDispatch = child?.startsWith("children-") && first && childBatch(first) === child;
    if (previous?.kind === "steps" && first && first.part.taskId === part.taskId &&
        (child ? sameDispatch || first.part.planStepId === planStepId : continuesStage(previous.items, item)) &&
        !first.part.databaseStep && !part.databaseStep &&
        childBatch(first) === child && (!previous.closed || (!verbose && !child))) {
      previous.items.push(item);
      previous.closed = false;
    } else {
      // A note describes the initial group only. Reusing it for a later
      // verification would label that check as the earlier change.
      if (groupId) notes.delete(groupId);
      if (planStepId) {
        const key = JSON.stringify([part.taskId, planStepId]);
        const prior = lastPlanGroup.get(key);
        if (prior) {
          prior.hasLaterGroup = true;
          item.continuation = true;
        }
        lastPlanGroup.set(key, item);
      }
      blocks.push({ kind: "steps", items: [item] });
    }
  }
  return blocks;
}

/**
 * 200ms 内就结束的等待不显示加载行 —— 否则快回复会"闪一下"。
 *
 * 只在等待确实持续时才出现；`active` 一变 false 立刻在同一次渲染里撤掉
 * （正文首字流出、工具开始执行、任务结束都走这条），并按 `ownerKey`（会话 + 运行 + 文本段）
 * 严格隔离切换对话或新阶段后的计时器状态。
 */
function useDelayedFlag(
  active: boolean,
  delay: number,
  ownerKey: string,
): boolean {
  const [readyOwner, setReadyOwner] = useState<string | null>(null);
  useEffect(() => {
    if (!active) {
      setReadyOwner(null);
      return;
    }
    const timer = window.setTimeout(() => setReadyOwner(ownerKey), delay);
    return () => window.clearTimeout(timer);
  }, [active, delay, ownerKey]);
  return active && readyOwner === ownerKey;
}

const ACTIVE_STEP = new Set(["running", "waiting"]);

function stepIsActive(item: AgentStepItem): boolean {
  if (item.approval?.phase === "denied") return false;
  if (item.approval && !item.approval.closed) return true;
  return Boolean(item.step && ACTIVE_STEP.has(item.step.state));
}

/**
 * 正文与步骤按发生顺序渲染。
 *
 * 任何时刻最多一个「当前阶段」：
 * * 有步骤在跑 / 等确认 → 步骤行自己就是提示，不再加字；
 * * 整批操作完成、模型还没开始写 → 在时间线末尾单独提示下一阶段，正文一出就撤掉提示。
 */
function ReplyLoader({ label, task, thinking }: { label: string; task?: TaskCardModel; thinking: boolean }) {
  const { t } = useTranslation();
  // 压缩与请求事件可能在同一帧到达。只让这行文案短暂过渡，绝不延迟请求或正文。
  const started = task?.runtimePhase === "model_requesting" ? task.compactionStartedAt : undefined;
  const [finished, setFinished] = useState<number>();
  useEffect(() => {
    if (!started) return;
    const timer = window.setTimeout(() => setFinished(started), Math.max(0, started + 850 - Date.now()));
    return () => window.clearTimeout(timer);
  }, [started]);
  const compacting = task?.runtimePhase === "compacting" ||
    (started && finished !== started && Date.now() < started + 850);
  const text = compacting ? t("正在压缩上下文") : label;
  if (thinking && !compacting) {
    return <span className="extreme-text-sweep">{text}</span>;
  }
  return (
    <span className="extreme-live-line">
      <ChatStatusMark />
      <span key={text} className="extreme-core-turn-stage-enter">
        <span className="extreme-live-text">{text}</span>
      </span>
    </span>
  );
}

function TurnTimeline({
  workspaceId,
  messageId,
  parts,
  streaming,
  allowWait,
  uncertainTaskId,
  revealFresh = false,
  initialServiceLists,
  stepTask,
  additionalTasks,
  plan,
  approvalByStep,
  sessionId,
  onOpen,
  onDecideApproval,
  onOpenOutput,
  onOpenChanges,
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  workspaceId?: string | null;
  messageId: string;
  parts: MessagePart[];
  streaming: boolean;
  allowWait: boolean;
  uncertainTaskId?: string;
  /** 本条消息属于当前实时回合（经历过等待/流式），新到的末尾正文应柔和放出。 */
  revealFresh?: boolean;
  initialServiceLists?: ReadonlySet<string>;
  /** 这一轮命令所属的任务卡（消息上的步骤片段都来自同一次运行）。 */
  stepTask?: TaskCardModel;
  additionalTasks?: Record<string, TaskCardModel>;
  plan?: { taskId: string; value: AgentPlan };
  approvalByStep: Map<string, ApprovalEntry>;
  sessionId?: string;
  onOpen?: OpenTarget;
  onDecideApproval?: (entry: ApprovalEntry, allow: boolean) => void;
  onOpenOutput?: (taskId: string, stepId: string) => void;
  onOpenChanges?: (task: TaskCardModel, changeId?: string) => void;
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  onAskServiceIntent?: (prompt: string) => unknown;
}) {
  const { t } = useTranslation();
  /*
   * 详细模式才铺开中间过程：默认只给"用户要读的东西"——正文、真实命令与结果。
   * 「执行前说明」与「内部纠错」都属于模型/平台自己的运算痕迹，默认不上屏。
   */
  const verbose = useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  const taskFor = (id: string) => stepTask?.id === id ? stepTask : additionalTasks?.[id];
  const { task: database } = useContext(DatabaseContext);
  const stages = turnBlocks(parts, taskFor, approvalByStep, t, verbose);
  const blocks = verbose ? stages : compactTimeline(stages, plan, t);
  const turnServiceLists = blocks
    .filter((block): block is Extract<typeof block, { kind: "service-list" }> => block.kind === "service-list")
    .map((block) => block.part.list);
  const last = blocks[blocks.length - 1];
  const lastTextPartId = last?.kind === "text" ? last.part.id : null;
  const [revealingPartId, setRevealingPartId] = useState<string | null>(null);
  const handleTrailingRevealing = useCallback(
    (revealing: boolean) => {
      setRevealingPartId((prev) => {
        const next = revealing ? lastTextPartId : null;
        return prev === next ? prev : next;
      });
    },
    [lastTextPartId],
  );
  const isRevealingText = Boolean(lastTextPartId && revealingPartId === lastTextPartId);
  const stepTaskEnded = Boolean(stepTask && isTerminal(stepTask.status));
  const active = blocks.some(
    (block) => block.kind === "steps" && block.items.some(stepIsActive),
  );
  const waitingQuestion = blocks.some(
    (block) => block.kind === "question" && block.part.status !== "answered" && block.part.status !== "expired",
  );
  const hasOpenStepBatch = last?.kind === "steps" && !last.closed;
  const latestPart = [...parts].reverse().find((part) => {
    if (part.kind === "note" && !verbose) return false;
    if (part.kind === "text") {
      return hasVisibleProse(part.text, { verbose, phase: part.phase });
    }
    return true;
  });
  const latestPartKind = latestPart?.kind ?? null;
  const runtimePhase = stepTask?.runtimePhase ?? null;
  // 区分「此前已写完的进度说明（后面已经跟了 plan / 工具 / 新阶段）」与「此刻正在增长的正文」：
  // 只有末尾最后一个有效片段就是可见正文，且未收到新一轮 model_requesting / queued 阶段事件时，才视为正文流式态。
  const isStreamingText =
    latestPartKind === "text" &&
    runtimePhase !== "compacting" &&
    runtimePhase !== "model_requesting" &&
    runtimePhase !== "queued";
  const hasVisibleSteps = blocks.some((block) => block.kind === "steps");
  const phase = resolveTurnWaitLabel({
    allowWait,
    streaming,
    taskEnded: stepTaskEnded,
    hasActiveStep: active,
    hasOpenStepBatch,
    betweenTools: hasOpenStepBatch && !last.items.some(item => item.step?.state === "pending"),
    waitingQuestion,
    isRevealingText,
    isStreamingText,
    hasVisibleContent: blocks.length > 0,
    hasSteps: hasVisibleSteps,
    plan: plan?.value,
    latestPartKind,
    runtimePhase,
  });
  // 用会话 + 运行 ID + 当前文本段 ID 隔离等待计时器：
  // 切换对话 / 开始新文本段立即隔离重置，同一运行内阶段交接（如准备执行 → 整理结果）保持连续不闪断。
  const stageOwnerKey = `${workspaceId ?? "none"}:${stepTask?.id ?? messageId}:${lastTextPartId ?? "none"}`;
  const stageVisible = useDelayedFlag(Boolean(phase), 200, stageOwnerKey);
  const stageLabel = stageVisible && phase && !(uncertainTaskId && uncertainTaskId === stepTask?.id)
    ? t(phase) : undefined;
  const latestRun = last?.kind === "steps" ? last : undefined;
  const sections = latestRun?.sections;
  const latestSection = sections?.[sections.length - 1] ?? latestRun?.items;
  const latestTaskId = latestRun?.items[0]?.part.taskId;
  const upcoming = streaming && allowWait && !stepTaskEnded && !waitingQuestion &&
    latestTaskId && latestTaskId === stepTask?.id && latestTaskId !== uncertainTaskId &&
    plan?.taskId === latestTaskId && runtimePhase !== "compacting" && runtimePhase !== "queued" &&
    runtimePhase !== "waiting" && !latestRun?.items.some(row => row.step?.state === "waiting" ||
      (row.approval && !row.approval.closed))
    ? nextPlannedAction(plan.value, latestSection?.[0].part.planStepId) : undefined;
  const nextLabel = upcoming && (active || stageLabel) ? t("下一步 · {{title}}", { title: upcoming }) : undefined;
  const liveRun = streaming && allowWait && !stepTaskEnded && !waitingQuestion && !verbose &&
    latestRun && latestTaskId !== uncertainTaskId && !latestRun.items[0].part.databaseStep &&
    latestSection && !childBatch(latestSection[0]) && !latestRun.items.some(row => row.step?.state === "waiting" ||
      (row.approval && !row.approval.closed)) ? latestRun : undefined;

  const nodes = blocks.map((block, index) => {
    if (block.kind === "text") {
      const isLast = block === last;
      const content =
        turnServiceLists.length > 0
          ? stripDuplicateServiceTables(block.part.text, turnServiceLists, {
              allowTrailingUnclosed: !(streaming && isLast),
            })
          : block.part.text;
      if (!content.trim()) return null;
      return (
        <MarkdownBody
          key={block.part.id}
          content={content}
          phase={block.part.phase}
          streaming={streaming && isLast}
          revealFresh={revealFresh && isLast}
          onRevealingChange={isLast ? handleTrailingRevealing : undefined}
          sessionId={sessionId}
          onOpen={onOpen}
        />
      );
    }
    if (block.kind === "note") {
      /*
       * 执行前说明：模型只发了工具时由后端补的一句。它描述的是"打算怎么做"，
       * 不是服务器上的事实，默认不展示（下面的步骤行已经有真实命令与结果）。
       * 需要看模型原话时由详细模式打开。
       */
      if (!verbose) return null;
      return (
        <p key={block.part.id} className="extreme-core-turn-note">
          {block.part.text}
        </p>
      );
    }
    if (block.kind === "question") {
      return (
        <QuestionCard
          key={block.part.id}
          part={block.part}
          messageId={messageId}
        />
      );
    }
    if (block.kind === "database-card") {
      return <DatabaseListCard key={block.part.id} card={block.part.card} fresh={revealFresh}/>;
    }
    if (block.kind === "service-list") {
      return (
        <ServiceListCard
          key={block.part.id}
          list={block.part.list}
          revealFresh={revealFresh && !initialServiceLists?.has(block.part.list.listId)}
          sessionId={sessionId}
          onOpenDetail={onOpenServiceDetail}
          onAskServiceIntent={onAskServiceIntent}
          onOpenRemotePath={
            onOpen
              ? (path, targetSessionId) => {
                  const boundSession = targetSessionId || sessionId;
                  if (!boundSession) return;
                  const dir = path.includes("/")
                    ? path.slice(0, path.lastIndexOf("/")) || "/"
                    : "/";
                  void onOpen({
                    kind: "directory",
                    path: dir,
                    sessionId: boundSession,
                  });
                }
              : undefined
          }
        />
      );
    }
    const first = block.items[0].part;
    const operationTask = taskFor(first.taskId);
    const databaseStep = Boolean(first.databaseStep);
    const operationEnded = databaseStep ? database?.turn?.id !== first.taskId :
      Boolean(operationTask && isTerminal(operationTask.status));
    const output = first.databaseCardId ? parts.find(part => part.kind === "database-card" && part.id === first.databaseCardId) : undefined;
    if (databaseStep && database?.statements.has(first.id)) {
      const item = block.items[0];
      if (item.step) item.step = { ...item.step, command: database.statements.get(first.id) };
    }
    const planStep = plan?.taskId === first.taskId
      ? plan.value.steps.find((step) => step.id === first.planStepId)
      : undefined;
    if (block.kind === "internal") {
      /*
       * 平台内部纠错（声明冲突 / 参数不合法）：命令根本没执行，属于平台自己的
       * 运算痕迹，默认连摘要行都不出现；详细模式下保留可展开的完整诊断。
       */
      if (!verbose) return null;
      return (
        <details
          key={block.items[0].part.id}
          className="extreme-core-attempts extreme-core-internal-bounces"
          data-internal-bounces={block.items.length}
        >
          <summary>
            {t("查看诊断（{{count}} 项调整）", {
              count: block.items.length,
            })}
          </summary>
          <div className="extreme-core-attempts-content" role="list">
            {block.items.map((item) => (
              <AgentStepRow
                key={item.part.id}
                part={item.part}
                step={item.step}
                goal={operationTask?.goal}
                taskEnded={operationEnded}
              />
            ))}
          </div>
        </details>
      );
    }
    return (
      <AgentStepRun
        key={block.items[0].part.id}
        items={block.items}
        sections={block.sections}
        objective={block.objective}
        planSteps={plan?.taskId === first.taskId ? plan.value.steps : undefined}
        afterProse={blocks[index - 1]?.kind === "text"}
        nextLabel={block === last && active ? nextLabel : undefined}
        taskId={first.taskId}
        goal={operationTask?.goal}
        server={operationTask?.server}
        planStep={block.sections ? undefined : planStep}
        liveTail={block === liveRun}
        taskEnded={operationEnded}
        uncertain={uncertainTaskId === first.taskId}
        batchInProgress={streaming && block === last && !block.closed}
        showLatestFinding={stageVisible && block === last && !operationEnded}
        onDecide={onDecideApproval}
        onOpenOutput={databaseStep
          ? (database && output?.kind === "database-card" && output.taskId === first.taskId
            ? () => database.showCard(output.card) : undefined)
          : operationTask && onOpenOutput ? (stepId) => onOpenOutput(operationTask.id, stepId) : undefined}
        onOpenChanges={operationTask && onOpenChanges ? (changeId) => onOpenChanges(operationTask, changeId) : undefined}
      />
    );
  });
  // Keep the keyed stage nodes in place when the final answer arrives.
  return (
    <div className="extreme-core-turn" data-live={streaming ? "true" : undefined}
      data-reserve-stage={liveRun && !stageLabel && !(nextLabel && active) ? "true" : undefined}>
      {nodes}
      {stageLabel && (
        <div
          className="extreme-core-reply-wait extreme-core-turn-stage extreme-core-turn-stage-enter"
          role="status"
          data-testid="extreme-turn-wait"
        >
          <ReplyLoader label={nextLabel ?? stageLabel}
            thinking={phase === "正在思考" && !nextLabel} task={stepTask} />
          <WaitDuration key={stageOwnerKey} reason={phase === "正在思考" ? t("等待模型返回") : t("等待进度更新")} />
        </div>
      )}
    </div>
  );
}


// GFM handles bare URLs. POSIX paths in prose also enter the same verified-link renderer.
const plainPath = String.raw`/[a-zA-Z0-9._~+@%=-]+(?:/[a-zA-Z0-9._~+@%=-]+)*/?`;
const pathStart = new RegExp(String.raw`(?<![\w/:])${plainPath}`);
const pathToken = new RegExp(`^${plainPath}`);
function escapeMarkdownText(value: string): string {
  return value
    .replace(/&(?!(?:#\d{1,7}|#[Xx][a-fA-F0-9]{1,6}|\w+);)/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

const MARKDOWN_CONFIG: ComponentProps<typeof XMarkdown>["config"] = {
  gfm: true,
  /**
   * 补齐 `@ant-design/x-markdown@2.10.0` `configureTailInjection()` 的 `renderer.text` 缺陷：
   * 它覆盖了 marked 原生 `renderer.text` 却未转义 `escaped === false` 的 `token.text`，
   * 导致表格单元格里出现 `<`（如 `threshold<\|warn`、`CPU <80%`）时被 DOMPurify 当作未闭合标签，
   * 吞掉后续 `</td><td>` 并破坏末列。
   */
  renderer: {
    text(token) {
      if ("tokens" in token && token.tokens) {
        return this.parser.parseInline(token.tokens);
      }
      if (!("text" in token)) return "";
      const escaped = "escaped" in token && Boolean(token.escaped);
      return escaped ? token.text : escapeMarkdownText(token.text);
    },
  },
  extensions: [{
    name: "remotePath",
    level: "inline",
    start: (text) => pathStart.exec(text)?.index,
    tokenizer(src) {
      if (this.lexer.state.inLink) return undefined;
      const raw = pathToken.exec(src)?.[0]?.replace(/[.]+$/, "");
      if (!raw) return undefined;
      return { type: "remotePath", raw, path: raw };
    },
    renderer: (token) => `<a href="${token.path}">${token.path}</a>`,
  }],
};

function websiteTarget(value: string): WorkspaceTarget | null {
  try {
    const url = new URL(value);
    if ((url.protocol === "https:" || url.protocol === "http:") && !url.username && !url.password) {
      return { kind: "website", url: url.href };
    }
  } catch {
    return null;
  }
  return null;
}

type MarkdownComponent = ComponentProps<typeof XMarkdown>["components"];
type LinkProps = {
  href?: string;
  children?: ReactNode;
  block?: boolean;
  className?: string;
  sessionId?: string;
  onOpen?: OpenTarget;
};

function isRemotePath(path: string): boolean {
  return /^\/(?!\/)[^\u0000-\u001f<>|]*$/.test(path) && !path.split("/").includes("..");
}

function WorkspaceLink({ href, children, sessionId, onOpen }: LinkProps) {
  const target = href ? websiteTarget(href) : null;
  if (href && sessionId && isRemotePath(href)) {
    return <RemotePathLink path={href} sessionId={sessionId} onOpen={onOpen}>{children}</RemotePathLink>;
  }
  return target && onOpen
    ? <a href={href} draggable={false} className="text-accent underline-offset-2 hover:underline"
        onClick={(event) => {
          event.preventDefault();
          const selection = window.getSelection();
          if (event.detail && selection && !selection.isCollapsed && selection.containsNode(event.currentTarget, true)) return;
          onOpen(target);
        }}>{children}</a>
    : <span>{children}</span>;
}

function UserMessageLinks({ text, onOpen }: { text: string; onOpen?: OpenTarget }) {
  if (!onOpen || !/https?:\/\/|www\./i.test(text)) return text;
  const result: ReactNode[] = [];
  let cursor = 0;
  for (const match of text.matchAll(/\b(?:https?:\/\/|www\.)[^\s<>"`，。！？；、]+/gi)) {
    const token = match[0].replace(/[.,;!?)\]）】]+$/, "");
    const url = selectedWebsite(token);
    if (!url) continue;
    result.push(text.slice(cursor, match.index), <WorkspaceLink key={match.index} href={url} onOpen={onOpen}>{token}</WorkspaceLink>);
    cursor = match.index! + token.length;
  }
  return <>{result}{text.slice(cursor)}</>;
}

function LinkedCode({ children, block, className, sessionId, onOpen }: LinkProps) {
  const path = !block && typeof children === "string" ? children.trim() : "";
  const url = /^(?:https?:\/\/|www\.)/i.test(path) ? selectedWebsite(path) : null;
  if (url && onOpen) return <code className={className}><WorkspaceLink href={url} onOpen={onOpen}>{children}</WorkspaceLink></code>;
  return (
    <code className={className}>
      {path && sessionId && isRemotePath(path) ? (
        <RemotePathLink path={path} sessionId={sessionId} onOpen={onOpen}>{children}</RemotePathLink>
      ) : children}
    </code>
  );
}

function isEmptyTableCell(node: ReactNode): boolean {
  if (node === null || node === undefined || typeof node === "boolean") return true;
  if (typeof node === "string") return node.trim().length === 0;
  if (Array.isArray(node)) return node.every(isEmptyTableCell);
  return false;
}

function ReplyTable({ children }: { children?: ReactNode }) {
  return (
    <div className="extreme-core-reply-table" data-testid="reply-table">
      <table>{children}</table>
    </div>
  );
}

/**
 * 普通 Markdown 表格单元格：
 * 空单元格（合法空值或缺失末列）保持 DOM 文本为空，只通过 `data-empty` 配合 CSS `::after`
 * 展示弱化占位「—」；这样拖选复制与复制原文都不会编造虚假字符。
 */
function ReplyTableCell({
  children,
  align,
}: {
  children?: ReactNode;
  align?: "left" | "center" | "right" | "justify" | "char";
}) {
  const empty = isEmptyTableCell(children);
  return (
    <td align={align} data-empty={empty ? "true" : undefined}>
      {empty ? null : children}
    </td>
  );
}

const workspaceComponents: MarkdownComponent = {
  a: WorkspaceLink,
  code: LinkedCode,
  pre: ReplyCodeBlock,
  table: ReplyTable,
  td: ReplyTableCell,
};

/**
 * 模型回复的净化配置。
 *
 * 回复里允许 Markdown，但**不允许**任何可能执行或外联的东西：
 * * `img` 禁掉 —— 外部图片会被自动加载，等于把用户 IP / 阅读行为发给第三方，
 *   也可能用来做"看不见的跟踪像素"；
 * * `script` / `iframe` / `object` 等一律禁止；
 * * `onerror` / `onload` / `onclick` 这类事件属性禁止；
 * * `style` 禁掉，避免回复里塞 `position: fixed` 盖住整个界面。
 */
const MARKDOWN_SANITIZE = {
  FORBID_TAGS: [
    "img",
    "script",
    "style",
    "iframe",
    "object",
    "embed",
    "video",
    "audio",
    "form",
    "input",
    "button",
  ],
  FORBID_ATTR: ["style", "onerror", "onload", "onclick", "onmouseover", "srcset"],
  ADD_ATTR: ["data-block"],
  ALLOW_DATA_ATTR: false,
};

/**
 * 一条消息。
 *
 * **props 里只放 `message` 对象本身**：`patchMessageIn` 只替换目标那条，其余
 * 消息的对象引用不变，所以流式时这一行之外的所有气泡都能被 memo 跳过 ——
 * 每帧 reconcile 的节点数从"整段对话"降到"一条"。
 */
const MessageRow = memo(function MessageRow({
  workspaceId,
  message: original,
  attachmentById,
  streaming,
  isLast = false,
  suppressWait = false,
  uncertainTaskId,
  task,
  stepTask,
  additionalTasks,
  plan,
  isPlanOwner = false,
  approvalByStep,
  sessionId,
  onPreview,
  onOpenWorkspaceTarget,
  onResumeTask,
  onOpenChanges,
  onDecideApproval,
  onOpenOutput,
  onQuote,
  onEdit,
  onRetryMessage,
  onResendMessage,
  onRestoreMessageToDraft,
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  workspaceId?: string | null;
  message: ExtremeMessage;
  attachmentById: Map<string, ExtremeAttachment>;
  streaming: boolean;
  /** 最后一条消息用于实时内容过渡和操作按钮显隐。 */
  isLast?: boolean;
  suppressWait?: boolean;
  uncertainTaskId?: string;
  task?: TaskCardModel;
  /** 这一轮命令所属的任务卡：步骤行按它解析状态与输出。 */
  stepTask?: TaskCardModel;
  additionalTasks?: Record<string, TaskCardModel>;
  plan?: { taskId: string; value: AgentPlan };
  /** 仅由归属该任务的那条助手消息承接计划未执行收束提示，避免同一任务重复展示。 */
  isPlanOwner?: boolean;
  /** `<taskId>:<stepIndex>` → 这一步挂起 / 已表态的审批。 */
  approvalByStep: Map<string, ApprovalEntry>;
  sessionId?: string;
  onPreview?: (artifact: TaskArtifact, sessionId: string) => void;
  onOpenWorkspaceTarget?: OpenTarget;
  onResumeTask?: (task: TaskCardModel) => void;
  /** 「查看实际变更」：在右栏打开这次运行的文件变更。 */
  onOpenChanges?: (task: TaskCardModel, changeId?: string) => void;
  /** 审批表态：按同一步骤的 taskId + callId 原地更新。 */
  onDecideApproval?: (entry: ApprovalEntry, allow: boolean) => void;
  /** 展开的命令：在右侧终端查看真实输出。 */
  onOpenOutput?: (taskId: string, stepId?: string) => void;
  onQuote?: (message: ExtremeMessage) => void;
  onEdit?: (message: ExtremeMessage) => void;
  /** 回复中断：用原问题重新跑一次。 */
  onRetryMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：原位重试发送（不动当前草稿，受理后才清失败状态）。 */
  onResendMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：仅把内容与附件引用恢复到输入框（不清除原消息失败状态）。 */
  onRestoreMessageToDraft?: (message: ExtremeMessage) => void;
  /** 点击结构化服务列表「详情」：在右栏打开该服务的详情标签。 */
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  /** 点击未适配服务的 AI 操作按钮：将意图交给 AI 走通用工具与权限流程。 */
  onAskServiceIntent?: (prompt: string) => unknown;
}) {
  const { t } = useTranslation();
  // 旧版本曾把停止占位写入正文，重放时只保留状态和真实片段。
  const message = useMemo(() => {
    if (original.role === "assistant" && isStopPlaceholder(original.text) &&
        (original.local || original.interrupted === "cancelled" || stepTask?.status === "cancelled")) {
      return { ...original, ...stoppedReplyPatch(original) };
    }
    return original;
  }, [original, stepTask?.status]);
  const mine = message.role === "user";
  const stopped = !mine && message.interrupted === "cancelled";
  const interruptReason = stopped ? null : message.interruptReason;
  const roundLimit = interruptReason?.match(/^(?:这次任务已经尝试了\s*|This task ran )(\d+)(?:\s*轮，仍未得出结论| rounds without reaching a conclusion)/i)?.[1];
  const inlineUserText = mine && Boolean(message.contextCards?.some(isInlineTextContext));
  const messageBody = inlineUserText ? messageWithInlineText(message) : message.text;
  const otherContextCards = message.contextCards?.filter((card) => !isInlineTextContext(card));
  const wideUserMessage = mine && (messageBody.length > 120 || messageBody.split("\n").length > 3);
  /** 这一轮记下了正文与步骤的顺序：按发生顺序内联渲染。 */
  const timeline = !mine && message.parts?.length ? message.parts : null;
  const inlineSteps = timeline
    ? hasStepParts(timeline) ||
      timeline.some((part) => part.kind === "question" || part.kind === "service-list" || part.kind === "database-card")
    : false;
  /**
   * 统一用稳定的片段 ID（与 `partsOf()` 一致：`text-${message.id}`）驱动 `TurnTimeline`：
   * 首个工具步骤到来时，上面的 `MarkdownBody` 不会卸载重建，前文完整留在原位置。
   */
  const assistantParts = useMemo<MessagePart[] | null>(() => {
    if (mine || message.local) return null;
    if (timeline) return timeline;
    if (!message.text) return null;
    return [{ kind: "text", id: `text-${message.id}`, text: message.text }];
  }, [mine, message.local, timeline, message.id, message.text]);
  /*
   * 还没有任何正文：给一个轻量占位，避免气泡突然出现又跳高度。
   * 有内联步骤时由步骤行 / 「正在整理结果」承担提示，不再重复。
   */
  /*
   * 本轮还在等模型：没有可见正文、也没有命令在跑。
   *
   * 只看 `!timeline` 不够 —— 先收到计划/空白增量时 timeline 已经有片段，
   * 但屏幕上什么都还没出现，用户只能干等。
   */
  const verbose = useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  const visibleText = timeline
    ? timeline.some(
        (part) =>
          part.kind === "text" &&
          hasVisibleProse(part.text, { verbose, phase: part.phase }),
      )
    : hasVisibleProse(message.text, { verbose });
  const hasSteps = timeline?.some((part) => part.kind === "step" && !part.internal) ?? false;
  const hasQuestion = timeline ? timeline.some((part) => part.kind === "question") : false;
  // 切回仍在运行的对话时，首屏已有的卡片按历史内容直接显示。
  const [initialServiceLists] = useState(() => {
    const ids = timeline?.flatMap((part) => part.kind === "service-list" ? [part.list.listId] : []);
    return ids?.length ? new Set(ids) : undefined;
  });
  const hasServiceList = timeline ? timeline.some((part) => part.kind === "service-list" || part.kind === "database-card") : false;
  const effectiveTask = stepTask ?? task;
  const effectiveTaskEnded = Boolean(effectiveTask && isTerminal(effectiveTask.status));
  /*
   * 补充发送后新起的那条回复：不看 `asking`（重进 / 切走再回来时它是 false），
   * 只要还没有任何内容就显示「正在处理」——否则用户会看到一个空气泡，
   * 不知道刚才那句补充到底有没有被受理。
   */
  const allowWait = !suppressWait && !effectiveTaskEnded && !message.interrupted;
  const awaitingReply =
    !mine &&
    Boolean(message.awaitingReply) &&
    !visibleText &&
    !hasSteps &&
    !hasQuestion &&
    !hasServiceList;
  const waiting =
    !message.interrupted && !effectiveTaskEnded && (awaitingReply ||
    (!mine && streaming && !visibleText && !hasSteps && !hasQuestion && !hasServiceList));
  const stoppedWithoutBody = stopped && !visibleText && !hasSteps && !hasQuestion && !hasServiceList;
  const activityShowsStop = task?.status === "cancelled" && isAgentActivity(task) && !inlineSteps && task.steps.length > 0;
  /** 本条回复曾在本会话里实时等待首字：首段气泡出现时给一次柔和渐入（历史回放不触发）。 */
  const seenLiveWaitRef = useRef(waiting);
  if (waiting) seenLiveWaitRef.current = true;
  /** 本条回复在本会话里处于实时尾部回合（流式或等待过）：用于识别「正在整理结果 → 终态正文一把到达」并柔和放出。 */
  const liveTurnRef = useRef(isLast && (streaming || waiting));
  if (isLast && (streaming || waiting)) liveTurnRef.current = true;
  const revealFresh = isLast && liveTurnRef.current;
  /** 首段回复的等待：200ms 后才出加载提示，正文/工具一开始就收起。 */
  const passiveWait = awaitingReply && (!streaming || isPendingSteer(message.steerPhase));
  const steerWaitLabel = message.steerPhase === "submitting" ? t("正在提交补充…")
    : message.steerPhase === "waiting" ? t("已补充给当前任务，等待当前步骤结束…")
    : t("正在处理…");
  const initialWaitLabelKey = resolveTurnWaitLabel({
    allowWait,
    streaming: streaming || awaitingReply,
    taskEnded: effectiveTaskEnded,
    hasActiveStep: false,
    hasOpenStepBatch: false,
    waitingQuestion: false,
    hasVisibleContent: false,
    plan: plan?.value,
    latestPartKind: null,
    runtimePhase: effectiveTask?.runtimePhase ?? null,
  });
  const thinking = useDelayedFlag(
    // The reply is mounted before the server assigns a task ID. Keep the same timer.
    waiting && allowWait && !passiveWait && Boolean(initialWaitLabelKey || awaitingReply),
    200,
    `${workspaceId ?? "none"}:${message.id}`,
  );
  const unfinishedPlan = useMemo(
    () =>
      !mine && isPlanOwner && plan
        ? summarizeUnfinishedPlan({
            plan: plan.value,
            streaming,
            taskEnded: effectiveTaskEnded || Boolean(message.interrupted),
            task: effectiveTask,
            interruptReason,
          })
        : null,
    [
      mine,
      isPlanOwner,
      plan,
      streaming,
      effectiveTaskEnded,
      message.interrupted,
      effectiveTask,
      interruptReason,
    ],
  );
  const canResumeUnfinished = Boolean(
    unfinishedPlan && effectiveTask && onResumeTask && canResumeFromCheckpoint(effectiveTask),
  );
  const resumeInterrupted = Boolean(
    !mine && !stopped && message.interrupted && effectiveTask && onResumeTask &&
      canResumeFromCheckpoint(effectiveTask),
  );
  const canRetryUnfinished = Boolean(
    unfinishedPlan &&
      !canResumeUnfinished &&
      onRetryMessage &&
      !message.interrupted,
  );
  /*
   * 气泡下的操作条：统一用项目的 `ExtremeIconButton` + `Tooltip`：
   * 模型回复「复制 / 引用」，自己发的「复制 / 编辑」；占位气泡没有正文，
   * 不给按钮。复制走项目剪贴板插件，失败会提示，不会假装成功。
   */
  const canAct = !waiting && !streaming && messageBody.trim().length > 0;
  const author = mine ? null : message.model ? `${t("模型")}：${message.model}` : null;
  const time = chatTime(message.createdAt, t);
  /**
   * 气泡上的文件条：**消息快照优先**。
   *
   * 快照是发送那一刻定下来的（名称 / 大小 / 远程路径），附件之后被移除、
   * 或者换到别的服务器回看历史都不会变；只有旧消息没有快照时才回查
   * 会话里的附件列表。
   */
  const sentFiles = useMemo(() => {
    if (message.attachmentSnapshot?.length) {
      return message.attachmentSnapshot.map((item) => ({
        id: item.id,
        name: item.name,
        size: item.size,
        path: item.path,
        remotePath: item.remotePath,
        uploadState: attachmentById.get(item.id)?.uploadState,
        stagedCleaned: attachmentById.get(item.id)?.stagedCleaned,
        integrity: attachmentById.get(item.id)?.integrity,
        text: attachmentById.get(item.id)?.text,
      }));
    }
    return (message.attachmentIds ?? [])
      .map((id) => attachmentById.get(id))
      .filter((item): item is NonNullable<typeof item> => Boolean(item))
      .map((item) => ({
        id: item.id,
        name: item.name,
        size: item.size,
        path: item.path,
        remotePath: item.remotePath,
        uploadState: item.uploadState,
        stagedCleaned: item.stagedCleaned,
        integrity: item.integrity,
        text: item.text,
      }));
  }, [message.attachmentSnapshot, message.attachmentIds, attachmentById]);

  return (
    <div
      data-role={message.role}
      data-message-id={message.id}
      className={cn("group/msg flex min-w-0 flex-col gap-1.5", mine ? "items-end" : "items-start")}
    >
      {/*
       * 随这条消息发出的附件：发完就从输入区挪到这里。
       *
       * **优先读消息上的快照**（发送那一刻定下来的名称 / 大小 / 路径）：
       * 附件之后被移除、或换到别的服务器回看历史，气泡上仍然是当时发出去的
       * 那个文件；快照没有的老消息才退回会话里的附件列表。
       */}
      {mine && sentFiles.length > 0 && (
        <div className="flex max-w-[82%] flex-wrap justify-end gap-1.5">
          {sentFiles.map((item) => {
            const uploaded = item.uploadState === "uploaded" || item.uploadState === "deployed";
            const rawPreview = item.text?.trim();
            const previewText = rawPreview
              ? rawPreview.length > 1600
                ? `${rawPreview.slice(0, 1600)}…`
                : rawPreview
              : "";
            const pill = (
              <span
                className="flex max-w-[240px] items-center gap-1.5 rounded-full px-2.5 py-1 text-11"
                style={{
                  background: EC.surfaceRaised,
                  border: `1px solid ${EC.border}`,
                  color: EC.fg,
                }}
                title={previewText ? undefined : (item.remotePath ?? item.path ?? item.name)}
              >
                <FileKindIcon name={item.name} size={13} />
                <span className="truncate">{item.name}</span>
                <span className="shrink-0" style={{ color: EC.fgSubtle }}>
                  {formatSize(item.size)}
                </span>
                {uploaded && (
                  <span className="flex shrink-0 items-center gap-1">
                    <span style={{ color: EC.accent }}>{t("已上传")}</span>
                    {/* 已上传 ≠ 内容已校验：两者分开显示。 */}
                    <IntegrityBadge integrity={item.integrity} />
                  </span>
                )}
                {/* 暂存副本可能被清理：历史里保留名称与这个状态，不装作还在。 */}
                {(item.uploadState === "cleaned" || item.stagedCleaned) && (
                  <span className="shrink-0 text-fg-subtle">{t("暂存已清理")}</span>
                )}
              </span>
            );
            return previewText ? (
              <Tooltip
                key={item.id}
                label={<span className="extreme-context-tooltip-text">{previewText}</span>}
                className="extreme-context-tooltip"
              >
                {pill}
              </Tooltip>
            ) : (
              <span key={item.id}>{pill}</span>
            );
          })}
        </div>
      )}
      {mine && Boolean(otherContextCards?.length) && (
        <div className="flex max-w-[82%] flex-wrap justify-end gap-1.5">
          {otherContextCards?.map((card, index) => (
            <ComposerContextCard
              key={`${card.kind}:${index}:${card.label}`}
              kind={card.kind}
              label={card.label}
              text={card.text}
            />
          ))}
        </div>
      )}
      {waiting ? (
        passiveWait && allowWait ? (
          <p className="extreme-core-reply-wait text-12 text-fg-muted" role="status">
            <ChatStatusMark status={message.steerPhase === "waiting" ? "pending" : "running"} />
            {steerWaitLabel}
          </p>
        ) : thinking ? (
          <div
            className="extreme-core-reply-wait extreme-core-turn-stage"
            role="status"
            data-testid="extreme-thinking"
          >
            <ReplyLoader
              task={effectiveTask}
              thinking={!awaitingReply && initialWaitLabelKey === "正在思考"}
              label={
                awaitingReply
                  ? message.steerPhase === "applied"
                    ? t("已应用，正在处理…")
                    : steerWaitLabel
                  : t(initialWaitLabelKey ?? "正在思考")
              }
            />
            {!awaitingReply && <WaitDuration key={message.id}
              reason={initialWaitLabelKey === "正在思考" ? t("等待模型返回") : t("等待进度更新")} />}
          </div>
        ) : null
      ) : !mine && message.local && message.automation ? (
        <div id={`extreme-message-${message.id}`} className="w-full min-w-0">
          <AutomationChatCard message={message} />
        </div>
      ) : stoppedWithoutBody ? null : mine &&
        !messageBody.trim() &&
        (sentFiles.length > 0 || (message.contextCards?.length ?? 0) > 0) ? null : (
        <div
          id={`extreme-message-${message.id}`}
          className={cn(
            "extreme-core-message min-w-0",
            mine ? "extreme-core-message-user" : message.local ? "extreme-core-message-notice" : "extreme-core-message-reply",
            !mine && !message.local && seenLiveWaitRef.current && "extreme-core-reply-enter",
            wideUserMessage && "extreme-core-message-user-wide",
          )}
        >
          {mine ? (
            inlineUserText || wideUserMessage ? (
              <CollapsedMessageText text={messageBody}>
                <UserMessageLinks text={messageBody} onOpen={onOpenWorkspaceTarget} />
              </CollapsedMessageText>
            ) : (
              <span className="min-w-0 max-w-full">
                <UserMessageLinks text={messageBody} onOpen={onOpenWorkspaceTarget} />
              </span>
            )
          ) : assistantParts ? (
            <TurnTimeline
              workspaceId={workspaceId}
              messageId={message.id}
              parts={assistantParts}
              streaming={streaming}
              allowWait={allowWait}
              uncertainTaskId={uncertainTaskId}
              revealFresh={revealFresh}
              initialServiceLists={initialServiceLists}
              stepTask={stepTask}
              approvalByStep={approvalByStep}
              sessionId={sessionId}
              onOpen={onOpenWorkspaceTarget}
              onDecideApproval={onDecideApproval}
              onOpenOutput={onOpenOutput}
              plan={plan}
              additionalTasks={additionalTasks}
              onOpenChanges={onOpenChanges}
              onOpenServiceDetail={onOpenServiceDetail}
              onAskServiceIntent={onAskServiceIntent}
            />
          ) : (
            <MarkdownBody
              content={message.text}
              streaming={streaming}
              revealFresh={revealFresh}
              sessionId={sessionId}
              onOpen={onOpenWorkspaceTarget}
            />
          )}
        </div>
      )}
      {/*
       * 回复中断：正文保留在上面，这里只补一行**状态与重试入口**。
       *
       * 用户可能已经看完一大半内容，把气泡删掉等于"回答凭空消失"；切走再
       * 回来这一行也还在（它写在消息上，不是临时状态）。
       */}
      {stopped && !activityShowsStop && (
        <div
          id={stoppedWithoutBody ? `extreme-message-${message.id}` : undefined}
          role="status"
          data-testid="extreme-message-interrupted"
          data-interrupted="cancelled"
          className="inline-flex items-center gap-2 px-2 py-1 text-12 leading-5 text-fg-subtle"
        >
          <span aria-hidden="true" className="size-2 shrink-0 rounded-[2px] bg-current opacity-65" />
          {t("已停止")}
        </div>
      )}
      {!mine && !stopped && message.interrupted && (
        <div
          data-testid="extreme-message-interrupted"
          data-interrupted={message.interrupted}
          className="flex max-w-[min(100%,36rem)] flex-wrap items-center justify-center gap-x-2 gap-y-1 self-center rounded-md border border-warning/40 bg-warning/10 px-3 py-1.5 text-center text-11 text-warning"
        >
          <span className="min-w-0 text-balance [overflow-wrap:anywhere]">
            {roundLimit ? t("已达到 {{n}} 轮执行上限。请核对已有结果，再决定是否继续。", { n: roundLimit })
              : hasInsufficientBalance(interruptReason)
                ? t("模型账户余额不足，请充值后重试。")
                : t("回复中断")}
            {unfinishedPlan && " · " + t("还有 {{count}} 步未完成", { count: unfinishedPlan.count })}
          </span>
          {resumeInterrupted && effectiveTask && onResumeTask ? (
            <button type="button" className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onResumeTask(effectiveTask)}>{roundLimit ? t("从检查点继续") : t("重试")}</button>
          ) : onRetryMessage && (
            <button
              type="button"
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onRetryMessage(message)}
            >
              {t("重试")}
            </button>
          )}
        </div>
      )}
      {!mine && (!message.interrupted || stopped) && unfinishedPlan && (
        <div
          data-testid="extreme-plan-incomplete"
          className="flex max-w-[min(100%,36rem)] flex-wrap items-center justify-center gap-x-2 gap-y-1 self-center rounded-md border border-warning/40 bg-warning/10 px-3 py-1.5 text-center text-11 text-warning"
        >
          <span className="min-w-0 text-balance [overflow-wrap:anywhere]">
            {t(unfinishedPlan.attempted ? "本轮结束，{{count}} 个计划步骤尚未完成" : "本轮已结束，尚有 {{count}} 步未执行", { count: unfinishedPlan.count })}
            {unfinishedPlan.reason &&
            unfinishedPlan.reason !== interruptReason?.trim() &&
            !(stopped && isStopPlaceholder(unfinishedPlan.reason))
              ? `：${modelErrorLabel(unfinishedPlan.reason, t)}`
              : ""}
          </span>
          {canResumeUnfinished && effectiveTask && onResumeTask && (
            <button
              type="button"
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onResumeTask(effectiveTask)}
            >
              {t("继续执行")}
            </button>
          )}
          {canRetryUnfinished && onRetryMessage && (
            <button
              type="button"
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onRetryMessage(message)}
            >
              {t("重试")}
            </button>
          )}
        </div>
      )}
      {/* 自己那句没送到后端：正文还在，旁边给出重试与恢复到输入框入口（不静默丢弃）。 */}
      {mine && message.deliveryError && (
        <div
          data-testid="extreme-message-undelivered"
          className="flex max-w-[78%] flex-wrap items-center gap-2 rounded-md border border-danger/40 bg-danger/10 px-2 py-1 text-11 text-danger"
        >
          <span className="min-w-0">
            {t("没有送达")}：{message.deliveryError}
          </span>
          {onResendMessage && (
            <button
              type="button"
              data-testid="extreme-message-retry-send"
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onResendMessage(message)}
            >
              {t("重试")}
            </button>
          )}
          {onRestoreMessageToDraft && (
            <button
              type="button"
              data-testid="extreme-message-restore-draft"
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onRestoreMessageToDraft(inlineUserText ? { ...message, text: messageBody } : message)}
            >
              {t("恢复到输入框")}
            </button>
          )}
        </div>
      )}
      {/* Codex 式轻尾栏：用户消息悬停才显操作与时间；回复操作在左、模型与时间轻置右侧。 */}
      {!waiting && !stoppedWithoutBody && (author || time || canAct) && (
        <div
          className={cn(
            "extreme-core-message-meta flex min-w-0 items-center gap-1.5 transition-opacity duration-200",
            !mine && !message.local && "self-stretch",
            streaming
              ? "opacity-0"
              : mine
                ? "flex-row-reverse opacity-0 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100"
                : !isLast && "opacity-75 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100",
          )}
        >
          {canAct && (
            <div
              className={cn(
                "extreme-core-actions flex shrink-0 items-center gap-0.5 transition-opacity duration-150",
                !mine && !isLast && "opacity-0 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100",
              )}
            >
              <ExtremeIconButton
                label={t("复制")}
                icon={Copy}
                onClick={() => void copyTextWithFeedback(messageBody)}
              />
              {mine ? (
                <ExtremeIconButton
                  label={t("编辑")}
                  icon={Pencil}
                  onClick={() => onEdit?.(inlineUserText ? { ...message, text: messageBody } : message)}
                />
              ) : message.local ? null : (
                <ExtremeIconButton
                  label={t("引用")}
                  icon={Quote}
                  onClick={() => onQuote?.(message)}
                />
              )}
            </div>
          )}
          {(author || time) && (
            <span
              className={cn(
                "inline-flex min-w-0 items-center gap-1.5 px-0.5 text-10 tabular-nums",
                !mine && !message.local && "ms-auto text-end",
              )}
              style={{ color: EC.fgSubtle }}
            >
              {author && <span className="min-w-0 [overflow-wrap:anywhere]">{author}</span>}
              {author && time && <span aria-hidden="true" className="shrink-0 opacity-50">·</span>}
              {time && <span className="shrink-0 whitespace-nowrap">{time}</span>}
            </span>
          )}
        </div>
      )}
      {task && (
        isAgentActivity(task)
          ? (
            /*
             * 有内联顺序时步骤已经画在正文之间：这里只保留产物、执行结果与
             * 「查看实际变更 / 继续执行」这些入口，不再重复一份步骤列表。
             */
            <MemoAgentActivity
              task={task}
              /*
               * 有内联步骤 = 步骤已经画在正文之间，不再重复整块折叠卡。
               * 正在等第一句话（还没有步骤）时也只留产物 / 执行结果这类
               * 入口，不用「正在分析请求」再抢一个阶段提示。
               */
              hideSteps={inlineSteps || (streaming && task.steps.length === 0)}
              hideResume={canResumeUnfinished || resumeInterrupted}
              onPreview={onPreview}
              onOpenTarget={onOpenWorkspaceTarget}
              onResume={onResumeTask}
              onOpenChanges={onOpenChanges}
            />
          )
          : (
            <div className="w-full max-w-[560px]">
              <MemoTaskCardView
                task={task}
                onPreview={onPreview}
                onResume={onResumeTask}
              />
            </div>
          )
      )}
    </div>
  );
});

/**
 * 对话气泡列表。
 *
 * * **用户消息**是纯文本 —— 用户写什么就显示什么，不做 Markdown 解释；
 * * **模型回复**走 `XMarkdown`，已定稿的块与还在长的尾巴分开渲染
 *   （见 `stream-markdown.ts`），长回复不会整篇重排。
 *
 * 排版样式在 `extreme-core.css` 的 `.extreme-core-markdown` 里，全部用
 * `--fg` / `--surface-*` / `--line` 这些 token，深浅主题都对。
 */
export const MessageList = memo(function MessageList({
  messages,
  asking,
  activeTaskId,
  suppressWait = false,
  uncertainTaskId,
  workspaceId,
  scrollRef,
  stickRef,
  windowControllerRef,
  onWindowStats,
  tasks = {},
  attachments = [],
  approvals,
  onPreview,
  sessionId,
  onOpenWorkspaceTarget,
  onResumeTask,
  onOpenChanges,
  onDecideApproval,
  onOpenOutput,
  onQuote,
  onEdit,
  onRetryMessage,
  onResendMessage,
  onRestoreMessageToDraft,
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  messages: ExtremeMessage[];
  asking: boolean;
  activeTaskId?: string;
  suppressWait?: boolean;
  uncertainTaskId?: string;
  /** 当前对话 ID：用于切换对话时重置窗口化测量缓存与预加载状态。 */
  workspaceId?: string | null;
  /** 外层聊天滚动容器引用：长对话时用于驱动双向懒加载、预加载与锚点补偿。 */
  scrollRef?: RefObject<HTMLDivElement | null>;
  /** 贴底意图引用：新消息追加时决定是否自动跟进末尾窗口。 */
  stickRef?: RefObject<boolean>;
  /** 暴露给时间轴/步骤定位的跳转控制器（把未挂载轮次瞬间切入 DOM）。 */
  windowControllerRef?: RefObject<MessageWindowController | null>;
  /** 窗口统计回调（供压测 Demo 与诊断使用）。 */
  onWindowStats?: (stats: MessageWindowStats) => void;
  /** 会话里的附件：按 `message.attachmentIds` 解析成气泡上的文件条。 */
  attachments?: ExtremeAttachment[];
  /** 按 taskId 索引的任务卡：挂在发起它的那条消息下面。 */
  tasks?: Record<string, TaskCardModel>;
  /** 挂起中的审批：贴在对应步骤上，不再单独占一条确认栏。 */
  approvals?: Record<string, ApprovalEntry>;
  onPreview?: (artifact: TaskArtifact, sessionId: string) => void;
  sessionId?: string;
  onOpenWorkspaceTarget?: OpenTarget;
  /** 从检查点恢复中断 / 失败的任务。 */
  onResumeTask?: (task: TaskCardModel) => void;
  /** 「查看实际变更」：在右栏打开这次运行的文件变更。 */
  onOpenChanges?: (task: TaskCardModel, changeId?: string) => void;
  /** 审批表态（允许 / 拒绝）：原地更新同一步骤的状态。 */
  onDecideApproval?: (allow: boolean, callId: string, taskId: string) => void;
  /** 展开的命令：在右侧终端查看。 */
  onOpenOutput?: (taskId: string, stepId?: string) => void;
  /** 引用这条回复：把原文带进输入框，接着问。 */
  onQuote?: (message: ExtremeMessage) => void;
  /** 编辑自己发过的那句：把原文回填输入框重写。 */
  onEdit?: (message: ExtremeMessage) => void;
  /** 回复中断：用原问题重新跑一次。 */
  onRetryMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：原位重试发送（不动当前草稿，受理后才清失败状态）。 */
  onResendMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：仅把内容与附件引用恢复到输入框（不清除原消息失败状态）。 */
  onRestoreMessageToDraft?: (message: ExtremeMessage) => void;
  /** 点击结构化服务列表「详情」：在右栏打开「服务详情」。 */
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  /** 点击未适配服务的 AI 操作按钮：将意图交给 AI 走通用工具与权限流程。 */
  onAskServiceIntent?: (prompt: string) => unknown;
}) {
  const attachmentById = useMemo(
    () => new Map(attachments.map((item) => [item.id, item])),
    [attachments],
  );
  /**
   * 审批按**步骤**索引。
   *
   * 同一步骤可能留着一条已拒绝的旧记录、又挂起一条新的：未关闭的优先。
   */
  const approvalByStep = useMemo(() => {
    const map = new Map<string, ApprovalEntry>();
    for (const entry of Object.values(approvals ?? {})) {
      const key = `${entry.approval.taskId}:${entry.approval.stepIndex}`;
      const known = map.get(key);
      if (!known || (known.closed && !entry.closed)) map.set(key, entry);
    }
    return map;
  }, [approvals]);
  /*
   * 父组件的回调有的是 `useCallback`，有的依赖草稿（每敲一个字就换一份）。
   * 这里统一转成稳定引用，否则 `MessageRow` 的 memo 永远命中不了。
   */
  const handlers = useRef({
    onPreview,
    onOpenWorkspaceTarget,
    onResumeTask,
    onOpenChanges,
    onDecideApproval,
    onOpenOutput,
    onQuote,
    onEdit,
    onRetryMessage,
    onResendMessage,
    onRestoreMessageToDraft,
    onOpenServiceDetail,
    onAskServiceIntent,
  });
  handlers.current = {
    onPreview,
    onOpenWorkspaceTarget,
    onResumeTask,
    onOpenChanges,
    onDecideApproval,
    onOpenOutput,
    onQuote,
    onEdit,
    onRetryMessage,
    onResendMessage,
    onRestoreMessageToDraft,
    onOpenServiceDetail,
    onAskServiceIntent,
  };
  const preview = useCallback(
    (artifact: TaskArtifact, id: string) => handlers.current.onPreview?.(artifact, id),
    [],
  );
  const openTarget = useCallback(
    (target: WorkspaceTarget) => handlers.current.onOpenWorkspaceTarget?.(target),
    [],
  );
  const resumeTask = useCallback(
    (task: TaskCardModel) => handlers.current.onResumeTask?.(task),
    [],
  );
  const openChanges = useCallback(
    (task: TaskCardModel, changeId?: string) => handlers.current.onOpenChanges?.(task, changeId),
    [],
  );
  const decideApproval = useCallback(
    (entry: ApprovalEntry, allow: boolean) =>
      handlers.current.onDecideApproval?.(
        allow,
        entry.approval.callId,
        entry.approval.taskId,
      ),
    [],
  );
  const openOutput = useCallback((taskId: string, stepId?: string) => handlers.current.onOpenOutput?.(taskId, stepId), []);
  const plansByTask = useMemo(() => {
    const indexed = new Map<string, { taskId: string; value: AgentPlan }>();
    for (const message of messages) {
      if (!message.parts) continue;
      for (const part of message.parts) {
        if (part.kind !== "plan") continue;
        const prior = indexed.get(part.taskId)?.value;
        if (!prior || part.plan.revision > prior.revision ||
          (part.plan.revision === prior.revision && part.plan.updatedAt >= prior.updatedAt)) {
          const linkedTask = tasks[part.taskId];
          const ended = Boolean(linkedTask && isTerminal(linkedTask.status));
          indexed.set(part.taskId, {
            taskId: part.taskId,
            value: syncPlanWithSteps(part.plan, linkedTask?.steps, ended),
          });
        }
      }
    }
    return indexed;
  }, [messages, tasks]);
  const streamingReply = useMemo(() => {
    if (!asking) return undefined;
    for (let index = messages.length - 1; index >= 0; index--) {
      const message = messages[index];
      if (message.role === "assistant" && !message.local && !isPendingSteer(message.steerPhase) &&
          (!activeTaskId || message.taskId === activeTaskId)) return message;
    }
    return undefined;
  }, [messages, asking, activeTaskId]);
  const quote = useCallback((message: ExtremeMessage) => handlers.current.onQuote?.(message), []);
  const edit = useCallback((message: ExtremeMessage) => handlers.current.onEdit?.(message), []);
  const retry = useCallback(
    (message: ExtremeMessage) => handlers.current.onRetryMessage?.(message),
    [],
  );
  const resend = useCallback(
    (message: ExtremeMessage) => handlers.current.onResendMessage?.(message),
    [],
  );
  const restoreToDraft = useCallback(
    (message: ExtremeMessage) => handlers.current.onRestoreMessageToDraft?.(message),
    [],
  );
  const openServiceDetail = useCallback(
    (item: ServiceListItem) => handlers.current.onOpenServiceDetail?.(item),
    [],
  );
  const askServiceIntent = useCallback(
    (prompt: string) => handlers.current.onAskServiceIntent?.(prompt),
    [],
  );

  const turnsCacheRef = useRef<{
    messages: ExtremeMessage[];
    turns: MessageTurn[];
    linked: Set<string>;
    owner: Map<string, string>;
  } | null>(null);

  const { linked, owner, turns } = useMemo(() => {
    const prev = turnsCacheRef.current;
    const nextTurns = groupMessagesIntoTurns(messages, prev);
    // 流式快路径：仅最后一条消息正文变化且 taskId 未变时直接复用 linked / owner，避免每帧扫 10,000 条。
    if (
      prev &&
      messages.length === prev.messages.length &&
      messages.length >= 2 &&
      messages[0] === prev.messages[0] &&
      messages[messages.length - 2] === prev.messages[messages.length - 2] &&
      messages[messages.length - 1].taskId === prev.messages[messages.length - 1].taskId
    ) {
      const result = {
        linked: prev.linked,
        owner: prev.owner,
        turns: nextTurns,
      };
      turnsCacheRef.current = { messages, ...result };
      return result;
    }
    const linkedIds = new Set<string>();
    const ownerMap = new Map<string, string>();
    for (let i = 0; i < messages.length; i += 1) {
      const message = messages[i];
      if (!message.taskId) continue;
      linkedIds.add(message.taskId);
      const current = ownerMap.get(message.taskId);
      if (!current || message.role === "assistant") ownerMap.set(message.taskId, message.id);
    }
    const result = {
      linked: linkedIds,
      owner: ownerMap,
      turns: nextTurns,
    };
    turnsCacheRef.current = { messages, ...result };
    return result;
  }, [messages]);
  /** 没有对应消息的任务（例如直接由按钮发起）统一排在对话末尾。 */
  const orphans = useMemo(
    () => Object.values(tasks).filter((task) => !linked.has(task.id)),
    [tasks, linked],
  );

  const {
    windowed,
    range,
    visibleTurns,
    topSpacerPx,
    bottomSpacerPx,
    totalTurns,
    listRef,
    getTurnRef,
  } = useMessageWindow({
    turns,
    totalMessages: messages.length,
    workspaceId,
    scrollRef,
    stickRef,
    controllerRef: windowControllerRef,
    onStatsChange: onWindowStats,
  });

  const atTail = !windowed || range.end >= totalTurns;

  return (
    <>
      <div
        ref={listRef}
        className="extreme-core-messages"
        data-windowed={windowed ? "true" : undefined}
        data-rendered-turns={visibleTurns.length}
        data-total-turns={totalTurns}
      >
        {windowed && topSpacerPx > 0 && (
          <div
            data-testid="extreme-messages-top-spacer"
            aria-hidden="true"
            style={{ height: topSpacerPx, flexShrink: 0 }}
          />
        )}
        {visibleTurns.map((turn) => (
          <div
            className="extreme-core-turn"
            data-chat-turn={turn.key}
            key={turn.key}
            ref={windowed ? getTurnRef(turn.key) : undefined}
          >
            {turn.messages.map(({ message, index }) => {
              const task =
                message.taskId && owner.get(message.taskId) === message.id
                  ? tasks[message.taskId]
                  : undefined;
              /*
               * 步骤行只认**这条消息片段里的 taskId**：旧记录的任务卡挂在用户消息
               * 上，回复上的命令仍要能读到状态。按单个任务卡传入而不是整个 tasks
               * 对象，纯文字的历史气泡在别的任务刷新时仍可被 memo 跳过。
               */
              const operationTaskIds = message.parts ? new Set(message.parts.flatMap((part) => part.kind === "step" ? [part.taskId] : [])) : undefined;
              const planTaskId = message.parts?.find((part) => part.kind === "plan")?.taskId;
              const stepTaskId = operationTaskIds?.values().next().value ?? message.taskId ?? planTaskId;
              const stepTask = stepTaskId ? tasks[stepTaskId] : undefined;
              // 本轮流式回复按任务归属确定，排队的补充消息不会抢走进度。
              const streaming = asking && message === streamingReply;
              return (
                <MessageRow
                  key={message.id}
                  workspaceId={workspaceId}
                  message={message}
                  attachmentById={attachmentById}
                  streaming={streaming}
                  suppressWait={suppressWait}
                  uncertainTaskId={uncertainTaskId === message.taskId || operationTaskIds?.has(uncertainTaskId ?? "") ? uncertainTaskId : undefined}
                  isLast={index === messages.length - 1}
                  task={task}
                  stepTask={stepTask}
                  additionalTasks={operationTaskIds && operationTaskIds.size > 1 ? tasks : undefined}
                  plan={stepTaskId ? plansByTask.get(stepTaskId) : undefined}
                  isPlanOwner={Boolean(
                    stepTaskId &&
                      plansByTask.has(stepTaskId) &&
                      (owner.get(stepTaskId) === message.id || !owner.has(stepTaskId)),
                  )}
                  approvalByStep={approvalByStep}
                  sessionId={sessionId}
                  onPreview={preview}
                  onOpenWorkspaceTarget={openTarget}
                  onResumeTask={onResumeTask ? resumeTask : undefined}
                  onOpenChanges={openChanges}
                  onDecideApproval={decideApproval}
                  onOpenOutput={onOpenOutput ? openOutput : undefined}
                  onQuote={quote}
                  onEdit={edit}
                  onRetryMessage={onRetryMessage ? retry : undefined}
                  onResendMessage={resend}
                  onRestoreMessageToDraft={onRestoreMessageToDraft ? restoreToDraft : undefined}
                  onOpenServiceDetail={openServiceDetail}
                  onAskServiceIntent={onAskServiceIntent ? askServiceIntent : undefined}
                />
              );
            })}
          </div>
        ))}
        {windowed && bottomSpacerPx > 0 && (
          <div
            data-testid="extreme-messages-bottom-spacer"
            aria-hidden="true"
            style={{ height: bottomSpacerPx, flexShrink: 0 }}
          />
        )}
        {atTail &&
          orphans.map((task) =>
            isAgentActivity(task) ? (
              <MemoAgentActivity
                key={task.id}
                task={task}
                onPreview={preview}
                onOpenTarget={openTarget}
                onResume={resumeTask}
                onOpenChanges={openChanges}
              />
            ) : (
              <div key={task.id} className="max-w-[560px]">
                <MemoTaskCardView
                  task={task}
                  onPreview={preview}
                  onResume={resumeTask}
                />
              </div>
            ),
          )}
      </div>
    </>
  );
});
