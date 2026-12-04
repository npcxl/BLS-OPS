import { XMarkdown } from "@ant-design/x-markdown";
import {
  isValidElement,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { Check, Copy, FileArchive, Pencil, Quote } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { formatSize } from "@/lib/format";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import LatticeLoader from "@/components/reactbits/LatticeLoader";
import { AgentActivity, isAgentActivity } from "./AgentActivity";
import { AgentStepRun, type AgentStepItem } from "./AgentStepRow";
import { chatTime, durationText } from "./format-time";
import { QuestionCard } from "./QuestionCard";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { ServiceListCard } from "./ServiceListCard";
import { stripDuplicateServiceTables } from "./service-list-dedup";
import {
  hasStepParts,
  type MessageNotePart,
  type MessagePart,
  type MessageQuestionPart,
  type MessageServiceListPart,
  type MessageTextPart,
} from "./message-parts";
import type { ServiceListItem } from "@/api/types/agent";
import { splitStreamingMarkdown } from "./stream-markdown";
import {
  alignToGraphemeBoundary,
  commonPrefixLength,
  computeRevealStep,
  healStreamingTail,
  INITIAL_CHUNK_INTERVAL_MS,
  updateChunkInterval,
} from "./stream-reveal";
import { EC } from "./theme";
import type { ApprovalEntry } from "./view/types";
import { TaskCardView } from "./TaskCardView";
import { isTerminal } from "./task";
import type { TaskArtifact, TaskCardModel } from "./task-view";
import type { WorkspaceTarget } from "./RemoteWorkspacePanel";
import { RemotePathLink, type OpenTarget } from "./RemotePathLink";
import { ExtremeIconButton } from "./ExtremeIconButton";
import { IntegrityBadge } from "./IntegrityBadge";

/** A compact, non-interactive copy shown only after the original scrolls away. */
function StickyTurnPreview({ message }: { message: ExtremeMessage }) {
  const markerRef = useRef<HTMLSpanElement>(null);
  const [past, setPast] = useState(false);
  useEffect(() => {
    const marker = markerRef.current;
    const root = marker?.closest<HTMLElement>(".extreme-core-chat");
    const original = marker?.parentElement?.querySelector<HTMLElement>(':scope > [data-role="user"]');
    if (!original || !root || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => {
      const top = entry.rootBounds?.top ?? root.getBoundingClientRect().top + 28;
      setPast(entry.boundingClientRect.bottom <= top);
    }, { root, rootMargin: "-28px 0px 0px 0px", threshold: 0 });
    observer.observe(original);
    return () => observer.disconnect();
  }, []);
  const wide = Array.from(message.text).length > 120 || message.text.split("\n").length > 3;
  return (
    <>
      <span ref={markerRef} className="extreme-core-turn-marker" aria-hidden="true" />
      <div className="extreme-core-turn-preview" data-past={past ? "true" : "false"} aria-hidden="true">
        <div className={cn("extreme-core-message-user", "extreme-core-turn-preview-text", wide && "extreme-core-message-user-wide")}>
          {message.text}
        </div>
      </div>
    </>
  );
}

/**
 * **已定稿**的那半段 Markdown。
 *
 * 流式正文以空行 / 闭合代码块为界切成两半：前面交给它（只在越过边界时重解析
 * 一次），后面那截还在长的按纯文本显示。这样一条 20 KB 的回复不会再每来一个
 * 字就整篇重排一遍。
 */
/**
 * 关闭 XMarkdown 对 table / th / td 的内置默认样式：
 * `@ant-design/x-markdown` 默认以 (0,3,2) 高优先级给 `table` 注入
 * `display: block; width: max-content; max-width: 100%; overflow: auto`，
 * 会把外层 `.extreme-core-reply-table` 的横向滚动拆成双层滚动并截断/挤窄末列。
 */
const MARKDOWN_DISABLED_STYLES: ComponentProps<typeof XMarkdown>["disableDefaultStyles"] = [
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
    fadeDuration: 200,
    easing: "cubic-bezier(0.22, 1, 0.36, 1)",
    splitBy: "sentence",
  },
};

const LARGE_TAIL_THROTTLE_CHARS = 6000;
const LARGE_TAIL_THROTTLE_MS = 60;

