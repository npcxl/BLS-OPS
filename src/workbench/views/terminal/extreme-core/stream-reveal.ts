/**
 * 流式对话的**平滑放出节拍器**与**尾巴 Markdown 自愈**（纯函数，便于单测）。
 *
 * 解决两类"一下子全崩出来、像卡住了一样"的体感问题：
 * 1. 网络/模型突发大块数据，或流式刚结束 / 紧接工具调用时剩余缓存被一帧倒光；
 * 2. 正在增长的末尾段落长期停在纯文本，直到空行或结束才突然整块炸成富文本。
 */

const MIN_STREAM_CPS = 68;
const MAX_STREAM_CPS = 760;
const MIN_DRAIN_CPS = 560;
const DRAIN_TARGET_SECONDS = 0.18;
const DEFAULT_CHUNK_INTERVAL_MS = 120;
const MIN_HORIZON_MS = 85;
const MAX_HORIZON_MS = 240;
const EWMA_ALPHA = 0.28;
const SEGMENT_WINDOW = 32;

const clamp = (value: number, min: number, max: number): number =>
  value < min ? min : value > max ? max : value;

function isHighSurrogate(text: string, index: number): boolean {
  const code = text.charCodeAt(index);
  return code >= 0xd800 && code <= 0xdbff;
}

function alignToCodePoint(text: string, length: number): number {
  if (length <= 0 || length >= text.length) return clamp(length, 0, text.length);
  return isHighSurrogate(text, length - 1) ? length + 1 : length;
}

type GraphemeSegmenter = {
  segment(input: string): Iterable<{ index: number; segment: string }>;
};

let cachedSegmenter: GraphemeSegmenter | null | undefined;

function getSegmenter(): GraphemeSegmenter | null {
  if (cachedSegmenter !== undefined) return cachedSegmenter;
  const Ctor =
    typeof Intl !== "undefined"
      ? (Intl as unknown as { Segmenter?: new (locale?: string, opts?: { granularity: string }) => GraphemeSegmenter }).Segmenter
      : undefined;
  cachedSegmenter = typeof Ctor === "function" ? new Ctor(undefined, { granularity: "grapheme" }) : null;
  return cachedSegmenter;
}

/**
 * 把字符切点对齐到完整的字素簇边界：永不把 emoji、变体选择器或代理对劈成两半。
 */
export function alignToGraphemeBoundary(text: string, length: number): number {
  if (length <= 0) return 0;
  if (length >= text.length) return text.length;
  const seg = getSegmenter();
  if (!seg) return alignToCodePoint(text, length);
  const start = Math.max(0, alignToCodePoint(text, length - SEGMENT_WINDOW));
  const end = Math.min(text.length, alignToCodePoint(text, length + SEGMENT_WINDOW));
  for (const { index, segment } of seg.segment(text.slice(start, end))) {
    const clusterStart = start + index;
    const clusterEnd = clusterStart + segment.length;
    if (clusterStart >= length) return clusterStart;
    if (clusterEnd >= length) return clusterEnd;
  }
  return end;
}

/**
 * 计算两段文本的公共前缀长度（不劈开代理对）。
 *
 * 当终态文本被轻度规整（如收掉尾随空白、折叠连续空行、去重服务表）时，
 * 复用公共前缀平滑续放，避免直接跳变把整段内容一次性拍上屏。
 */
export function commonPrefixLength(a: string, b: string): number {
  const limit = Math.min(a.length, b.length);
  let i = 0;
  while (i < limit && a.charCodeAt(i) === b.charCodeAt(i)) i += 1;
  if (i > 0 && i < limit && isHighSurrogate(a, i - 1)) i -= 1;
  return i;
}

/** 按新 chunk 到达间隔更新 EWMA 节奏估计。 */
export function updateChunkInterval(previousMs: number, observedMs: number): number {
  const sample = clamp(observedMs, 30, 500);
  return clamp((1 - EWMA_ALPHA) * previousMs + EWMA_ALPHA * sample, MIN_HORIZON_MS, MAX_HORIZON_MS);
}

export const INITIAL_CHUNK_INTERVAL_MS = DEFAULT_CHUNK_INTERVAL_MS;

export interface RevealStepInput {
  remaining: number;
  deltaMs: number;
  chunkIntervalMs: number;
  draining: boolean;
  credit: number;
}

export interface RevealStepResult {
  advance: number;
  credit: number;
}

/**
 * 计算本帧应推进的 UTF-16 字符数与结余分数。
 *
 * * 流式进行中：按 chunk 到达节奏平滑追赶，突发大块数据平滑展开而非一帧倾倒；
 * * 收尾排空期（`draining`）：温和加速在 ~240ms 内自然播完，不突兀截断也不拖延。
 */
