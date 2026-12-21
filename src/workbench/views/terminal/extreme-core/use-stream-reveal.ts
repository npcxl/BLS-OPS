import { useEffect, useRef, useState } from "react";
import {
  alignToBatchBoundary,
  commonPrefixLength,
  computeRevealStep,
  INITIAL_CHUNK_INTERVAL_MS,
  REVEAL_BATCH_INTERVAL_MS,
  REVEAL_SETTLE_MS,
  updateChunkInterval,
} from "./stream-reveal";

const INITIAL_FRESH_BURST_THRESHOLD = 28;
const INITIAL_FRESH_BATCH_CHARS = 12;
// 终态有时会一次带回数千字。按剩余时间均摊，避免任务已结束还要等几十秒。
const MAX_DRAIN_MS = 1200;

function firstBatch(content: string): string {
  return content.length > INITIAL_FRESH_BURST_THRESHOLD
    ? content.slice(0, alignToBatchBoundary(content, INITIAL_FRESH_BATCH_CHARS))
    : content;
}

// Corrections can replace the entire opening. Never emit an empty frame or
// paint the superseded text while waiting for the next reveal tick.
function reconcileShown(shown: string, content: string): string {
  if (content.startsWith(shown)) return shown;
  const prefix = commonPrefixLength(shown, content);
  return prefix >= INITIAL_FRESH_BATCH_CHARS ? content.slice(0, prefix) : firstBatch(content);
}

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined") return false;
  if (document.querySelector('.extreme-core[data-motion="reduced"]')) return true;
  return window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ?? false;
}

function nowMs(): number {
  return typeof performance !== "undefined" ? performance.now() : Date.now();
}

export interface StreamRevealState {
  /** 当前应渲染的文本（流式期间按统一节奏一批一批推进）。 */
  text: string;
  /** 是否仍处于流式 / 排空 / 尾批淡入完成阶段。 */
  active: boolean;
  /** 前端分批缓冲是否仍有未吐完的字符（用于保持正文态、避免提前切回等待提示）。 */
  revealing: boolean;
}

/**
 * 历史消息直接展示全文，流式回复按自然词组分批淡入。
 * 后端完成后根据截止时间加快剩余文本的显示，尾批淡入结束后切换为静态 Markdown。
 */