function isReducedMotionActive(): boolean {
  if (typeof document !== "undefined") {
    const root = document.querySelector(".extreme-core");
    if (root?.getAttribute("data-motion") === "reduced") return true;
  }
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  }
  return false;
}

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

  const activeContent = isLarge ? throttled : content;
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
  sessionId,
  onOpen,
}: {
  content: string;
  streaming: boolean;
  sessionId?: string;
  onOpen?: OpenTarget;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [visibleContent, setVisibleContent] = useState(() => (streaming ? "" : content));
  const [draining, setDraining] = useState(false);
  const displayed = useRef(visibleContent);
  const target = useRef(content);
  const streamingRef = useRef(streaming);
  const drainingRef = useRef(draining);
  const streamedLiveRef = useRef(false);
  const chunkIntervalRef = useRef(INITIAL_CHUNK_INTERVAL_MS);
  const lastChunkAtRef = useRef<number | null>(null);
  const prevLenRef = useRef(content.length);
  const creditRef = useRef(0);
  const frameRef = useRef<number | null>(null);
  const lastFrameAtRef = useRef<number | null>(null);

  if (streaming && content.length > prevLenRef.current) {
    const now = typeof performance !== "undefined" ? performance.now() : Date.now();
    if (lastChunkAtRef.current !== null) {
      chunkIntervalRef.current = updateChunkInterval(
        chunkIntervalRef.current,
        now - lastChunkAtRef.current,
      );
    }
    lastChunkAtRef.current = now;
  }
  prevLenRef.current = content.length;

  target.current = content;
  streamingRef.current = streaming;
  drainingRef.current = draining;

  const stopLoop = useCallback(() => {
    if (frameRef.current !== null) {
      cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    lastFrameAtRef.current = null;
  }, []);

  const tick = useCallback((time: number) => {
    frameRef.current = null;
    const isStreaming = streamingRef.current;
    const isDraining = drainingRef.current;
    if (!isStreaming && !isDraining) {
      lastFrameAtRef.current = null;
      return;
    }

    const goal = target.current;
    let shown = displayed.current;

    if (!goal.startsWith(shown)) {
      const shared = commonPrefixLength(shown, goal);
      if (shared === goal.length || (shown.length > 0 && shared < shown.length * 0.5)) {
        shown = goal;
        displayed.current = shown;
        creditRef.current = 0;
        setVisibleContent(shown);
      } else {
        shown = goal.slice(0, shared);
        displayed.current = shown;
        setVisibleContent(shown);
      }
    }

    const remaining = goal.length - shown.length;
    if (remaining <= 0) {
      creditRef.current = 0;
      lastFrameAtRef.current = null;
      if (isDraining) {
        drainingRef.current = false;
        setDraining(false);
      }
      return;
    }

    const previous = lastFrameAtRef.current ?? time - 16;
    const deltaMs = Math.max(4, time - previous);
    lastFrameAtRef.current = time;

    const step = computeRevealStep({
      remaining,
      deltaMs,
      chunkIntervalMs: chunkIntervalRef.current,
      draining: isDraining,
      credit: creditRef.current,
    });
    creditRef.current = step.credit;

    if (step.advance > 0) {
      const rawEnd = shown.length + step.advance;
      const alignedEnd = rawEnd >= goal.length ? goal.length : alignToGraphemeBoundary(goal, rawEnd);
      if (alignedEnd > shown.length) {
        if (isStreaming) streamedLiveRef.current = true;
        shown = goal.slice(0, alignedEnd);
        displayed.current = shown;
        setVisibleContent(shown);
      }
    }

    if (displayed.current.length < target.current.length) {
      frameRef.current = requestAnimationFrame(tick);
    } else {
      creditRef.current = 0;
      lastFrameAtRef.current = null;
      if (drainingRef.current) {
        drainingRef.current = false;
        setDraining(false);
      }
    }
  }, []);

  const ensureLoop = useCallback(() => {
    if (frameRef.current !== null) return;
    if (displayed.current === target.current) return;
    lastFrameAtRef.current = null;
    frameRef.current = requestAnimationFrame(tick);
  }, [tick]);

  useEffect(() => {
    if (streaming) {
      if (drainingRef.current) {
        drainingRef.current = false;
        setDraining(false);
      }
      if (isReducedMotionActive()) {
        stopLoop();
        displayed.current = content;
        setVisibleContent(content);
        return;
      }
      if (displayed.current !== content) ensureLoop();
      return;
    }

    // 流式刚刚结束或切换到工具步骤：如果本段确实处于实时流式播放中且还有积压，
    // 温和排空剩余正文（~240ms 内自然收尾），不再一帧把大段文字硬拍上屏。
    const hasBacklog =
      streamedLiveRef.current &&
      !isReducedMotionActive() &&
      displayed.current.length < content.length;

    if (hasBacklog) {
      if (!drainingRef.current) {
        drainingRef.current = true;
        setDraining(true);
      }
      ensureLoop();
      return;
    }

    stopLoop();
    if (drainingRef.current) {
      drainingRef.current = false;
      setDraining(false);
    }
    if (displayed.current !== content) {
      displayed.current = content;
      setVisibleContent(content);
    }
  }, [content, streaming, ensureLoop, stopLoop]);

  useEffect(() => stopLoop, [stopLoop]);
  /**
   * 只有**接近视口**的回复才真正解析 Markdown。
   *
   * 打开一条长对话时，如果一次性把所有历史都丢给 XMarkdown（解析 + DOMPurify
   * 消毒），点一下就白屏几秒 —— 这里先渲染纯文本，滚到附近再换成 Markdown。
   */
  // 短消息直接解析（成本可忽略）；只有长回复才等滚到附近再解析。
  const [ready, setReady] = useState(streaming || content.length < 1200);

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

  if (!ready) {
    // 纯文本预览：保留换行，不解析语法（成本几乎为零）。
    return (
      <div ref={ref} className="extreme-core-markdown min-w-0 w-full max-w-full whitespace-pre-wrap">
        {content}
      </div>
    );
  }

  const live = streaming || draining;
  if (live) {
    const { stable, tail } = splitStreamingMarkdown(visibleContent);
    return (
      <div
        ref={ref}
        className="extreme-core-markdown-live min-w-0 w-full max-w-full"
        data-streaming={streaming ? "true" : "draining"}
      >
        {stable && <StableMarkdown content={stable} sessionId={sessionId} onOpen={onOpen} />}
        {tail && <StreamingTailMarkdown content={tail} sessionId={sessionId} onOpen={onOpen} />}
      </div>
    );
  }

  return (
    <div ref={ref} className="min-w-0 w-full max-w-full">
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
    </div>
  );
});

