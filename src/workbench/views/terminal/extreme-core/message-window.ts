/**
 * 长对话消息窗口化（懒加载 + 方向性预加载）纯计算模块。
 *
 * 设计目标：
 * - 普通对话（总消息数 <= `WINDOW_MESSAGE_THRESHOLD`）保持零开销全量渲染；
 * - 超长对话（例如 10,000 条消息 / 5,000 轮）始终只挂载视口附近 + 预加载缓冲区内的轮次，
 *   DOM 节点数严格受控，首屏、滚动、拖拽滚动条、流式输出均不卡顿；
 * - 上下两端使用精准累计高度占位（优先真实测量高度，未测量部分按文本/片段特征估算），
 *   滚动条比例真实、向上预加载后可按实际高度差做像素级锚点补偿，避免跳动。
 */
import type { ExtremeMessage } from "@/stores/extreme-store";

export interface MessageTurnEntry {
  message: ExtremeMessage;
  index: number;
}

export interface MessageTurn {
  key: string;
  messages: MessageTurnEntry[];
}

export interface TurnWindowRange {
  /** 包含的起始轮次索引（闭区间）。 */
  start: number;
  /** 结束轮次索引（开区间）。 */
  end: number;
}

export type ScrollDirection = "up" | "down" | "idle";

/** 超过该消息数时启用窗口懒加载与预加载。 */
export const WINDOW_MESSAGE_THRESHOLD = 80;
/** 首次打开超长对话时从末尾渲染的轮次数（约 32 条消息 / 3~4 屏内容，保证瞬间首屏）。 */
export const INITIAL_WINDOW_TURNS = 16;
/** 滚动接近当前窗口边界多少像素时提前触发预加载（约 1.5 屏提前量）。 */
export const PRELOAD_MARGIN_PX = 1000;
/** 沿着当前滚动方向的额外前瞻预加载提前量（px）。 */
export const DIRECTIONAL_PRELOAD_BOOST_PX = 800;
/** 每次滚近边界时向前/向后预加载的轮次数（小批次挂载保证单帧耗时低）。 */
export const PRELOAD_BATCH_TURNS = 8;
/** 空闲预热时向滚动方向多预加载的轮次数（每次停顿至多预热一次，不连环扩窗）。 */
export const IDLE_PRELOAD_TURNS = 6;
/** 内存中同时挂载在 DOM 的最大轮次数上限（超出时从远离视口的一端回收）。 */
export const MAX_MOUNTED_TURNS = 36;
/** 大幅拖拽滚动条跳转时，目标位置前后各挂载的缓冲区轮次数。 */
export const JUMP_OVERSCAN_TURNS = 10;
/** 左侧时间轴最多渲染的刻度数（超长对话下均匀抽样并保留首/末/当前轮）。 */
export const MAX_TIMELINE_TICKS = 100;

/** 零分配统计换行数（避免 `text.split("\n")` 在 10,000 条消息下制造大量临时数组）。 */
function countNewlines(text: string): number {
  let count = 0;
  let pos = text.indexOf("\n");
  while (pos !== -1) {
    count += 1;
    pos = text.indexOf("\n", pos + 1);
  }
  return count;
}

/**
 * 将扁平消息流按用户提问切分成轮次，确保同一轮的提问与回复绝不被窗口截断。
 *
 * 增量快路径：若仅最后一条消息发生变化（流式逐 token 输出的常见场景），
 * 直接复用前 `turns.length - 1` 个轮次对象，避免 10,000 条消息下每帧 O(N) 重建。
 */
