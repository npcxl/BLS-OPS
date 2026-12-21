/**
 * 当前对话的消息时间轴。
 *
 * 用官方 React Bits **Line Sidebar**（`components/ui/line-sidebar.tsx`）承载刻度：
 * 每根短横线对应一条用户消息，鼠标靠近时邻近刻度轻微伸长，正在阅读的那一轮
 * 用主题强调色。
 *
 * 位置在聊天正文左缘（跟着内容列走，不属于左侧会话列表）：
 * * 悬停 / 键盘聚焦 → 右侧预览卡（问题 + 本轮回复摘要）；
 * * 点击 / Enter → 在聊天自己的滚动容器里跳到那一轮，不改变页面滚动；
 * * 滚动时按"当前阅读到哪一轮"高亮，长回复仍算同一轮；
 * * 刻度多到放不下时刻度区自己滚动，当前高亮始终可见。
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactElement, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import LineSidebar from "@/components/ui/line-sidebar";
import { Tooltip } from "@/components/ui/tooltip";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { previewSnippet } from "./format-time";
import { MAX_TIMELINE_TICKS, sampleTimelineIndices } from "./message-window";
import type { ChatScroll } from "./use-chat-scroll";

interface Turn {
  /** 用户消息的稳定 id：DOM 锚点与 React key 都用它。 */
  id: string;
  /** 用户问题首行。 */
  question: string;
  /** 本轮 AI 回复摘要（还没有就是空串）。 */
  answer: string;
  /** 这一轮仍在生成。 */
  live: boolean;
}

const QUESTION_LIMIT = 120;
const ANSWER_LIMIT = 180;
/** 指针距时间轴右缘多少像素以内时淡入显示（留足缓冲，避免精准瞄准 32px 窄条）。 */
const TIMELINE_PROXIMITY_RIGHT_PX = 76;
const TIMELINE_PROXIMITY_LEFT_PX = 16;

/** 一行预览：问题 + 本轮回复（生成中显示已有正文或「回复中」）。 */
function TurnPreview({ turn }: { turn: Turn }) {
  const { t } = useTranslation();
  return (
    <span className="flex w-[240px] max-w-full flex-col gap-1.5 py-0.5">
      <span className="line-clamp-2 text-11 leading-[1.45] font-medium text-fg">
        {turn.question || t("新任务")}
      </span>
      {(turn.answer || turn.live) && (
        <span className="line-clamp-3 text-10 leading-[1.5] text-fg-muted">
          {turn.answer || t("回复中")}
        </span>
      )}
    </span>
  );
}