export function useBatchedStreamReveal(
  content: string,
  streaming: boolean,
  revealFresh: boolean,
): StreamRevealState {
  const reduced = prefersReducedMotion();
  const shouldPace = !reduced && (streaming || revealFresh);

  const [shown, setShown] = useState<string>(() => {
    return shouldPace && revealFresh ? firstBatch(content) : content;
  });
  const [settling, setSettling] = useState<boolean>(false);

  const targetRef = useRef(content);
  const shownRef = useRef(shown);
  const streamingRef = useRef(streaming);
  const creditRef = useRef(0);
  const chunkIntervalRef = useRef(INITIAL_CHUNK_INTERVAL_MS);
  const drainDeadline = useRef<number | null>(null);
  const lastChunkAtRef = useRef<number | null>(null);
  const lastTickAtRef = useRef<number>(nowMs());
  const batchTimerRef = useRef<number | null>(null);
  const settleTimerRef = useRef<number | null>(null);

  shownRef.current = shown;
  streamingRef.current = streaming;

  useEffect(() => {
    const prevTarget = targetRef.current;
    targetRef.current = content;

    if (!shouldPace || streaming) drainDeadline.current = null;
    if (!shouldPace) {
      if (batchTimerRef.current !== null) {
        window.clearInterval(batchTimerRef.current);
        batchTimerRef.current = null;
      }
      if (settleTimerRef.current !== null) {
        window.clearTimeout(settleTimerRef.current);
        settleTimerRef.current = null;
      }
      creditRef.current = 0;
      setSettling(false);
      if (shownRef.current !== content) {
        shownRef.current = content;
        setShown(content);
      }
      return;
    }

    const now = nowMs();
    if (content.length > prevTarget.length && lastChunkAtRef.current !== null) {
      chunkIntervalRef.current = updateChunkInterval(
        chunkIntervalRef.current,
        now - lastChunkAtRef.current,
      );
    }
    if (content !== prevTarget) {
      lastChunkAtRef.current = now;
    }

    // 终态文本发生轻度规整（如收尾空白/去重表格）时保留公共前缀平滑续放，避免整块跳变。
    const currentShown = reconcileShown(shownRef.current, content);
    if (currentShown !== shownRef.current) {
      shownRef.current = currentShown;
      setShown(currentShown);
    }

    if (currentShown.length < content.length) {
      if (!streaming) drainDeadline.current ??= now + MAX_DRAIN_MS;
      if (settleTimerRef.current !== null) {
        window.clearTimeout(settleTimerRef.current);
        settleTimerRef.current = null;
      }
      setSettling(false);

      if (batchTimerRef.current === null) {
        lastTickAtRef.current = nowMs();
        batchTimerRef.current = window.setInterval(() => {
          const target = targetRef.current;
          const current = shownRef.current;
          const remaining = target.length - current.length;
          if (remaining <= 0) {
            if (batchTimerRef.current !== null) {
              window.clearInterval(batchTimerRef.current);
              batchTimerRef.current = null;
              drainDeadline.current = null;
            }
            creditRef.current = 0;
            if (!streamingRef.current && settleTimerRef.current === null) {
              setSettling(true);
              settleTimerRef.current = window.setTimeout(() => {
                settleTimerRef.current = null;
                setSettling(false);
              }, REVEAL_SETTLE_MS);
            }
            return;
          }

          const tickNow = nowMs();
          const deltaMs = tickNow - lastTickAtRef.current;
          lastTickAtRef.current = tickNow;

          const step = computeRevealStep({
            remaining,
            deltaMs,
            chunkIntervalMs: chunkIntervalRef.current,
            draining: !streamingRef.current,
            credit: creditRef.current,
          });
          creditRef.current = step.credit;
          const deadline = drainDeadline.current;
          const framesLeft = deadline === null ? Infinity
            : Math.max(1, Math.ceil((deadline - tickNow) / REVEAL_BATCH_INTERVAL_MS));
          const advance = Math.max(step.advance, Math.ceil(remaining / framesLeft));
          if (advance <= 0) return;
          const nextLength = alignToBatchBoundary(target, current.length + advance);
          const nextText = target.slice(0, nextLength);
          shownRef.current = nextText;
          setShown(nextText);

          if (nextLength >= target.length) {
            if (batchTimerRef.current !== null) {
              window.clearInterval(batchTimerRef.current);
              batchTimerRef.current = null;
              drainDeadline.current = null;
            }
            creditRef.current = 0;
            if (!streamingRef.current && settleTimerRef.current === null) {
              setSettling(true);
              settleTimerRef.current = window.setTimeout(() => {
                settleTimerRef.current = null;
                setSettling(false);
              }, REVEAL_SETTLE_MS);
            }
          }
        }, REVEAL_BATCH_INTERVAL_MS);
      }
      return;
    }

    // 已经追上全文：若流式已结束且还在收尾态，等最后一批淡入完成再切换静态节点。
    if (!streaming && batchTimerRef.current === null && settleTimerRef.current === null && settling) {
      settleTimerRef.current = window.setTimeout(() => {
        settleTimerRef.current = null;
        setSettling(false);
      }, REVEAL_SETTLE_MS);
    }
  }, [content, streaming, shouldPace, settling]);

  useEffect(
    () => () => {
      if (batchTimerRef.current !== null) window.clearInterval(batchTimerRef.current);
      if (settleTimerRef.current !== null) window.clearTimeout(settleTimerRef.current);
      batchTimerRef.current = null;
      settleTimerRef.current = null;
    },
    [],
  );

  if (!shouldPace) {
    return { text: content, active: streaming, revealing: false };
  }

  const visible = reconcileShown(shown, content);
  const draining = visible.length < content.length;
  return {
    text: visible,
    active: streaming || draining || settling,
    revealing: draining,
  };
}