export function groupMessagesIntoTurns(
  messages: ExtremeMessage[],
  prev?: { messages: ExtremeMessage[]; turns: MessageTurn[] } | null,
): MessageTurn[] {
  if (prev && messages === prev.messages) return prev.turns;
  if (
    prev &&
    prev.turns.length > 0 &&
    messages.length === prev.messages.length &&
    messages.length >= 1
  ) {
    const lastIdx = messages.length - 1;
    const prevLast = prev.messages[lastIdx];
    const nextLast = messages[lastIdx];
    if (prevLast !== nextLast && prevLast.id === nextLast.id && prevLast.role === nextLast.role) {
      // 必须确认前面所有消息引用均未变动（10,000 次引用对比 < 0.05ms），绝不吞掉对中间消息的补丁。
      let prefixUnchanged = true;
      for (let i = 0; i < lastIdx; i += 1) {
        if (messages[i] !== prev.messages[i]) {
          prefixUnchanged = false;
          break;
        }
      }
      if (prefixUnchanged) {
        const nextTurns = prev.turns.slice();
        const tailTurn = nextTurns[nextTurns.length - 1];
        const tailMessages = tailTurn.messages.slice();
        tailMessages[tailMessages.length - 1] = { message: nextLast, index: lastIdx };
        nextTurns[nextTurns.length - 1] = { key: tailTurn.key, messages: tailMessages };
        return nextTurns;
      }
    }
  }

  const turns: MessageTurn[] = [];
  for (let index = 0; index < messages.length; index += 1) {
    const message = messages[index];
    if (message.role === "user" || turns.length === 0) {
      turns.push({ key: message.id, messages: [] });
    }
    turns[turns.length - 1].messages.push({ message, index });
  }
  return turns;
}

/** 按消息文本长度、换行与结构化片段估算单轮高度（px），仅在尚未真实测量时使用。 */
export function estimateTurnHeight(turn: MessageTurn): number {
  let height = 28;
  for (let i = 0; i < turn.messages.length; i += 1) {
    const message = turn.messages[i].message;
    const text = message.text ?? "";
    const newlineCount = text ? countNewlines(text) : 0;
    const wrappedLines = Math.ceil(text.length / 64);
    const lines = Math.max(1, Math.min(40, Math.max(wrappedLines, newlineCount + 1)));
    const base = message.role === "user" ? 44 : 52;
    let richExtra = (message.parts?.length ?? 0) * 32;
    if (message.role === "assistant" && text.length > 40) {
      if (text.includes("```")) richExtra += 84;
      if (text.includes("\n|")) richExtra += 108;
    }
    height += base + lines * 20 + richExtra;
  }
  return height;
}

/**
 * 构建所有轮次的前缀高度数组（长度 = `turns.length + 1`）。
 *
 * `offsets[i]` 表示第 `i` 轮顶部相对列表顶部的偏移，`offsets[turns.length]` 为总高度。
 * 10,000 条消息（5,000 轮）单次构建耗时 < 1ms；末尾流式增量更新走 O(1) 快路径。
 */
export function buildTurnOffsets(
  turns: readonly MessageTurn[],
  measuredHeights: ReadonlyMap<string, number>,
  prev?: {
    turns: readonly MessageTurn[];
    offsets: Float64Array;
    measureVersion: number;
  } | null,
  measureVersion = 0,
): Float64Array {
  const n = turns.length;
  if (
    prev &&
    n > 0 &&
    prev.measureVersion === measureVersion &&
    prev.turns.length === n &&
    prev.offsets.length === n + 1 &&
    prev.turns[0] === turns[0] &&
    (n === 1 || prev.turns[n - 2] === turns[n - 2])
  ) {
    if (prev.turns[n - 1] === turns[n - 1]) return prev.offsets;
    const nextOffsets = new Float64Array(prev.offsets);
    const tail = turns[n - 1];
    const measured = measuredHeights.get(tail.key);
    const tailHeight =
      measured !== undefined && measured > 0 ? measured : estimateTurnHeight(tail);
    nextOffsets[n] = nextOffsets[n - 1] + tailHeight;
    return nextOffsets;
  }

  const offsets = new Float64Array(n + 1);
  let acc = 0;
  for (let i = 0; i < n; i += 1) {
    offsets[i] = acc;
    const measured = measuredHeights.get(turns[i].key);
    acc += measured !== undefined && measured > 0 ? measured : estimateTurnHeight(turns[i]);
  }
  offsets[n] = acc;
  return offsets;
}