export function MessageTimeline({
  messages,
  asking,
  workspaceId,
  scrollRef,
  stick,
  onEnsureMessage,
  onJumpToBottom,
}: {
  messages: ExtremeMessage[];
  asking: boolean;
  workspaceId: string | null;
  scrollRef: RefObject<HTMLDivElement | null>;
  stick: ChatScroll["stick"];
  /** 目标消息尚未挂载（长对话窗口化）时先切入挂载窗口再定位。 */
  onEnsureMessage?: (messageId: string) => boolean;
  /** 跳到最后一轮时先切回尾部挂载窗口。 */
  onJumpToBottom?: () => void;
}) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement | null>(null);
  const dockRef = useRef<HTMLDivElement | null>(null);
  const railRef = useRef<HTMLDivElement | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [near, setNear] = useState(false);
  const [focusedWithin, setFocusedWithin] = useState(false);
  const nearRef = useRef(false);
  const visible = near || focusedWithin;

  /**
   * 一轮 = 一条用户消息 + 它后面、下一条用户消息之前的全部助手内容。
   *
   * 预览优先取**模型回复**（排除本机回执）：审批回执属于这一轮，但不该
   * 顶掉真正的回答摘要。单遍 O(N) 构建，且流式末尾更新时走 O(1) 增量快路径。
   */
  const turnsCacheRef = useRef<{
    messages: ExtremeMessage[];
    asking: boolean;
    turns: Turn[];
  } | null>(null);

  const turns = useMemo<Turn[]>(() => {
    const prev = turnsCacheRef.current;
    if (prev && messages === prev.messages && prev.asking === asking) return prev.turns;
    if (
      prev &&
      prev.turns.length > 0 &&
      messages.length === prev.messages.length &&
      messages.length >= 1
    ) {
      const lastIdx = messages.length - 1;
      const lastMsg = messages[lastIdx];
      const prevLast = prev.messages[lastIdx];
      let prefixUnchanged = true;
      for (let i = 0; i < lastIdx; i += 1) {
        if (messages[i] !== prev.messages[i]) {
          prefixUnchanged = false;
          break;
        }
      }
      if (prefixUnchanged) {
        if (lastMsg === prevLast && prev.asking === asking) return prev.turns;
        if (lastMsg.role === "assistant" && prevLast.role === "assistant") {
          const nextTurns = prev.turns.slice();
          const tailIdx = nextTurns.length - 1;
          const tail = nextTurns[tailIdx];
          const answer =
            !lastMsg.local && lastMsg.text.trim()
              ? previewSnippet([lastMsg], ANSWER_LIMIT)
              : asking
                ? t("回复中")
                : tail.answer;
          nextTurns[tailIdx] = {
            ...tail,
            answer,
            live: asking,
          };
          turnsCacheRef.current = { messages, asking, turns: nextTurns };
          return nextTurns;
        }
      }
    }

    const list: Turn[] = [];
    for (let index = 0; index < messages.length; index += 1) {
      const message = messages[index];
      if (message.role !== "user") continue;
      let lastReply: ExtremeMessage | undefined;
      let end = messages.length;
      for (let next = index + 1; next < messages.length; next += 1) {
        const item = messages[next];
        if (item.role === "user") {
          end = next;
          break;
        }
        if (item.role === "assistant" && !item.local && item.text.trim()) {
          lastReply = item;
        }
      }
      const live = asking && end === messages.length;
      const firstLineEnd = message.text.indexOf("\n");
      const rawQuestion = firstLineEnd >= 0 ? message.text.slice(0, firstLineEnd) : message.text;
      list.push({
        id: message.id,
        question: rawQuestion.trim().slice(0, QUESTION_LIMIT),
        answer: lastReply ? previewSnippet([lastReply], ANSWER_LIMIT) : live ? t("回复中") : "",
        live,
      });
    }
    turnsCacheRef.current = { messages, asking, turns: list };
    return list;
  }, [messages, asking, t]);

  // 滚动监听只需要"用户消息 id 列表"，不必在每个流式 delta 上重新绑定。
  const turnIds = useMemo(
    () => `${turns.length}:${turns[0]?.id ?? ""}:${turns[turns.length - 1]?.id ?? ""}`,
    [turns],
  );
  const turnIdSet = useMemo(() => new Set(turns.map((turn) => turn.id)), [turns]);
  const turnsRef = useRef(turns);
  turnsRef.current = turns;
  const turnIdSetRef = useRef(turnIdSet);
  turnIdSetRef.current = turnIdSet;

  const activeIndex = useMemo(() => {
    if (!activeId) return -1;
    for (let i = 0; i < turns.length; i += 1) {
      if (turns[i].id === activeId) return i;
    }
    return -1;
  }, [turns, activeId]);

  /**
   * 超长对话（如 10,000 条消息 = 5,000 轮）抽样为至多 `MAX_TIMELINE_TICKS` 根刻度，
   * 强制保留首轮、末轮与当前活跃轮，防止挂载数千个 Tooltip/LineSidebar 节点造成卡顿。
   */
  const sampledActiveForPicker =
    turns.length > MAX_TIMELINE_TICKS && activeIndex >= 0 ? activeIndex : null;
  const sampledIndices = useMemo(
    () => sampleTimelineIndices(turns.length, sampledActiveForPicker, MAX_TIMELINE_TICKS),
    [turns.length, sampledActiveForPicker],
  );
  const sampledIndicesRef = useRef(sampledIndices);
  sampledIndicesRef.current = sampledIndices;
  const sampledItems = useMemo(
    () => sampledIndices.map((idx) => turns[idx]?.question ?? ""),
    [sampledIndices, turns],
  );
  const controlledActive = useMemo(() => {
    if (activeIndex < 0) return null;
    if (turns.length <= MAX_TIMELINE_TICKS) return activeIndex;
    const mapped = sampledIndices.indexOf(activeIndex);
    return mapped >= 0 ? mapped : null;
  }, [sampledIndices, activeIndex, turns.length]);

  /**
   * 当前阅读到的那一轮：视口顶部往下 32px 以内、最后一条已进入的用户消息。
   * 仅扫描当前已挂载的 `[data-message-id]` 节点（窗口化长对话下为 O(已挂载数) 而非 O(总消息数)）。
   */
  const measure = useCallback(() => {
    const box = scrollRef.current;
    if (!box) return;
    const line = box.getBoundingClientRect().top + 32;
    const allowed = turnIdSetRef.current;
    const nodes = box.querySelectorAll<HTMLElement>("[data-message-id]");
    let current: string | null = null;
    let firstMounted: string | null = null;
    for (let i = 0; i < nodes.length; i += 1) {
      const element = nodes[i];
      const id = element.dataset.messageId;
      if (!id || !allowed.has(id)) continue;
      if (firstMounted === null) firstMounted = id;
      if (element.getBoundingClientRect().top <= line) current = id;
      else break;
    }
    setActiveId(current ?? firstMounted ?? turnsRef.current[0]?.id ?? null);
  }, [scrollRef]);

  useEffect(() => {
    const box = scrollRef.current;
    if (!box) return undefined;
    let frame = 0;
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        measure();
      });
    };
    // 先量一次（切会话 / 历史装载 / 流式长高之后都要重新定位）。
    schedule();
    box.addEventListener("scroll", schedule, { passive: true });
    return () => {
      box.removeEventListener("scroll", schedule);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [measure, turnIds, workspaceId]);

  // 切会话：先清掉上一条对话的高亮，等布局恢复后再按目标位置重算。
  useEffect(() => {
    setActiveId(null);
    const frame = requestAnimationFrame(() => measure());
    return () => cancelAnimationFrame(frame);
  }, [workspaceId, measure]);

  /** 刻度很多时，让当前高亮留在刻度区可视范围内（只滚刻度，不动聊天）。 */
  useEffect(() => {
    const rail = railRef.current;
    if (!rail || controlledActive === null) return;
    const tick = rail.querySelector<HTMLElement>(`[data-line-item="${controlledActive}"]`);
    if (!tick) return;
    const pad = 10;
    const top =
      tick.getBoundingClientRect().top - rail.getBoundingClientRect().top + rail.scrollTop;
    if (top < rail.scrollTop + pad) {
      rail.scrollTo({ top: Math.max(0, top - pad) });
    } else if (top + tick.offsetHeight > rail.scrollTop + rail.clientHeight - pad) {
      rail.scrollTo({ top: top + tick.offsetHeight - rail.clientHeight + pad });
    }
  }, [controlledActive]);

  const jumpFrame = useRef<number | null>(null);
  const cancelJump = useCallback(() => {
    if (jumpFrame.current !== null) cancelAnimationFrame(jumpFrame.current);
    jumpFrame.current = null;
  }, []);
  useLayoutEffect(() => cancelJump, [workspaceId, cancelJump]);

  /**
   * 跳到某一轮：只在聊天容器里滚。
   *
   * 历史轮次关掉跟随（底部流式输出不会把阅读位置拽走）；最后一轮恢复跟随，
   * 让仍在生成的内容继续贴底。
   */
  const jump = useCallback(
    (turn: Turn, isLast: boolean) => {
      const box = scrollRef.current;
      if (!box) return;
      cancelJump();
      const motion: ScrollBehavior = box.closest('[data-motion="reduced"]') ||
        window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ? "auto" : "smooth";
      setActiveId(turn.id);
      if (isLast) {
        onJumpToBottom?.();
        stick.current = true;
        jumpFrame.current = requestAnimationFrame(() => {
          jumpFrame.current = null;
          if (scrollRef.current === box && stick.current) box.scrollTo({ top: box.scrollHeight, behavior: motion });
        });
        return;
      }
      stick.current = false;
      const selector = `[data-message-id="${turn.id.replace(/"/g, '\\"')}"]`;
      const scrollToElement = (element: HTMLElement, behavior: ScrollBehavior) => {
        const top =
          box.scrollTop + element.getBoundingClientRect().top - box.getBoundingClientRect().top - 12;
        box.scrollTo({ top: Math.max(0, top), behavior });
      };
      const existing = box.querySelector<HTMLElement>(selector);
      if (existing) {
        scrollToElement(existing, motion);
        return;
      }
      if (onEnsureMessage?.(turn.id)) {
        jumpFrame.current = requestAnimationFrame(() => {
          jumpFrame.current = null;
          if (scrollRef.current !== box || stick.current) return;
          const mounted = box.querySelector<HTMLElement>(selector);
          if (mounted) scrollToElement(mounted, "auto");
        });
      }
    },
    [cancelJump, onEnsureMessage, onJumpToBottom, scrollRef, stick],
  );

  /**
   * 刻度条自己的边缘自动滚动。
   *
   * 轮次多到 rail 放不下时（100 轮就是两千多像素），不该逼用户去拨滚轮：
   * 指针靠近刻度区上下边缘就持续滚动，越贴边越快，离开 / 失焦 / 滚到端点
   * 立刻停 —— 与正文容器那套边缘滚动同一手感（豆包的时间轴也是这么走的）。
   */
  const edgeDir = useRef(0);
  const edgePower = useRef(0);
  const edgeFrame = useRef(0);
  const edgeLast = useRef(0);

  const stopEdgeScroll = useCallback(() => {
    if (edgeFrame.current) cancelAnimationFrame(edgeFrame.current);
    edgeFrame.current = 0;
    edgeDir.current = 0;
    edgePower.current = 0;
    edgeLast.current = 0;
  }, []);

  const runEdgeScroll = useCallback((now: number) => {
    const rail = railRef.current;
    if (!rail || edgeDir.current === 0) {
      edgeFrame.current = 0;
      return;
    }
    const dt = edgeLast.current > 0 ? Math.min((now - edgeLast.current) / 16.667, 2.5) : 1;
    edgeLast.current = now;
    const max = rail.scrollHeight - rail.clientHeight;
    const speed = (1.5 + edgePower.current * 9) * dt;
    const next = rail.scrollTop + edgeDir.current * speed;
    if (max <= 0 || next <= 0 || next >= max) {
      rail.scrollTop = Math.max(0, Math.min(max, next));
      stopEdgeScroll();
      return;
    }
    rail.scrollTop = next;
    edgeFrame.current = requestAnimationFrame(runEdgeScroll);
  }, [stopEdgeScroll]);

  /** 只在刻度区自己的 32px 边缘生效：内侧不动，避免"悬停看预览"时乱跑。 */
  const onRailPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const rail = event.currentTarget;
    const rect = rail.getBoundingClientRect();
    const zone = 32;
    const fromTop = event.clientY - rect.top;
    const fromBottom = rect.bottom - event.clientY;
    let dir = 0;
    let power = 0;
    if (fromTop >= 0 && fromTop < zone) {
      dir = -1;
      power = 1 - fromTop / zone;
    } else if (fromBottom >= 0 && fromBottom < zone) {
      dir = 1;
      power = 1 - fromBottom / zone;
    }
    if (dir === 0) {
      stopEdgeScroll();
      return;
    }
    // 已经贴到端点就不要再起循环：起一次也会立刻停。
    const max = rail.scrollHeight - rail.clientHeight;
    if ((dir < 0 && rail.scrollTop <= 0) || (dir > 0 && rail.scrollTop >= max)) {
      stopEdgeScroll();
      return;
    }
    edgeDir.current = dir;
    edgePower.current = power;
    if (!edgeFrame.current) edgeFrame.current = requestAnimationFrame(runEdgeScroll);
  };

  useEffect(() => {
    const onBlur = () => {
      stopEdgeScroll();
      if (nearRef.current) {
        nearRef.current = false;
        setNear(false);
      }
    };
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("blur", onBlur);
      stopEdgeScroll();
    };
  }, [stopEdgeScroll]);

  useEffect(() => {
    if (!visible) stopEdgeScroll();
  }, [visible, stopEdgeScroll]);

  /** 指针进入时间轴附近才淡入显示，移开或离开聊天容器自动隐藏。 */
  useEffect(() => {
    const container = hostRef.current?.parentElement;
    if (!container) return undefined;

    const updateNear = (next: boolean) => {
      if (next === nearRef.current) return;
      nearRef.current = next;
      setNear(next);
    };

    const onPointerMove = (event: PointerEvent) => {
      if (event.pointerType === "touch") return;
      const host = hostRef.current;
      const dock = dockRef.current;
      if (!host || !dock) return;
      const hostRect = host.getBoundingClientRect();
      const dockRect = dock.getBoundingClientRect();
      if (hostRect.width === 0 || hostRect.height === 0) return;
      const withinY = event.clientY >= hostRect.top && event.clientY <= hostRect.bottom;
      const withinX =
        event.clientX >= dockRect.left - TIMELINE_PROXIMITY_LEFT_PX &&
        event.clientX <= dockRect.right + TIMELINE_PROXIMITY_RIGHT_PX;
      updateNear(withinX && withinY);
    };

    const onPointerLeave = () => updateNear(false);

    container.addEventListener("pointermove", onPointerMove, { passive: true });
    container.addEventListener("pointerleave", onPointerLeave);
    return () => {
      container.removeEventListener("pointermove", onPointerMove);
      container.removeEventListener("pointerleave", onPointerLeave);
    };
  }, [turns.length]);

  const itemLabel = useCallback(
    (index: number) => {
      const realIndex = sampledIndicesRef.current[index] ?? index;
      return t("跳到第 {{n}} 轮：{{question}}", {
        n: realIndex + 1,
        question: turnsRef.current[realIndex]?.question || t("新任务"),
      });
    },
    [t],
  );

  const wrapTick = useCallback((index: number, _label: string, tick: ReactElement) => {
    const realIndex = sampledIndicesRef.current[index] ?? index;
    const turn = turnsRef.current[realIndex];
    if (!turn) return tick;
    return (
      <Tooltip side="right" delay={120} label={<TurnPreview turn={turn} />}>
        {tick}
      </Tooltip>
    );
  }, []);

  const handleTimelineItemClick = useCallback(
    (index: number) => {
      const realIndex = sampledIndicesRef.current[index] ?? index;
      const list = turnsRef.current;
      const turn = list[realIndex];
      if (turn) jump(turn, realIndex === list.length - 1);
    },
    [jump],
  );

  if (turns.length === 0) return null;

  return (
    <div ref={hostRef} className="extreme-core-timeline pointer-events-none absolute inset-0 z-10">
        <div
          ref={dockRef}
          data-visible={visible ? "true" : "false"}
          onFocusCapture={() => setFocusedWithin(true)}
          onBlurCapture={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
              setFocusedWithin(false);
            }
          }}
          className="extreme-core-timeline-dock absolute inset-y-0 left-1 flex w-5 flex-col"
        >
          <div
            ref={railRef}
            onPointerMove={onRailPointerMove}
            onPointerLeave={stopEdgeScroll}
            // h-full + flex + 子项 my-auto：轮次少时整条刻度在视口高度内上下居中；
            // 顶部 48px 渐隐遮罩始终停留在视口顶端不会误裁居中刻度；轮次溢出时 auto margin 归零从顶开始滚。
            className="extreme-core-timeline-rail relative flex h-full max-h-full flex-col overflow-y-auto py-3 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
          >
            <LineSidebar
              className="my-auto"
              items={sampledItems}
              showIndex={false}
              showLabel={false}
              showMarker
              // 受控高亮：由正文滚动位置决定；点击只是把高亮先切过去。
              activeIndex={controlledActive}
              // 紧凑细尺：静态短刻度 5px（16 × 0.3125），活跃/悬停波峰 16px，
              // 单行 10px + 1px 间距 = 11px 节距，既细腻省空间又不影响点选。
              markerLength={16}
              markerThickness={2}
              tickScale={0.3125}
              itemGap={1}
              proximityRadius={44}
              falloff="smooth"
              smoothing={55}
              accentColor="rgb(var(--accent))"
              markerColor="rgb(var(--fg-subtle))"
              itemLabel={itemLabel}
              wrapTick={wrapTick}
              onItemClick={handleTimelineItemClick}
            />
          </div>
        </div>
    </div>
  );
}