export function computeRevealStep({
  remaining,
  deltaMs,
  chunkIntervalMs,
  draining,
  credit,
}: RevealStepInput): RevealStepResult {
  if (remaining <= 0) return { advance: 0, credit: 0 };
  const clampedDeltaSec = clamp(deltaMs, 4, 64) / 1000;
  let cps: number;
  if (draining) {
    const drainCap = Math.max(1800, remaining / 0.18);
    cps = clamp(remaining / DRAIN_TARGET_SECONDS, MIN_DRAIN_CPS, drainCap);
  } else {
    const horizonSec = clamp(chunkIntervalMs, MIN_HORIZON_MS, MAX_HORIZON_MS) / 1000;
    // 正常突发限制在顺滑流速内；极端超大积压 (>2500 字) 温和抬高上限避免落后太久。
    const dynamicMax = Math.max(MAX_STREAM_CPS, remaining / 1.4);
    cps = clamp(remaining / horizonSec, MIN_STREAM_CPS, dynamicMax);
  }
  const nextCredit = credit + cps * clampedDeltaSec;
  const advance = Math.min(remaining, Math.floor(nextCredit));
  if (advance <= 0) return { advance: 0, credit: nextCredit };
  return { advance, credit: nextCredit - advance };
}

/** 判断文本末尾是否处于未闭合的代码围栏（``` / ~~~）内。 */
function endsInsideOpenFence(text: string): boolean {
  if (!text.includes("```") && !text.includes("~~~")) return false;
  const line = /^[ \t]{0,3}(`{3,}|~{3,})([^\n]*)$/gm;
  let open: { marker: string } | null = null;
  for (const match of text.matchAll(line)) {
    const marker = match[1];
    const rest = match[2] ?? "";
    if (!open) {
      open = { marker };
      continue;
    }
    const closes =
      marker[0] === open.marker[0] &&
      marker.length >= open.marker.length &&
      rest.trim() === "";
    if (closes) open = null;
  }
  return open !== null;
}

/**
 * 为正在流式增长的末尾块补全未闭合的行内语法（行内代码 `` ` ``、加粗 `**`）。
 *
 * 设计约束：
 * * 绝不隐藏任何已到达的正文、表格或代码块（表格逐行实时渲染，代码块逐行实时渲染）；
 * * 仅在非围栏代码内、且末尾行确有未闭合标记及有效正文时补齐收尾，消除 `**标题` 闪烁。
 */
export function healStreamingTail(tail: string): string {
  if (!tail || !tail.trim()) return tail;
  if (endsInsideOpenFence(tail)) return tail;

  const lastNewline = tail.lastIndexOf("\n");
  const lastLine = lastNewline >= 0 ? tail.slice(lastNewline + 1) : tail;
  if (!lastLine.trim()) return tail;

  // 正在输入围栏开头（如行首 `` 或 ```）不补行内反引号。
  if (/^[ \t]{0,3}`{1,3}[^\n`]*$/.test(lastLine) && lastLine.trimStart().startsWith("``")) {
    return tail;
  }

  let suffix = "";
  let inInlineCode = false;
  let lastBacktickIndex = -1;
  let boldCount = 0;
  let lastBoldIndex = -1;

  for (let i = 0; i < lastLine.length; i += 1) {
    const ch = lastLine[i];
    if (ch === "\\" && i + 1 < lastLine.length) {
      i += 1;
      continue;
    }
    if (ch === "`") {
      // 跳过连续反引号（双反引号 / 围栏）
      if (lastLine[i + 1] === "`") {
        while (i + 1 < lastLine.length && lastLine[i + 1] === "`") i += 1;
        continue;
      }
      inInlineCode = !inInlineCode;
      if (inInlineCode) lastBacktickIndex = i;
      continue;
    }
    if (!inInlineCode && ch === "*" && lastLine[i + 1] === "*") {
      // 跳过 ***（粗斜体）以免误判
      if (lastLine[i + 2] === "*") {
        i += 2;
        continue;
      }
      boldCount += 1;
      lastBoldIndex = i;
      i += 1;
    }
  }

  if (inInlineCode && lastBacktickIndex >= 0) {
    const inside = lastLine.slice(lastBacktickIndex + 1);
    if (inside.trim().length > 0) suffix += "`";
  }
  if (boldCount % 2 === 1 && lastBoldIndex >= 0) {
    const afterBold = lastLine.slice(lastBoldIndex + 2);
    if (afterBold.trim().length > 0) suffix += "**";
  }

  return suffix ? tail + suffix : tail;
}