/** 二分查找偏移量 `offsetPx` 所在的轮次索引（O(log N)）。 */
export function findTurnIndexAtOffset(offsets: Float64Array, offsetPx: number): number {
  const totalTurns = Math.max(0, offsets.length - 1);
  if (totalTurns === 0) return 0;
  if (offsetPx <= 0) return 0;
  if (offsetPx >= offsets[totalTurns]) return totalTurns - 1;

  let lo = 0;
  let hi = totalTurns - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (offsets[mid] <= offsetPx) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** 计算初始尾锚定窗口：优先展示最新轮次。 */
export function computeInitialTurnRange(totalTurns: number, enabled: boolean): TurnWindowRange {
  if (!enabled || totalTurns <= INITIAL_WINDOW_TURNS) {
    return { start: 0, end: totalTurns };
  }
  return {
    start: Math.max(0, totalTurns - INITIAL_WINDOW_TURNS),
    end: totalTurns,
  };
}

/** 将窗口对齐并钳位到合法范围；若当前处于尾锚定且有新轮次到来，自动向后跟进并裁剪顶部。 */
export function reconcileTurnRange(
  current: TurnWindowRange,
  prevTotalTurns: number,
  nextTotalTurns: number,
  enabled: boolean,
  stickToBottom: boolean,
): TurnWindowRange {
  if (!enabled || nextTotalTurns === 0) {
    return { start: 0, end: nextTotalTurns };
  }
  const wasAtTail = current.end >= prevTotalTurns;
  if (nextTotalTurns > prevTotalTurns && (wasAtTail || stickToBottom)) {
    const end = nextTotalTurns;
    const start = Math.max(0, Math.min(current.start, end - INITIAL_WINDOW_TURNS));
    const trimmedStart =
      end - start > MAX_MOUNTED_TURNS ? Math.max(0, end - MAX_MOUNTED_TURNS) : start;
    return { start: trimmedStart, end };
  }
  const end = Math.min(nextTotalTurns, Math.max(current.end, INITIAL_WINDOW_TURNS));
  const start = Math.min(current.start, Math.max(0, end - 1));
  if (end - start > MAX_MOUNTED_TURNS) {
    return { start: end - MAX_MOUNTED_TURNS, end };
  }
  return { start, end };
}

/** 计算某条消息所属的轮次索引（定位跳转用）。 */
export function findTurnIndexForMessage(
  turns: readonly MessageTurn[],
  messageId: string,
): number {
  for (let i = 0; i < turns.length; i += 1) {
    const turn = turns[i];
    if (turn.key === messageId) return i;
    for (let j = 0; j < turn.messages.length; j += 1) {
      if (turn.messages[j].message.id === messageId) return i;
    }
  }
  return -1;
}

/** 生成以目标轮次为中心的挂载窗口（用于时间轴点击跳转或滚动条大幅拖拽）。 */
export function computeCenteredTurnRange(
  targetTurnIndex: number,
  totalTurns: number,
  overscan = JUMP_OVERSCAN_TURNS,
): TurnWindowRange {
  if (totalTurns === 0) return { start: 0, end: 0 };
  const clamped = Math.max(0, Math.min(totalTurns - 1, targetTurnIndex));
  const start = Math.max(0, clamped - overscan);
  const end = Math.min(totalTurns, clamped + overscan + 1);
  return { start, end };
}

/**
 * 根据当前滚动视口位置与滚动方向计算下一次懒加载/预加载窗口。
 *
 * - 常规向上/向下滚动：沿滚动方向放大前瞻预加载提前量，接近边界即无缝扩窗并回收远端；
 * - 大幅跳转（滚动条直拖到未挂载区域之外）：直接二分重定位到视口中心附近窗口。
 */
export function computeNextRangeForScroll(params: {
  current: TurnWindowRange;
  offsets: Float64Array;
  scrollTop: number;
  clientHeight: number;
  direction?: ScrollDirection;
  preloadMarginPx?: number;
  batchTurns?: number;
  maxMountedTurns?: number;
}): TurnWindowRange {
  const {
    current,
    offsets,
    scrollTop,
    clientHeight,
    direction = "idle",
    preloadMarginPx = PRELOAD_MARGIN_PX,
    batchTurns = PRELOAD_BATCH_TURNS,
    maxMountedTurns = MAX_MOUNTED_TURNS,
  } = params;

  const totalTurns = Math.max(0, offsets.length - 1);
  if (totalTurns === 0) return { start: 0, end: 0 };

  const viewTop = Math.max(0, scrollTop);
  const viewBottom = viewTop + Math.max(clientHeight, 400);
  const windowTop = offsets[current.start];
  const windowBottom = offsets[current.end];

  const topMargin =
    preloadMarginPx + (direction === "up" ? DIRECTIONAL_PRELOAD_BOOST_PX : 0);
  const bottomMargin =
    preloadMarginPx + (direction === "down" ? DIRECTIONAL_PRELOAD_BOOST_PX : 0);

  // 大幅拖拽滚动条，视口已完全跳出当前挂载区：直接二分重定位，避免逐批加载卡顿。
  if (
    viewBottom < windowTop - topMargin * 2 ||
    viewTop > windowBottom + bottomMargin * 2
  ) {
    const centerTurn = findTurnIndexAtOffset(offsets, viewTop + (viewBottom - viewTop) * 0.5);
    return computeCenteredTurnRange(centerTurn, totalTurns);
  }

  let nextStart = current.start;
  let nextEnd = current.end;

  // 接近顶部边界：提前预加载更早的历史轮次。
  if (nextStart > 0 && viewTop - windowTop < topMargin) {
    nextStart = Math.max(0, nextStart - batchTurns);
    if (nextEnd - nextStart > maxMountedTurns) {
      const visibleEnd = findTurnIndexAtOffset(offsets, viewBottom + bottomMargin) + 1;
      nextEnd = Math.min(
        totalTurns,
        Math.max(nextStart + maxMountedTurns, Math.min(nextEnd, visibleEnd)),
      );
      if (nextEnd - nextStart > maxMountedTurns) {
        nextEnd = Math.min(totalTurns, nextStart + maxMountedTurns);
      }
    }
  }

  // 接近底部边界：提前预加载后续轮次。
  if (nextEnd < totalTurns && windowBottom - viewBottom < bottomMargin) {
    nextEnd = Math.min(totalTurns, nextEnd + batchTurns);
    if (nextEnd - nextStart > maxMountedTurns) {
      const visibleStart = findTurnIndexAtOffset(offsets, Math.max(0, viewTop - topMargin));
      nextStart = Math.max(
        0,
        Math.min(nextEnd - maxMountedTurns, Math.max(nextStart, visibleStart)),
      );
      if (nextEnd - nextStart > maxMountedTurns) {
        nextStart = Math.max(0, nextEnd - maxMountedTurns);
      }
    }
  }

  if (nextStart === current.start && nextEnd === current.end) return current;
  return { start: nextStart, end: nextEnd };
}

/**
 * 超长对话时间轴抽样：
 * 轮次 <= `maxTicks` 原样返回；超过时均匀抽样并强制保留首轮、末轮与当前活跃轮，
 * 避免 5,000 轮对话在左侧细刻度栏挂载 5,000 个 Tooltip 节点导致主线程卡顿。
 */
export function sampleTimelineIndices(
  total: number,
  activeIndex: number | null,
  maxTicks = MAX_TIMELINE_TICKS,
): number[] {
  if (total <= 0) return [];
  if (total <= maxTicks) {
    const all = new Array<number>(total);
    for (let i = 0; i < total; i += 1) all[i] = i;
    return all;
  }
  const picked = new Set<number>([0, total - 1]);
  if (activeIndex !== null && activeIndex >= 0 && activeIndex < total) {
    picked.add(activeIndex);
  }
  const slots = Math.max(2, maxTicks - picked.size);
  const step = (total - 1) / (slots + 1);
  for (let i = 1; i <= slots; i += 1) {
    picked.add(Math.min(total - 1, Math.max(0, Math.round(i * step))));
  }
  return [...picked].sort((a, b) => a - b);
}
