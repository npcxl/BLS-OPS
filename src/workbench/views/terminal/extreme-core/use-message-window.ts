/**
 * 长对话窗口化（双向懒加载 + 方向性预加载 + 空闲预热 + 像素级锚点防抖）React Hook。
 *
 * 兼容 Windows WebView2 与 macOS WKWebView（对 `requestIdleCallback` 做 `setTimeout` 回退）。
 */
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  buildTurnOffsets,
  computeCenteredTurnRange,
  computeInitialTurnRange,
  computeNextRangeForScroll,
  findTurnIndexForMessage,
  IDLE_PRELOAD_TURNS,
  INITIAL_WINDOW_TURNS,
  MAX_MOUNTED_TURNS,
  WINDOW_MESSAGE_THRESHOLD,
  type MessageTurn,
  type ScrollDirection,
  type TurnWindowRange,
} from "./message-window";

interface ScrollAnchorSnapshot {
  turnKey: string;
  top: number;
}

export interface MessageWindowStats {
  windowed: boolean;
  totalTurns: number;
  totalMessages: number;
  mountedTurns: number;
  start: number;
  end: number;
  topSpacerPx: number;
  bottomSpacerPx: number;
  totalHeightPx: number;
  direction: ScrollDirection;
}

export interface MessageWindowController {
  /** 确保指定消息进入挂载窗口（用于时间轴点击跳转或步骤定位）。 */
  ensureMessageMounted: (messageId: string) => boolean;
  /** 跳转到指定轮次索引（用于压测 Demo 与精准跳转）。 */
  jumpToTurnIndex: (turnIndex: number) => void;
  /** 立即切回末尾最新窗口（用于「回到底部」或跳到最后一轮）。 */
  jumpToBottom: () => void;
  /** 读取当前窗口统计快照。 */
  getStats: () => MessageWindowStats;
}

export interface MessageWindowState {
  windowed: boolean;
  range: TurnWindowRange;
  visibleTurns: MessageTurn[];
  topSpacerPx: number;
  bottomSpacerPx: number;
  totalTurns: number;
  /** 挂到 `.extreme-core-messages` 容器上，用于读取已挂载轮次的真实高度与锚点。 */
  listRef: RefObject<HTMLDivElement | null>;
  /** 稳定的轮次节点 ref 生成器，复用单个 `ResizeObserver` 追踪动态高度变化。 */
  getTurnRef: (turnKey: string) => (node: HTMLDivElement | null) => void;
  /** 手动加载更早一页（供无障碍或测试触发）。 */
  loadEarlier: () => void;
  /** 立即把指定消息切入挂载窗口。 */
  ensureMessageMounted: (messageId: string) => boolean;
  /** 当前窗口统计信息。 */
  stats: MessageWindowStats;
}

function scheduleIdle(callback: () => void, delayMs = 120): () => void {
  if (typeof window === "undefined") return () => undefined;
  let innerCancel: (() => void) | null = null;
  const timer = window.setTimeout(() => {
    const ric = (
      window as unknown as {
        requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
        cancelIdleCallback?: (id: number) => void;
      }
    ).requestIdleCallback;
    const cic = (
      window as unknown as {
        cancelIdleCallback?: (id: number) => void;
      }
    ).cancelIdleCallback;
    if (typeof ric === "function") {
      const id = ric(callback, { timeout: 240 });
      innerCancel = () => cic?.(id);
    } else {
      callback();
    }
  }, delayMs);
  return () => {
    window.clearTimeout(timer);
    innerCancel?.();
  };
}