/** 任务卡与执行活动也是"历史"，没必要跟着每个 token 重算。 */
const MemoAgentActivity = memo(AgentActivity);
const MemoTaskCardView = memo(TaskCardView);

/* ---------------- 一轮回复里的有序片段 ---------------- */

type TurnBlock =
  | { kind: "text"; part: MessageTextPart }
  | { kind: "note"; part: MessageNotePart }
  | { kind: "question"; part: MessageQuestionPart }
  | { kind: "service-list"; part: MessageServiceListPart }
  | { kind: "steps"; items: AgentStepItem[] }
  /** 平台内部纠错：命令没有执行，收纳成一条可展开的记录。 */
  | { kind: "internal"; items: AgentStepItem[] };

/**
 * 把片段切成「正文块」与「相邻步骤组」：中间隔着正文就不再合并。
 *
 * 步骤按片段自带的 `taskId` 找任务卡（不依赖"这条消息是不是任务归属"）：
 * 旧记录里任务卡挂在用户消息上，回复上的步骤行仍要能读到状态与输出。
 */
function turnBlocks(
  parts: MessagePart[],
  stepTask: TaskCardModel | undefined,
  approvalByStep: Map<string, ApprovalEntry>,
): TurnBlock[] {
  const blocks: TurnBlock[] = [];
  for (const part of parts) {
    if (part.kind === "text") {
      blocks.push({ kind: "text", part });
      continue;
    }
    // 计划是卡片数据，不占聊天正文的位置。
    if (part.kind === "plan") continue;
    if (part.kind === "note") {
      blocks.push({ kind: "note", part });
      continue;
    }
    if (part.kind === "question") {
      blocks.push({ kind: "question", part });
      continue;
    }
    if (part.kind === "service-list") {
      blocks.push({ kind: "service-list", part });
      continue;
    }
    const step = stepTask?.steps.find((item) => item.id === `agent-${part.stepIndex}`);
    const approval = approvalByStep.get(`${part.taskId}:${part.stepIndex}`);
    const previous = blocks[blocks.length - 1];
    const item: AgentStepItem = { part, step, approval };
    /*
     * 内部纠错（声明冲突 / 看不懂 / 参数不合法）不是用户要读的操作：
     * 相邻的几次合并成一条默认收起的记录，展开仍能看到完整原因（审计不丢）。
     * 判定优先用消息上落盘的标记，任务卡还没装回来时也能正确分类；
     * 两者都没有 = 旧记录，按真实执行展示。
     */
    if (part.internal || step?.category === "internal") {
      if (previous?.kind === "internal") previous.items.push(item);
      else blocks.push({ kind: "internal", items: [item] });
      continue;
    }
    const childGroup = part.groupId?.startsWith("children-") ? part.groupId : undefined;
    const previousGroup = previous?.kind === "steps" ? previous.items[0]?.part.groupId : undefined;
    const previousChildGroup = previousGroup?.startsWith("children-") ? previousGroup : undefined;
    if (previous?.kind === "steps" && childGroup === previousChildGroup) previous.items.push(item);
    else blocks.push({ kind: "steps", items: [item] });
  }
  return blocks;
}

/**
 * 200ms 内就结束的等待不显示加载行 —— 否则快回复会"闪一下"。
 *
 * 只在等待确实持续时才出现；`active` 一变 false 立刻收起（正文流出、
 * 工具开始执行、任务结束都走这条）。
 */
