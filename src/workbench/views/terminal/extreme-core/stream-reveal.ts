/**
 * 流式对话的**平滑放出节拍器**与**尾巴 Markdown 自愈**（纯函数，便于单测）。
 *
 * 解决两类"一下子全崩出来、像卡住了一样"的体感问题：
 * 1. 网络/模型突发大块数据，或流式刚结束 / 紧接工具调用时剩余缓存被一帧倒光；
 * 2. 正在增长的末尾段落长期停在纯文本，直到空行或结束才突然整块炸成富文本。
 */

const MIN_STREAM_CPS = 55;
const MAX_STREAM_CPS = 135;
const MAX_BURST_STREAM_CPS = 260;
const MIN_DRAIN_CPS = 105;
const MAX_DRAIN_CPS = 185;
const MAX_LARGE_DRAIN_CPS = 360;
const DRAIN_TARGET_SECONDS = 1.1;
const DEFAULT_CHUNK_INTERVAL_MS = 240;
const MIN_HORIZON_MS = 220;
const MAX_HORIZON_MS = 420;
const EWMA_ALPHA = 0.25;
const SEGMENT_WINDOW = 32;

/** 统一批出字节拍（ms）：一批一批节奏感浮现，避免逐字抖动或整段倾倒。 */
export const REVEAL_BATCH_INTERVAL_MS = 68;
/** 最后一批朦胧动效落稳时间（ms），与 x-markdown-fade-in 时长对齐避免尾帧硬切。 */
export const REVEAL_SETTLE_MS = 520;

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

const ASCII_WORD_CHAR = /[A-Za-z0-9_./-]/;
const PHRASE_BREAK_CHAR = /[，。、；：！？,.!?;:\s]/;

/**
 * 把一批出字的切点对齐到自然词组/标点边界：
 * - 永不把 emoji 或代理对劈成两半；
 * - 不在英文单词或标识符中间硬切（最多顺延 6 字符带出整词）；
 * - 前方 1~4 字符内恰好遇到标点/空白/换行时顺带收齐短语，一批一批读起来更顺眼。
 */
export function alignToBatchBoundary(text: string, length: number): number {
  let end = alignToGraphemeBoundary(text, length);
  if (end <= 0 || end >= text.length) return end;

  // 不在连续 Markdown 语法符（如 ** / ``）中间切断
  if (
    (text[end - 1] === "*" && text[end] === "*") ||
    (text[end - 1] === "`" && text[end] === "`")
  ) {
    while (end < text.length && text[end] === text[end - 1]) end += 1;
    return alignToGraphemeBoundary(text, end);
  }

  // 英文词 / 路径标识符：最多顺延 6 字符带出完整词
  if (ASCII_WORD_CHAR.test(text[end - 1]) && ASCII_WORD_CHAR.test(text[end])) {
    const wordLimit = Math.min(text.length, end + 6);
    let cursor = end;
    while (cursor < wordLimit && ASCII_WORD_CHAR.test(text[cursor])) cursor += 1;
    if (cursor < text.length && !ASCII_WORD_CHAR.test(text[cursor])) {
      end = cursor;
    }
  }

  // 前方 1~4 字符内遇到标点或换行，顺手把短语收完整
  const phraseLimit = Math.min(text.length, end + 4);
  for (let i = end; i < phraseLimit; i += 1) {
    if (PHRASE_BREAK_CHAR.test(text[i])) {
      end = i + 1;
      break;
    }
  }

  return alignToGraphemeBoundary(text, end);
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
 * * 流式进行中：维持自然可读的顺滑流速（约 42~160 字/秒），把突发大块数据平滑拆帧，
 *   不再一次倾倒半屏文字；仅在超长积压时温和提速避免落后过久。
 * * 收尾排空期（`draining`）：在约 0.7s 起步的柔和节奏内播完剩余内容（典型回复
 *   约 115~280 字/秒），彻底消除「正在整理 → 突然整段炸出来」的生硬跳变。
 */
export function computeRevealStep({
  remaining,
  deltaMs,
  chunkIntervalMs,
  draining,
  credit,
}: RevealStepInput): RevealStepResult {
  if (remaining <= 0) return { advance: 0, credit: 0 };
  const clampedDeltaSec = clamp(deltaMs, 4, 140) / 1000;
  let cps: number;
  if (draining) {
    // 中短回复保持与流式一致的从容节奏，仅对超大积压温和提速避免拖沓。
    const drainCap =
      remaining > 700
        ? clamp(remaining / 2.2, MAX_DRAIN_CPS, MAX_LARGE_DRAIN_CPS)
        : MAX_DRAIN_CPS;
    cps = clamp(remaining / DRAIN_TARGET_SECONDS, MIN_DRAIN_CPS, drainCap);
  } else {
    const horizonSec = clamp(chunkIntervalMs, MIN_HORIZON_MS, MAX_HORIZON_MS) / 1000;
    // 统一锁定在舒适可读的匀速带（55~135 字/秒）；仅超长积压 (>650 字) 温和提速。
    const dynamicMax =
      remaining > 650
        ? clamp(remaining / 2.6, MAX_STREAM_CPS, MAX_BURST_STREAM_CPS)
        : MAX_STREAM_CPS;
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
