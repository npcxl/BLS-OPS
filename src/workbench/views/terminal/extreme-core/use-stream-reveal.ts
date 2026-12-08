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
  /** 是否仍处于流式 / 排空 / 尾批朦胧落稳阶段。 */
  active: boolean;
  /** 前端分批缓冲是否仍有未吐完的字符（用于保持正文态、避免提前切回等待提示）。 */
  revealing: boolean;
}

/**
 * 统一节奏的分批朦胧出字 Hook：
 * - 历史消息（`!streaming && !revealFresh`）：零延迟直接全量呈现；
 * - 流式或新鲜到达的回复：按固定节拍（`REVEAL_BATCH_INTERVAL_MS`）成批吐出自然词组，
 *   配合 `x-markdown-fade-in` 的朦胧柔焦动效，无论模型多快都保持从容优雅的阅读流速；
 * - 文本播完后等待最后一批朦胧落稳（`REVEAL_SETTLE_MS`）再无痕切换为静态 Markdown。
 */
export function useBatchedStreamReveal(
  content: string,
  streaming: boolean,
  revealFresh: boolean,
): StreamRevealState {
  const reduced = prefersReducedMotion();
  const shouldPace = !reduced && (streaming || revealFresh);

  const [shown, setShown] = useState<string>(() => {
    if (!shouldPace) return content;
    if (revealFresh && content.length > INITIAL_FRESH_BURST_THRESHOLD) {
      return content.slice(0, alignToBatchBoundary(content, INITIAL_FRESH_BATCH_CHARS));
    }
    return content;
  });
  const [settling, setSettling] = useState<boolean>(false);

  const targetRef = useRef(content);
  const shownRef = useRef(shown);
  const streamingRef = useRef(streaming);
  const creditRef = useRef(0);
  const chunkIntervalRef = useRef(INITIAL_CHUNK_INTERVAL_MS);
  const lastChunkAtRef = useRef<number | null>(null);
  const lastTickAtRef = useRef<number>(nowMs());
  const batchTimerRef = useRef<number | null>(null);
  const settleTimerRef = useRef<number | null>(null);

  shownRef.current = shown;
  streamingRef.current = streaming;

  useEffect(() => {
    const prevTarget = targetRef.current;
    targetRef.current = content;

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
    let currentShown = shownRef.current;
    if (!content.startsWith(currentShown)) {
      const prefix = commonPrefixLength(currentShown, content);
      currentShown = content.slice(0, prefix);
      shownRef.current = currentShown;
      setShown(currentShown);
    }

    if (currentShown.length < content.length) {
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
          if (step.advance <= 0) return;

          const nextLength = alignToBatchBoundary(target, current.length + step.advance);
          const nextText = target.slice(0, nextLength);
          shownRef.current = nextText;
          setShown(nextText);

          if (nextLength >= target.length) {
            if (batchTimerRef.current !== null) {
              window.clearInterval(batchTimerRef.current);
              batchTimerRef.current = null;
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

    // 已经追上全文：若流式已结束且还在收尾态，等最后一批朦胧落稳再切换静态节点。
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
    },
    [],
  );

  if (!shouldPace) {
    return { text: content, active: streaming, revealing: false };
  }

  const draining = shown.length < content.length;
  return {
    text: shown,
    active: streaming || draining || settling,
    revealing: draining,
  };
}