function useDelayedFlag(active: boolean, delay = 200): boolean {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    if (!active) {
      setVisible(false);
      return undefined;
    }
    const timer = window.setTimeout(() => setVisible(true), delay);
    return () => window.clearTimeout(timer);
  }, [active, delay]);
  return active && visible;
}

/**
 * 流式进行中的静默空窗探测（如模型在输出一段正文后转入深度思考或拼装大工具参数）：
 * 只要内容指纹还在增长就重置计时；超过 `delay` ms 无新增且没有活跃步骤时才轻柔提示，
 * 避免界面长时间静止让用户以为卡死。
 */
function useQuietStreamFlag(active: boolean, fingerprint: string, delay = 950): boolean {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    setVisible(false);
    if (!active) return undefined;
    const timer = window.setTimeout(() => setVisible(true), delay);
    return () => window.clearTimeout(timer);
  }, [active, fingerprint, delay]);
  return active && visible;
}

/**
 * 本轮**已用时间**：跟在回复最后，运行中每秒走一次，结束后定格。
 *
 * 只在"这一轮在本会话里真的跑过"时出现（`seenRunning`）：重新打开的历史
 * 对话没有结束时刻，拿 `createdAt` 减现在只会显示几十小时，宁可不显示。
 */
function ElapsedTime({
  startedAt,
  running,
  executedSteps = 0,
}: {
  startedAt: number;
  running: boolean;
  executedSteps?: number;
}) {
  const { t } = useTranslation();
  const [now, setNow] = useState(() => Date.now());
  const [frozen, setFrozen] = useState<number | null>(null);
  const [seenRunning, setSeenRunning] = useState(running);
  useEffect(() => {
    if (!running) {
      setSeenRunning((seen) => {
        if (seen) setFrozen((value) => value ?? Date.now());
        return seen;
      });
      return undefined;
    }
    setSeenRunning(true);
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);
  if (!seenRunning) return null;
  const duration = durationText((frozen ?? now) - startedAt, t);
  if (!duration) return null;
  return (
    <div className="extreme-core-elapsed" role="note">
      <span className="extreme-core-elapsed-line" aria-hidden="true" />
      <span className="extreme-core-elapsed-label">
        <span>{t("已用时间 {{duration}}", { duration })}</span>
        {executedSteps > 0 && (
          <span className="extreme-core-elapsed-sep">
            · {t("{{n}} 个操作", { n: executedSteps })}
          </span>
        )}
      </span>
      <span className="extreme-core-elapsed-line" aria-hidden="true" />
    </div>
  );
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
 * * 步骤刚结束、模型还没开始写 → 末尾一行「正在整理结果」，正文一出就收起。
 */
function ReplyLoader({ label }: { label: string }) {
  return <LatticeLoader label={label} cellSize={3} gap={1} fontSize={12} showTimer={false} />;
}

function TurnTimeline({
  messageId,
  parts,
  streaming,
  stepTask,
  approvalByStep,
  sessionId,
  onOpen,
  onDecideApproval,
  onOpenOutput,
  onOpenChanges,
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  messageId: string;
  parts: MessagePart[];
  streaming: boolean;
  /** 这一轮命令所属的任务卡（消息上的步骤片段都来自同一次运行）。 */
  stepTask?: TaskCardModel;
  approvalByStep: Map<string, ApprovalEntry>;
  sessionId?: string;
  onOpen?: OpenTarget;
  onDecideApproval?: (entry: ApprovalEntry, allow: boolean) => void;
  onOpenOutput?: () => void;
  onOpenChanges?: (task: TaskCardModel) => void;
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  onAskServiceIntent?: (prompt: string) => void | Promise<unknown>;
}) {
  const { t } = useTranslation();
  /*
   * 详细模式才铺开中间过程：默认只给"用户要读的东西"——正文、真实命令与结果。
   * 「执行前说明」与「内部纠错」都属于模型/平台自己的运算痕迹，默认不上屏。
   */
  const verbose = useExtremeSettingsStore((state) => state.toolDetails) === "expanded";
  const blocks = turnBlocks(parts, stepTask, approvalByStep);
  const turnServiceLists = blocks
    .filter((block): block is Extract<typeof block, { kind: "service-list" }> => block.kind === "service-list")
    .map((block) => block.part.list);
  const last = blocks[blocks.length - 1];
  const active = blocks.some(
    (block) => block.kind === "steps" && block.items.some(stepIsActive),
  );
  const waitingQuestion = blocks.some(
    (block) => block.kind === "question" && block.part.status === "pending",
  );
  const stage = streaming && last?.kind === "steps" && !active;
  /** 步骤刚结束、模型还没吐字的短暂空窗：超过 200ms 才提示，避免闪一下。 */
  const stageVisible = useDelayedFlag(stage);
  const tailFingerprint = last
    ? last.kind === "text"
      ? `text:${last.part.id}:${last.part.text.length}`
      : last.kind === "note"
        ? `note:${last.part.id}:${last.part.text.length}`
        : last.kind === "service-list"
          ? `svc:${last.part.id}`
          : last.kind === "question"
            ? `q:${last.part.id}:${last.part.status}`
            : `steps:${last.items.length}`
    : "empty";
  const quietThinking = useQuietStreamFlag(
    streaming && !active && !waitingQuestion && !stage && Boolean(last),
    tailFingerprint,
    950,
  );

  return (
    <div className="extreme-core-turn" data-live={streaming ? "true" : undefined}>
      {blocks.map((block) => {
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
              streaming={streaming && isLast}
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
        if (block.kind === "service-list") {
          return (
            <ServiceListCard
              key={block.part.id}
              list={block.part.list}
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
        const stepTaskEnded = Boolean(stepTask && isTerminal(stepTask.status));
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
              <div className="extreme-core-attempts-content">
                {block.items.map((item) => (
                  <AgentStepRun
                    key={item.part.id}
                    items={[item]}
                    goal={stepTask?.goal}
                    taskEnded={stepTaskEnded}
                  />
                ))}
              </div>
            </details>
          );
        }
        /*
         * 只有**真正执行失败**的一组才收成「N 次操作失败」。
         * 拒绝 / 权限拦下的步骤是"未执行"，混进来会把"没跑"说成"跑失败了"。
         */
        const failedAttempts = block.items.every(
          (item) =>
            item.step?.state === "failed" &&
            !item.approval &&
            item.step?.category !== "denied" &&
            item.step?.category !== "internal",
        );
        if (failedAttempts) {
          return (
            <details key={block.items[0].part.id} className="extreme-core-attempts">
              <summary>{t("{{count}} 次操作失败（展开查看原因）", { count: block.items.length })}</summary>
              <div className="extreme-core-attempts-content">
                {block.items.map((item) => (
                  <AgentStepRun
                    key={item.part.id}
                    items={[item]}
                    goal={stepTask?.goal}
                    taskEnded={stepTaskEnded}
                    onOpenOutput={onOpenOutput}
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
            goal={stepTask?.goal}
            taskEnded={stepTaskEnded}
            onDecide={onDecideApproval}
            onOpenOutput={onOpenOutput}
            onOpenChanges={
              stepTask && onOpenChanges ? () => onOpenChanges(stepTask) : undefined
            }
          />
        );
      })}
      {(stageVisible || quietThinking) && (
        <div
          className="extreme-core-reply-wait extreme-core-turn-stage extreme-core-turn-stage-enter"
          role="status"
        >
          <ReplyLoader label={stageVisible ? t("正在整理结果") : t("思考中")} />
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
    ? <a href={href} onClick={(event) => { event.preventDefault(); onOpen(target); }}>{children}</a>
    : <span>{children}</span>;
}

function LinkedCode({ children, block, className, sessionId, onOpen }: LinkProps) {
  const path = !block && typeof children === "string" ? children.trim() : "";
  return (
    <code className={className}>
      {path && sessionId && isRemotePath(path) ? (
        <RemotePathLink path={path} sessionId={sessionId} onOpen={onOpen}>{children}</RemotePathLink>
      ) : children}
    </code>
  );
}

function extractCodeLanguage(children: ReactNode): string {
  if (!isValidElement<{ className?: string; lang?: string }>(children)) return "";
  const { className, lang } = children.props;
  if (typeof lang === "string" && lang.trim()) return lang.trim();
  if (typeof className === "string") {
    const match = /\blanguage-([a-z0-9_+#.-]+)/i.exec(className);
    if (match?.[1]) return match[1].toLowerCase();
  }
  return "";
}

function ReplyCodeBlock({ children }: { children?: ReactNode }) {
  const { t } = useTranslation();
  const codeRef = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number>(0);
  const language = extractCodeLanguage(children);

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  return (
    <div className="extreme-core-reply-code">
      <div className="extreme-core-reply-code-head">
        <span className="extreme-core-reply-code-lang">{language || "text"}</span>
        <Tooltip label={copied ? t("已复制") : t("复制代码")}>
          <button
            type="button"
            className="extreme-core-reply-copy"
            aria-label={t("复制代码")}
            onClick={() => {
              const text = codeRef.current?.textContent;
              if (!text) return;
              void copyTextWithFeedback(text);
              setCopied(true);
              window.clearTimeout(timerRef.current);
              timerRef.current = window.setTimeout(() => setCopied(false), 1600);
            }}
          >
            {copied ? <Check size={12} strokeWidth={2.5} className="text-success" /> : <Copy size={12} />}
            <span>{copied ? t("已复制") : t("复制")}</span>
          </button>
        </Tooltip>
      </div>
      <pre ref={codeRef} className="select-menu">{children}</pre>
    </div>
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
  message,
  attachmentById,
  streaming,
  isLast = false,
  task,
  stepTask,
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
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  message: ExtremeMessage;
  attachmentById: Map<string, ExtremeAttachment>;
  streaming: boolean;
  /** 最后一条消息：已用时间只挂在它后面。 */
  isLast?: boolean;
  task?: TaskCardModel;
  /** 这一轮命令所属的任务卡：步骤行按它解析状态与输出。 */
  stepTask?: TaskCardModel;
  /** `<taskId>:<stepIndex>` → 这一步挂起 / 已表态的审批。 */
  approvalByStep: Map<string, ApprovalEntry>;
  sessionId?: string;
  onPreview?: (artifact: TaskArtifact, sessionId: string) => void;
  onOpenWorkspaceTarget?: OpenTarget;
  onResumeTask?: (task: TaskCardModel) => void;
  /** 「查看实际变更」：在右栏打开这次运行的文件变更。 */
  onOpenChanges?: (task: TaskCardModel) => void;
  /** 审批表态：按同一步骤的 taskId + callId 原地更新。 */
  onDecideApproval?: (entry: ApprovalEntry, allow: boolean) => void;
  /** 展开的命令：在右侧终端查看真实输出。 */
  onOpenOutput?: (taskId: string) => void;
  onQuote?: (message: ExtremeMessage) => void;
  onEdit?: (message: ExtremeMessage) => void;
  /** 回复中断：用原问题重新跑一次。 */
  onRetryMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：把原文放回输入框。 */
  onResendMessage?: (message: ExtremeMessage) => void;
  /** 点击结构化服务列表「详情」：在右栏打开该服务的详情标签。 */
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  /** 点击未适配服务的 AI 操作按钮：将意图交给 AI 走通用工具与权限流程。 */
  onAskServiceIntent?: (prompt: string) => void | Promise<unknown>;
}) {
  const { t } = useTranslation();
  const mine = message.role === "user";
  const wideUserMessage = mine && (Array.from(message.text).length > 120 || message.text.split("\n").length > 3);
  /** 这一轮记下了正文与步骤的顺序：按发生顺序内联渲染。 */
  const timeline = !mine && message.parts?.length ? message.parts : null;
  const inlineSteps = timeline
    ? hasStepParts(timeline) ||
      timeline.some((part) => part.kind === "question" || part.kind === "service-list")
    : false;
  /**
   * 统一用稳定的片段 ID（与 `partsOf()` 一致：`text-${message.id}`）驱动 `TurnTimeline`：
   * 首个工具步骤到来时，上面的 `MarkdownBody` 不会卸载重建，平滑播完余字，不再整段闪跳。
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
  const visibleText = message.text.trim().length > 0;
  const hasSteps = timeline ? timeline.some((part) => part.kind === "step") : false;
  const hasQuestion = timeline ? timeline.some((part) => part.kind === "question") : false;
  const hasServiceList = timeline ? timeline.some((part) => part.kind === "service-list") : false;
  /*
   * 补充发送后新起的那条回复：不看 `asking`（重进 / 切走再回来时它是 false），
   * 只要还没有任何内容就显示「正在处理」——否则用户会看到一个空气泡，
   * 不知道刚才那句补充到底有没有被受理。
   */
  const awaitingReply =
    !mine &&
    Boolean(message.awaitingReply) &&
    !visibleText &&
    !hasSteps &&
    !hasQuestion &&
    !hasServiceList;
  const waiting =
    awaitingReply ||
    (!mine && streaming && !visibleText && !hasSteps && !hasQuestion && !hasServiceList);
  /** 本条回复曾在本会话里实时等待首字：首段气泡出现时给一次柔和渐入（历史回放不触发）。 */
  const seenLiveWaitRef = useRef(waiting);
  if (waiting) seenLiveWaitRef.current = true;
  /** 首段回复的等待：200ms 后才出「思考中」，正文一开始流出就收起。 */
  const thinking = useDelayedFlag(waiting);
  /*
   * 气泡下的操作条：统一用项目的 `ExtremeIconButton` + `Tooltip`：
   * 模型回复「复制 / 引用」，自己发的「复制 / 编辑」；占位气泡没有正文，
   * 不给按钮。复制走项目剪贴板插件，失败会提示，不会假装成功。
   */
  const canAct = !waiting && !streaming && message.text.trim().length > 0;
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
            return (
              <span
                key={item.id}
                className="flex max-w-[240px] items-center gap-1.5 rounded-full px-2.5 py-1 text-11"
                style={{
                  background: EC.surfaceRaised,
                  border: `1px solid ${EC.border}`,
                  color: EC.fg,
                }}
                title={item.remotePath ?? item.path ?? item.name}
              >
                <FileArchive size={12} className="shrink-0" />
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
          })}
        </div>
      )}
      {waiting ? (
        thinking ? (
          <div
            className="extreme-core-reply-wait extreme-core-turn-stage"
            role="status"
            data-testid="extreme-thinking"
          >
            <ReplyLoader label={awaitingReply ? t("正在处理…") : t("思考中")} />
          </div>
        ) : null
      ) : (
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
            message.text
          ) : assistantParts ? (
            <TurnTimeline
              messageId={message.id}
              parts={assistantParts}
              streaming={streaming}
              stepTask={stepTask}
              approvalByStep={approvalByStep}
              sessionId={sessionId}
              onOpen={onOpenWorkspaceTarget}
              onDecideApproval={onDecideApproval}
              onOpenOutput={stepTask && onOpenOutput ? () => onOpenOutput(stepTask.id) : undefined}
              onOpenChanges={onOpenChanges}
              onOpenServiceDetail={onOpenServiceDetail}
              onAskServiceIntent={onAskServiceIntent}
            />
          ) : (
            <MarkdownBody
              content={message.text}
              streaming={streaming}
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
      {!mine && message.interrupted && (
        <div
          data-testid="extreme-message-interrupted"
          data-interrupted={message.interrupted}
          className="flex max-w-[78%] flex-wrap items-center gap-2 rounded-md border border-warning/40 bg-warning/10 px-2 py-1 text-11 text-warning"
        >
          <span className="min-w-0">
            {message.interrupted === "cancelled" ? t("已停止") : t("回复中断")}
            {message.interruptReason ? `：${message.interruptReason}` : ""}
          </span>
          {message.interrupted !== "cancelled" && onRetryMessage && (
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
      {/* 自己那句没送到后端：正文还在，旁边给出重发入口（不静默丢弃）。 */}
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
              className="shrink-0 underline underline-offset-2 hover:text-fg"
              onClick={() => onResendMessage(message)}
            >
              {t("重发")}
            </button>
          )}
        </div>
      )}
      {/* Codex 式轻尾栏：用户消息悬停才显操作与时间；回复操作在左、模型与时间轻置右侧。 */}
      {!waiting && (author || time || canAct) && (
        <div
          className={cn(
            "extreme-core-message-meta flex items-center gap-1.5 transition-opacity duration-150",
            mine
              ? "flex-row-reverse opacity-0 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100"
              : !isLast && "opacity-75 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100",
          )}
        >
          {canAct && (
            <div
              className={cn(
                "extreme-core-actions flex items-center gap-0.5 transition-opacity duration-150",
                !mine && !isLast && "opacity-0 group-hover/msg:opacity-100 group-focus-within/msg:opacity-100",
              )}
            >
              <ExtremeIconButton
                label={t("复制")}
                icon={Copy}
                onClick={() => void copyTextWithFeedback(message.text)}
              />
              {mine ? (
                <ExtremeIconButton
                  label={t("编辑")}
                  icon={Pencil}
                  onClick={() => onEdit?.(message)}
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
            <span className="inline-flex items-center gap-1.5 px-0.5 text-10 tabular-nums" style={{ color: EC.fgSubtle }}>
              {author && <span>{author}</span>}
              {author && time && <span aria-hidden="true" className="opacity-50">·</span>}
              {time && <span>{time}</span>}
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
              onPreview={onPreview}
              onOpenTarget={onOpenWorkspaceTarget}
              onResume={onResumeTask}
              onOpenChanges={onOpenChanges}
            />
          )
          : (
            <div className="w-full max-w-[560px]">
              <MemoTaskCardView task={task} onPreview={onPreview} onResume={onResumeTask} />
            </div>
          )
      )}
      {isLast && !mine && !message.local && message.createdAt ? (
        <ElapsedTime
          startedAt={message.createdAt}
          running={streaming}
          executedSteps={
            (stepTask ?? task)?.steps.filter(
              (step) => step.category !== "internal" && step.category !== "denied",
            ).length ?? 0
          }
        />
      ) : null}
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
  onOpenServiceDetail,
  onAskServiceIntent,
}: {
  messages: ExtremeMessage[];
  asking: boolean;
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
  onOpenChanges?: (task: TaskCardModel) => void;
  /** 审批表态（允许 / 拒绝）：原地更新同一步骤的状态。 */
  onDecideApproval?: (allow: boolean, callId: string, taskId: string) => void;
  /** 展开的命令：在右侧终端查看。 */
  onOpenOutput?: (taskId: string) => void;
  /** 引用这条回复：把原文带进输入框，接着问。 */
  onQuote?: (message: ExtremeMessage) => void;
  /** 编辑自己发过的那句：把原文回填输入框重写。 */
  onEdit?: (message: ExtremeMessage) => void;
  /** 回复中断：用原问题重新跑一次。 */
  onRetryMessage?: (message: ExtremeMessage) => void;
  /** 用户消息没送达：把原文放回输入框。 */
  onResendMessage?: (message: ExtremeMessage) => void;
  /** 点击结构化服务列表「详情」：在右栏打开「服务详情」。 */
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  /** 点击未适配服务的 AI 操作按钮：将意图交给 AI 走通用工具与权限流程。 */
  onAskServiceIntent?: (prompt: string) => void | Promise<unknown>;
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
    (task: TaskCardModel) => handlers.current.onOpenChanges?.(task),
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
  const openOutput = useCallback((taskId: string) => handlers.current.onOpenOutput?.(taskId), []);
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
  const openServiceDetail = useCallback(
    (item: ServiceListItem) => handlers.current.onOpenServiceDetail?.(item),
    [],
  );
  const askServiceIntent = useCallback(
    (prompt: string) => handlers.current.onAskServiceIntent?.(prompt),
    [],
  );

  const linked = new Set(messages.map((message) => message.taskId).filter(Boolean) as string[]);
  /**
   * 任务归属哪条消息。
   *
   * 优先**这一轮的 assistant 回复**（正文与步骤顺序都记在它身上，任务卡因此
   * 跟在命令后面，而不是跑到用户提问下面）；没有 assistant 引用的旧记录才
   * 退回第一条带 taskId 的消息。同一 taskId 的多条 assistant 取最后一条
   * （续跑 / 平台动作会接着写一条新的回复）。
   */
  const owner = new Map<string, string>();
  for (const message of messages) {
    if (!message.taskId) continue;
    const current = owner.get(message.taskId);
    if (!current || message.role === "assistant") owner.set(message.taskId, message.id);
  }
  /** 没有对应消息的任务（例如直接由按钮发起）统一排在对话末尾。 */
  const orphans = Object.values(tasks).filter((task) => !linked.has(task.id));
  const turns: { key: string; messages: { message: ExtremeMessage; index: number }[] }[] = [];
  for (const [index, message] of messages.entries()) {
    if (message.role === "user" || turns.length === 0) {
      turns.push({ key: message.id, messages: [] });
    }
    turns[turns.length - 1].messages.push({ message, index });
  }

  return (
    <>
      <div className="extreme-core-messages">
        {turns.map((turn) => (
          <div className="extreme-core-turn" data-chat-turn={turn.key} key={turn.key}>
          {turn.messages[0].message.role === "user" && <StickyTurnPreview message={turn.messages[0].message} />}
          {turn.messages.map(({ message, index }) => {
          const mine = message.role === "user";
          const task = message.taskId && owner.get(message.taskId) === message.id
            ? tasks[message.taskId]
            : undefined;
          /*
           * 步骤行只认**这条消息片段里的 taskId**：旧记录的任务卡挂在用户消息
           * 上，回复上的命令仍要能读到状态。按单个任务卡传入而不是整个 tasks
           * 对象，纯文字的历史气泡在别的任务刷新时仍可被 memo 跳过。
           */
          const stepTaskId = message.parts?.find((part) => part.kind === "step")?.taskId;
          const stepTask = stepTaskId ? tasks[stepTaskId] : undefined;
          /*
           * 只有"最后一条 + 正在等回复"才是流式；历史消息一次性渲染。
           * 本机生成的提示（`local`）推送时就是全文，不能按流式逐字补间 ——
           * 否则平台刚写的一条说明只会显示前几个字。
           */
          const streaming =
            !mine && !message.local && asking && index === messages.length - 1;
          return (
            <MessageRow
              key={message.id}
              message={message}
              attachmentById={attachmentById}
              streaming={streaming}
              isLast={index === messages.length - 1}
              task={task}
              stepTask={stepTask}
              approvalByStep={approvalByStep}
              sessionId={sessionId}
              onPreview={preview}
              onOpenWorkspaceTarget={openTarget}
              onResumeTask={resumeTask}
              onOpenChanges={openChanges}
              onDecideApproval={decideApproval}
              onOpenOutput={onOpenOutput ? openOutput : undefined}
              onQuote={quote}
              onEdit={edit}
              onRetryMessage={retry}
              onResendMessage={resend}
              onOpenServiceDetail={openServiceDetail}
              onAskServiceIntent={onAskServiceIntent ? askServiceIntent : undefined}
            />
          );
          })}
          </div>
        ))}
        {orphans.map((task) => isAgentActivity(task) ? (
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
        ))}
      </div>
    </>
  );
});