export function useMessageWindow({
  turns,
  totalMessages,
  workspaceId,
  scrollRef,
  stickRef,
  controllerRef,
  onStatsChange,
}: {
  turns: MessageTurn[];
  totalMessages: number;
  workspaceId?: string | null;
  scrollRef?: RefObject<HTMLDivElement | null>;
  stickRef?: RefObject<boolean>;
  controllerRef?: RefObject<MessageWindowController | null>;
  onStatsChange?: (stats: MessageWindowStats) => void;
}): MessageWindowState {
  const windowed = totalMessages > WINDOW_MESSAGE_THRESHOLD;
  const listRef = useRef<HTMLDivElement | null>(null);
  const measuredHeightsRef = useRef<Map<string, number>>(new Map());
  const [measureVersion, setMeasureVersion] = useState(0);

  const [range, setRange] = useState<TurnWindowRange>(() =>
    computeInitialTurnRange(turns.length, windowed),
  );
  const rangeRef = useRef(range);
  rangeRef.current = range;

  const prevWorkspaceRef = useRef(workspaceId);
  const prevTotalTurnsRef = useRef(turns.length);
  const anchorRef = useRef<ScrollAnchorSnapshot | null>(null);
  const directionRef = useRef<ScrollDirection>("idle");
  const lastScrollTopRef = useRef<number | null>(null);
  const idleCancelRef = useRef<(() => void) | null>(null);
  const idleConsumedAtTopRef = useRef<number | null>(null);
  const compensatedScrollTopRef = useRef<number | null>(null);
  const measureFrameRef = useRef<number | null>(null);
  const turnsRef = useRef(turns);
  turnsRef.current = turns;

  const resolveScroller = useCallback((): HTMLElement | null => {
    if (scrollRef?.current) return scrollRef.current;
    return listRef.current?.closest<HTMLElement>(".extreme-core-chat") ?? null;
  }, [scrollRef]);

  // 切换对话时清空测量缓存并重置为尾部窗口。
  useEffect(() => {
    if (prevWorkspaceRef.current === workspaceId) return;
    prevWorkspaceRef.current = workspaceId;
    measuredHeightsRef.current.clear();
    anchorRef.current = null;
    directionRef.current = "idle";
    lastScrollTopRef.current = null;
    compensatedScrollTopRef.current = null;
    idleConsumedAtTopRef.current = null;
    prevTotalTurnsRef.current = turns.length;
    setRange(computeInitialTurnRange(turns.length, windowed));
  }, [workspaceId, turns.length, windowed]);

  // 消息增删时平滑收敛窗口：处于底部跟随则自动纳入最新轮次并裁剪远端顶部。
  useEffect(() => {
    const prevTotal = prevTotalTurnsRef.current;
    prevTotalTurnsRef.current = turns.length;
    if (!windowed) {
      setRange((current) =>
        current.start === 0 && current.end === turns.length
          ? current
          : { start: 0, end: turns.length },
      );
      return;
    }
    setRange((current) => {
      const wasAtTail = current.end >= prevTotal;
      if (turns.length > prevTotal && (wasAtTail || stickRef?.current)) {
        const end = turns.length;
        const start = Math.max(0, Math.min(current.start, end - INITIAL_WINDOW_TURNS));
        const trimmedStart =
          end - start > MAX_MOUNTED_TURNS ? Math.max(0, end - MAX_MOUNTED_TURNS) : start;
        if (trimmedStart === current.start && end === current.end) return current;
        return { start: trimmedStart, end };
      }
      if (current.end > turns.length || current.start >= turns.length) {
        return computeInitialTurnRange(turns.length, true);
      }
      return current;
    });
  }, [turns.length, windowed, stickRef]);

  // 增量前缀高度缓存：流式更新最后一条消息时仅 O(1) 刷新末尾偏移，不重扫 5,000 轮。
  const offsetsCacheRef = useRef<{
    turns: readonly MessageTurn[];
    offsets: Float64Array;
    measureVersion: number;
  } | null>(null);

  const offsets = useMemo(() => {
    const next = buildTurnOffsets(
      turns,
      measuredHeightsRef.current,
      offsetsCacheRef.current,
      measureVersion,
    );
    offsetsCacheRef.current = { turns, offsets: next, measureVersion };
    return next;
  }, [turns, measureVersion]);

  const offsetsRef = useRef(offsets);
  offsetsRef.current = offsets;

  const scheduleMeasureFlush = useCallback(() => {
    if (measureFrameRef.current !== null) return;
    measureFrameRef.current = requestAnimationFrame(() => {
      measureFrameRef.current = null;
      setMeasureVersion((v) => v + 1);
    });
  }, []);

  /** 记录当前视口内最靠前的已挂载轮次作为锚点，在向前扩展窗口后补偿 scrollTop 防止画面跳动。 */
  const captureAnchor = useCallback(() => {
    const scroller = resolveScroller();
    const list = listRef.current;
    if (!scroller || !list) return;
    const scrollerRect = scroller.getBoundingClientRect();
    let best: ScrollAnchorSnapshot | null = null;
    let firstFallback: ScrollAnchorSnapshot | null = null;
    const children = list.children;
    for (let i = 0; i < children.length; i += 1) {
      const child = children[i] as HTMLElement;
      const turnKey = child.dataset.chatTurn;
      if (!turnKey) continue;
      const top = child.getBoundingClientRect().top - scrollerRect.top;
      if (!firstFallback) firstFallback = { turnKey, top };
      if (top >= -child.offsetHeight) {
        if (!best || top < best.top) best = { turnKey, top };
      }
    }
    anchorRef.current = best ?? firstFallback;
  }, [resolveScroller]);

  const applyRange = useCallback(
    (next: TurnWindowRange, preserveAnchor: boolean) => {
      const current = rangeRef.current;
      if (next.start === current.start && next.end === current.end) return;
      if (preserveAnchor && next.start < current.start) {
        captureAnchor();
      } else {
        anchorRef.current = null;
      }
      setRange(next);
    },
    [captureAnchor],
  );

  /** 空闲预热：每次真实滚动停顿后按方向静默多预加载一小批历史（同一位置只预热一次，避免连环扩窗）。 */
  const triggerIdlePreload = useCallback(() => {
    idleCancelRef.current?.();
    idleCancelRef.current = null;
    if (!windowed) return;
    const scroller = resolveScroller();
    const anchorTop = Math.round(scroller?.scrollTop ?? -1);
    if (idleConsumedAtTopRef.current === anchorTop) return;
    idleCancelRef.current = scheduleIdle(() => {
      idleCancelRef.current = null;
      idleConsumedAtTopRef.current = anchorTop;
      const latest = rangeRef.current;
      const total = turnsRef.current.length;
      if (total <= 0) return;
      const dir = directionRef.current;
      if (dir === "down" && latest.end < total) {
        const nextEnd = Math.min(total, latest.end + IDLE_PRELOAD_TURNS);
        if (nextEnd - latest.start <= MAX_MOUNTED_TURNS) {
          applyRange({ start: latest.start, end: nextEnd }, false);
        }
        return;
      }
      if (latest.start > 0) {
        const nextStart = Math.max(0, latest.start - IDLE_PRELOAD_TURNS);
        if (latest.end - nextStart <= MAX_MOUNTED_TURNS) {
          applyRange({ start: nextStart, end: latest.end }, true);
        }
      }
    });
  }, [windowed, resolveScroller, applyRange]);

  // 预加载向上扩窗提交后、浏览器绘制前按锚点补偿 scrollTop，确保零视觉跳动。
  useLayoutEffect(() => {
    if (!windowed) return;
    const list = listRef.current;
    if (!list) return;
    let changed = false;
    let anchorNode: HTMLElement | null = null;
    const anchor = anchorRef.current;
    anchorRef.current = null;

    const children = list.children;
    for (let i = 0; i < children.length; i += 1) {
      const child = children[i] as HTMLElement;
      const turnKey = child.dataset.chatTurn;
      if (!turnKey) continue;
      if (anchor && turnKey === anchor.turnKey) anchorNode = child;
      const h = child.offsetHeight;
      if (h > 0) {
        const prev = measuredHeightsRef.current.get(turnKey);
        if (prev === undefined || Math.abs(prev - h) > 2) {
          measuredHeightsRef.current.set(turnKey, h);
          changed = true;
        }
      }
    }

    const scroller = resolveScroller();
    if (scroller) {
      if (stickRef?.current && range.end >= turnsRef.current.length) {
        const before = scroller.scrollTop;
        scroller.scrollTop = scroller.scrollHeight;
        if (scroller.scrollTop !== before) compensatedScrollTopRef.current = scroller.scrollTop;
        lastScrollTopRef.current = scroller.scrollTop;
        idleConsumedAtTopRef.current = Math.round(scroller.scrollTop);
      } else if (anchor && anchorNode) {
        const scrollerRect = scroller.getBoundingClientRect();
        const afterTop = anchorNode.getBoundingClientRect().top - scrollerRect.top;
        const delta = afterTop - anchor.top;
        if (Math.abs(delta) >= 1) {
          scroller.scrollTop += delta;
          compensatedScrollTopRef.current = scroller.scrollTop;
          lastScrollTopRef.current = scroller.scrollTop;
          idleConsumedAtTopRef.current = Math.round(scroller.scrollTop);
        }
      }
    }

    if (changed) {
      scheduleMeasureFlush();
    }
  }, [range.start, range.end, windowed, resolveScroller, stickRef, scheduleMeasureFlush]);

  // 单个共享 ResizeObserver：追踪已挂载轮次因 Markdown 展开、命令折叠等带来的动态高度变化。
  const resizeObserverRef = useRef<ResizeObserver | null>(null);
  const nodeKeyMapRef = useRef<Map<Element, string>>(new Map());
  const keyNodeMapRef = useRef<Map<string, HTMLDivElement>>(new Map());
  const turnRefCacheRef = useRef<Map<string, (node: HTMLDivElement | null) => void>>(new Map());

  useEffect(() => {
    if (!windowed || typeof ResizeObserver === "undefined") return undefined;
    const observer = new ResizeObserver((entries) => {
      let changed = false;
      for (const entry of entries) {
        const key = nodeKeyMapRef.current.get(entry.target);
        if (!key) continue;
        const h =
          entry.borderBoxSize?.[0]?.blockSize ??
          (entry.target as HTMLElement).offsetHeight;
        if (h <= 0) continue;
        const prev = measuredHeightsRef.current.get(key);
        if (prev === undefined || Math.abs(prev - h) > 2) {
          measuredHeightsRef.current.set(key, Math.round(h));
          changed = true;
        }
      }
      if (changed) scheduleMeasureFlush();
    });
    resizeObserverRef.current = observer;
    for (const node of keyNodeMapRef.current.values()) {
      observer.observe(node);
    }
    return () => {
      observer.disconnect();
      resizeObserverRef.current = null;
    };
  }, [windowed, scheduleMeasureFlush]);

  const getTurnRef = useCallback((turnKey: string) => {
    let cb = turnRefCacheRef.current.get(turnKey);
    if (!cb) {
      cb = (node: HTMLDivElement | null) => {
        const prev = keyNodeMapRef.current.get(turnKey);
        if (prev && prev !== node) {
          resizeObserverRef.current?.unobserve(prev);
          nodeKeyMapRef.current.delete(prev);
          keyNodeMapRef.current.delete(turnKey);
        }
        if (node) {
          keyNodeMapRef.current.set(turnKey, node);
          nodeKeyMapRef.current.set(node, turnKey);
          resizeObserverRef.current?.observe(node);
        } else {
          turnRefCacheRef.current.delete(turnKey);
        }
      };
      turnRefCacheRef.current.set(turnKey, cb);
    }
    return cb;
  }, []);

  // 滚动监听（按 rAF 节流）：距窗口边缘进入方向性预加载区即无缝扩窗，大幅拖拽直接二分定位。
  useEffect(() => {
    if (!windowed) return undefined;
    const scroller = resolveScroller();
    if (!scroller) return undefined;
    let frame = 0;

    const evaluate = () => {
      frame = 0;
      const top = scroller.scrollTop;
      const compensated = compensatedScrollTopRef.current;
      compensatedScrollTopRef.current = null;
      if (compensated !== null && Math.abs(top - compensated) < 1) return;
      const prevTop = lastScrollTopRef.current;
      if (prevTop !== null) {
        const delta = top - prevTop;
        if (delta < -2) directionRef.current = "up";
        else if (delta > 2) directionRef.current = "down";
      }
      lastScrollTopRef.current = top;

      const current = rangeRef.current;
      const next = computeNextRangeForScroll({
        current,
        offsets: offsetsRef.current,
        scrollTop: top,
        clientHeight: scroller.clientHeight,
        direction: directionRef.current,
      });
      if (next !== current) {
        const isBigJump =
          next.end <= current.start || next.start >= current.end;
        applyRange(next, !isBigJump);
      }
      triggerIdlePreload();
    };

    const onScroll = () => {
      if (frame) return;
      frame = requestAnimationFrame(evaluate);
    };

    scroller.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [windowed, resolveScroller, applyRange, triggerIdlePreload]);

  // 超长对话首次挂载后立即安排一次空闲预热，让用户第一次向上翻阅时零等待。
  useEffect(() => {
    if (!windowed) return undefined;
    triggerIdlePreload();
    return () => {
      idleCancelRef.current?.();
      idleCancelRef.current = null;
    };
  }, [windowed, workspaceId, triggerIdlePreload]);

  useEffect(
    () => () => {
      idleCancelRef.current?.();
      if (measureFrameRef.current !== null) cancelAnimationFrame(measureFrameRef.current);
    },
    [],
  );

  const loadEarlier = useCallback(() => {
    const current = rangeRef.current;
    if (current.start <= 0) return;
    const nextStart = Math.max(0, current.start - 16);
    const nextEnd =
      current.end - nextStart > MAX_MOUNTED_TURNS
        ? nextStart + MAX_MOUNTED_TURNS
        : current.end;
    applyRange({ start: nextStart, end: nextEnd }, true);
  }, [applyRange]);

  const jumpToTurnIndex = useCallback(
    (turnIndex: number) => {
      const total = turnsRef.current.length;
      if (total === 0) return;
      const clamped = Math.max(0, Math.min(total - 1, turnIndex));
      const scroller = resolveScroller();
      if (windowed) {
        const next = computeCenteredTurnRange(clamped, total);
        applyRange(next, false);
      }
      if (scroller) {
        const estimatedTop = offsetsRef.current[clamped] ?? 0;
        const targetTop = Math.max(0, estimatedTop - 16);
        scroller.scrollTop = targetTop;
        lastScrollTopRef.current = targetTop;
        requestAnimationFrame(() => {
          const turnKey = turnsRef.current[clamped]?.key;
          if (!turnKey) return;
          const el = scroller.querySelector<HTMLElement>(
            `[data-chat-turn="${turnKey.replace(/"/g, '\\"')}"]`,
          );
          if (!el) return;
          const exactTop = Math.max(
            0,
            scroller.scrollTop + el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 12,
          );
          if (Math.abs(scroller.scrollTop - exactTop) > 4) {
            scroller.scrollTop = exactTop;
            lastScrollTopRef.current = exactTop;
          }
        });
      }
    },
    [windowed, resolveScroller, applyRange],
  );

  const ensureMessageMounted = useCallback(
    (messageId: string): boolean => {
      if (!windowed) return true;
      const targetIndex = findTurnIndexForMessage(turnsRef.current, messageId);
      if (targetIndex < 0) return false;
      const current = rangeRef.current;
      if (targetIndex >= current.start && targetIndex < current.end) return true;
      const next = computeCenteredTurnRange(targetIndex, turnsRef.current.length);
      applyRange(next, false);
      const scroller = resolveScroller();
      if (scroller) {
        const estimatedTop = offsetsRef.current[targetIndex] ?? 0;
        const nextTop = Math.max(0, estimatedTop - 24);
        scroller.scrollTop = nextTop;
        lastScrollTopRef.current = nextTop;
      }
      return true;
    },
    [windowed, applyRange, resolveScroller],
  );

  const jumpToBottom = useCallback(() => {
    if (!windowed) return;
    const next = computeInitialTurnRange(turnsRef.current.length, true);
    applyRange(next, false);
  }, [windowed, applyRange]);

  const clampedStart = windowed ? Math.max(0, Math.min(range.start, turns.length)) : 0;
  const clampedEnd = windowed
    ? Math.max(clampedStart, Math.min(range.end, turns.length))
    : turns.length;

  const visibleTurns = useMemo(
    () => (windowed ? turns.slice(clampedStart, clampedEnd) : turns),
    [windowed, turns, clampedStart, clampedEnd],
  );

  const topSpacerPx = windowed ? Math.round(offsets[clampedStart] ?? 0) : 0;
  const bottomSpacerPx = windowed
    ? Math.max(0, Math.round((offsets[turns.length] ?? 0) - (offsets[clampedEnd] ?? 0)))
    : 0;
  const totalHeightPx = Math.round(offsets[turns.length] ?? 0);

  const stats = useMemo<MessageWindowStats>(
    () => ({
      windowed,
      totalTurns: turns.length,
      totalMessages,
      mountedTurns: visibleTurns.length,
      start: clampedStart,
      end: clampedEnd,
      topSpacerPx,
      bottomSpacerPx,
      totalHeightPx,
      direction: directionRef.current,
    }),
    [
      windowed,
      turns.length,
      totalMessages,
      visibleTurns.length,
      clampedStart,
      clampedEnd,
      topSpacerPx,
      bottomSpacerPx,
      totalHeightPx,
    ],
  );

  const statsRef = useRef(stats);
  statsRef.current = stats;

  useEffect(() => {
    onStatsChange?.(stats);
  }, [onStatsChange, stats]);

  useEffect(() => {
    if (!controllerRef) return undefined;
    controllerRef.current = {
      ensureMessageMounted,
      jumpToTurnIndex,
      jumpToBottom,
      getStats: () => statsRef.current,
    };
    return () => {
      controllerRef.current = null;
    };
  }, [controllerRef, ensureMessageMounted, jumpToTurnIndex, jumpToBottom]);

  return {
    windowed,
    range: { start: clampedStart, end: clampedEnd },
    visibleTurns,
    topSpacerPx,
    bottomSpacerPx,
    totalTurns: turns.length,
    listRef,
    getTurnRef,
    loadEarlier,
    ensureMessageMounted,
    stats,
  };
}
