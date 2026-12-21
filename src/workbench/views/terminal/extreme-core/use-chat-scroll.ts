/**
 * 对话区的"跟随最新内容"。
 *
 * 为什么不用"距底多远"来判断：程序化写入 `scrollTop` 之后内容又长高，浏览器
 * 补发的 `scroll` 事件算出来的距离会大于容差 —— 自动跟随就被自己给关了，用户
 * 从此得一直手动往下拖。**距离不是意图**：只有用户自己滚动、拖拽或按键才应该
 * 关掉跟随；滚回底部再打开。
 *
 * 这里把这件事收成一处：真实输入 → 关闭跟随；`scroll` → 只在"用户已经回到
 * 底部"时重新打开；同一帧的多次贴底请求合并成一次写入。
 */
import { useCallback, useEffect, useRef, useState, type RefObject } from "react";

/**
 * 用户自己滚到距底这么多像素以内，算"回到最新"（只在用户滚动时判定）。
 *
 * 必须严格大于 `FOLLOW_STEP` 并覆盖 `.extreme-core-chat` 的底部留白（`py-5` = 20px），
 * 否则流式输出还没攒够一步时 `gap` 就超过该值，macOS 触控板惯性停在底部附近也难以恢复贴底。
 */
const NEAR_BOTTOM = 48;

/** 向下滚动超过此像素后显示顶部渐隐，回到阈值内隐藏。 */
const TOP_FADE_THRESHOLD = 8;

/**
 * 自动跟随的**最小内容增量**（px）。
 *
 * 流式输出时每个 token 都会让内容长高几像素，如果每帧都贴底，滚动条会一直
 * 高频抖动、阅读也晃。攒够这个高度再滚一次；停止增长后再补一次收尾。
 * 保持严格小于 `NEAR_BOTTOM`，避免中间帧误触发「回到底部」按钮闪烁。
 */
const FOLLOW_STEP = 16;

/**
 * 向上滚轮取消跟随的最小像素阈值。
 *
 * macOS 触控板轻触、抬指回弹或横向滑代码块时的斜向偏移常发出 -0.5~-3px 的微小
 * 负向 `deltaY`，没有阈值会瞬间把 `stick` 置为 false，导致后续消息不再自动滚动。
 */
const WHEEL_UP_RELEASE_THRESHOLD = 4;

/** 内容停止增长后，最多等这么久把最后一段补齐（ms）。 */
const SETTLE_MS = 150;

/** Keep the sticky message visible between successive wheel and touch events. */
const USER_SCROLL_IDLE_MS = 650;

const UP_KEYS = new Set(["PageUp", "Home", "ArrowUp"]);

/** 事件目标是否位于内部可向上滚动的子容器（如长代码块、表格）里。 */
function insideScrollableUpChild(target: EventTarget | null, root: HTMLElement): boolean {
  let el = target instanceof HTMLElement ? target : null;
  while (el && el !== root) {
    if (el.scrollTop > 0 && el.scrollHeight > el.clientHeight + 1) {
      const overflowY = window.getComputedStyle(el).overflowY;
      if (overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay") {
        return true;
      }
    }
    el = el.parentElement;
  }
  return false;
}

function hasSelection(node: HTMLElement): boolean {
  const selection = window.getSelection();
  return !!selection && !selection.isCollapsed &&
    ((!!selection.anchorNode && node.contains(selection.anchorNode)) ||
      (!!selection.focusNode && node.contains(selection.focusNode)));
}

export interface ChatScroll {
  /** 挂到滚动容器上。 */
  ref: RefObject<HTMLDivElement | null>;
  /** 用户是否还想跟着最新内容（意图，不是距离）。 */
  stick: RefObject<boolean>;
  /** 下一帧贴底（同一帧多次调用只写一次）。 */
  follow: () => void;
  /** 还原到某个阅读位置：这次写入不算用户滚动，也顺带关掉跟随。 */
  restore: (top: number) => void;
  /** 当前是否在底部（滚到最下面按钮据此显隐）。 */
  atBottom: boolean;
  /** 用户点「滚到最下面」：恢复跟随并落到底（按钮点击时平滑滚动，切会话时瞬时落底）。 */
  scrollToBottom: (options?: { smooth?: boolean }) => void;
}

export function useChatScroll(enabled: boolean, followEnabled = true): ChatScroll {
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const previousTop = useRef(0);
  /** 上一次容器可视高度：任务面板/确认卡展开或收起导致 `clientHeight` 变化时立刻同步贴底，并在收起钳位时避免误释放自动跟随。 */
  const lastClientHeight = useRef(0);
  const frame = useRef<number | null>(null);
  /** 内容增长不足一步时，等它停下来的收尾定时器。 */
  const settle = useRef<number | null>(null);
  /** 顶部渐隐当前是否已显现：仅跨过阈值时写 DOM data 属性，避免滚动逐帧触发 React 重渲染。 */
  const scrolledPastTop = useRef<boolean | null>(null);
  /** 点击「回到底部」触发平滑滚动期间抑制中间帧把按钮闪回。 */
  const smoothGliding = useRef(false);
  const smoothTimer = useRef<number | null>(null);
  /** 是否在底部：滚到最下面的按钮据此显隐。 */
  const [atBottom, setAtBottom] = useState(true);

  const syncTopFade = useCallback(() => {
    const node = ref.current;
    if (!node) return;
    const scrolled = node.scrollTop > TOP_FADE_THRESHOLD;
    if (scrolledPastTop.current === scrolled) return;
    scrolledPastTop.current = scrolled;
    const host = node.closest<HTMLElement>("[data-scrolled-top]");
    if (host) host.dataset.scrolledTop = scrolled ? "true" : "false";
  }, []);

  const syncAtBottom = useCallback(() => {
    const node = ref.current;
    if (!node) return;
    const near = node.scrollHeight - node.scrollTop - node.clientHeight < NEAR_BOTTOM;
    if (near) smoothGliding.current = false;
    const next = near || smoothGliding.current;
    setAtBottom((previous) => (previous === next ? previous : next));
    syncTopFade();
  }, [syncTopFade]);

  const writeTop = useCallback((top: number) => {
    const node = ref.current;
    if (!node) return;
    const maxTop = Math.max(0, node.scrollHeight - node.clientHeight);
    const next = Math.max(0, Math.min(top, maxTop));
    if (Math.abs(node.scrollTop - next) >= 1) node.scrollTop = next;
    previousTop.current = node.scrollTop;
    lastClientHeight.current = node.clientHeight;
    syncAtBottom();
  }, [syncAtBottom]);

  /** 取消"攒够再贴底"的收尾定时器。 */
  const clearSettle = useCallback(() => {
    if (settle.current !== null) {
      window.clearTimeout(settle.current);
      settle.current = null;
    }
  }, []);

  const follow = useCallback(() => {
    // 设置里关掉「跟随最新回复」后，只有用户点「回到底部」才会移动。
    if (!followEnabled) return;
    if (frame.current !== null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      if (!stick.current || smoothGliding.current) return;
      const node = ref.current;
      if (!node || hasSelection(node)) return;
      const maxTop = Math.max(0, node.scrollHeight - node.clientHeight);
      const gap = maxTop - node.scrollTop;
      if (gap <= 0) {
        clearSettle();
        lastClientHeight.current = node.clientHeight;
        syncAtBottom();
        return;
      }
      /*
       * 小幅增长（流式 token，且实际距底确实不到 `FOLLOW_STEP`）：先不滚，攒够
       * 一步再动；若任务面板/确认卡展开把 `clientHeight` 挤小导致 `gap >= FOLLOW_STEP`，
       * 则立刻贴底，不再延迟或被挡住。
       */
      if (gap < FOLLOW_STEP) {
        if (settle.current === null) {
          settle.current = window.setTimeout(() => {
            settle.current = null;
            if (!stick.current || smoothGliding.current) return;
            const current = ref.current;
            if (!current || hasSelection(current)) return;
            writeTop(current.scrollHeight);
          }, SETTLE_MS);
        }
        return;
      }
      clearSettle();
      writeTop(node.scrollHeight);
    });
  }, [clearSettle, followEnabled, syncAtBottom, writeTop]);

  const restore = useCallback(
    (top: number) => {
      stick.current = false;
      smoothGliding.current = false;
      clearSettle();
      writeTop(top);
    },
    [clearSettle, writeTop],
  );

  useEffect(() => {
    if (!enabled) return undefined;
    const node = ref.current;
    if (!node) return undefined;
    const initialMaxTop = Math.max(0, node.scrollHeight - node.clientHeight);
    previousTop.current = Math.max(0, Math.min(node.scrollTop, initialMaxTop));
    lastClientHeight.current = node.clientHeight;
    scrolledPastTop.current = null;
    syncAtBottom();
    clearSettle();
    let userScrollTimer: number | undefined;
    let draggingScrollbar = false;
    let userScrollDirection: "up" | "down" | null = null;
    const showStickyDuringScroll = () => {
      node.dataset.userScrolling = "true";
      if (userScrollTimer !== undefined) window.clearTimeout(userScrollTimer);
      userScrollTimer = window.setTimeout(() => {
        if (!draggingScrollbar) delete node.dataset.userScrolling;
        userScrollTimer = undefined;
      }, USER_SCROLL_IDLE_MS);
    };

    /** 用户主动离开底部：立刻停止跟随（不等到下一次 `scroll`）。 */
    const release = () => {
      stick.current = false;
      smoothGliding.current = false;
    };
    // Manual expansion is a reading action. Stop before the card grows so
    // even a pending follow frame cannot jump past the first newly visible row.
    let reading: Element | null = null;
    const onDisclosure = (event: MouseEvent) => {
      const button = event.target instanceof Element
        ? event.target.closest("button[aria-expanded]:not([aria-haspopup]), summary") : null;
      if (!button?.closest(".extreme-core-messages") || !node.contains(button)) return;
      const opening = button.matches("summary")
        ? !button.parentElement?.hasAttribute("open") : button.getAttribute("aria-expanded") === "false";
      if (opening && stick.current) {
        reading = button;
        userScrollDirection = null;
        clearSettle();
        release();
      }
    };
    const resumeAfterCollapse = () => {
      if (!reading) return;
      if (stick.current || !node.contains(reading)) {
        reading = null;
        return;
      }
      const closed = reading.matches("summary")
        ? !reading.parentElement?.hasAttribute("open") : reading.getAttribute("aria-expanded") === "false";
      if (closed && node.scrollHeight - node.clientHeight - node.scrollTop < NEAR_BOTTOM) {
        reading = null;
        stick.current = true;
      }
    };
    const onWheel = (event: WheelEvent) => {
      if (Math.abs(event.deltaY) >= 1 && Math.abs(event.deltaY) >= Math.abs(event.deltaX)) {
        showStickyDuringScroll();
      }
      // 忽略 macOS 触控板微抖动（|deltaY| < 4）、横向滑动主导（|deltaX| > |deltaY|）
      // 以及嵌套可滚动子容器（代码块/命令输出）内的向上滚动，防止误杀整页自动跟随。
      if (
        event.deltaY <= -WHEEL_UP_RELEASE_THRESHOLD &&
        Math.abs(event.deltaY) >= Math.abs(event.deltaX) &&
        !insideScrollableUpChild(event.target, node)
      ) {
        userScrollDirection = "up";
        release();
      } else if (event.deltaY >= WHEEL_UP_RELEASE_THRESHOLD && Math.abs(event.deltaY) >= Math.abs(event.deltaX)) {
        userScrollDirection = "down";
      }
    };
    let touchY: number | undefined;
    const onTouchStart = (event: TouchEvent) => { touchY = event.touches[0]?.clientY; };
    const onTouchMove = (event: TouchEvent) => {
      const next = event.touches[0]?.clientY;
      if (next !== undefined && next !== touchY) showStickyDuringScroll();
      if (next !== undefined && touchY !== undefined && Math.abs(next - touchY) >= 4) {
        if (next > touchY && !insideScrollableUpChild(event.target, node)) {
          userScrollDirection = "up";
          release();
        } else if (next < touchY) {
          userScrollDirection = "down";
        }
      }
      touchY = next;
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.target === node && ["PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", " "].includes(event.key)) {
        showStickyDuringScroll();
      }
      if (event.target === node && (UP_KEYS.has(event.key) || (event.key === " " && event.shiftKey))) {
        userScrollDirection = "up";
        release();
      } else if (event.target === node && ["PageDown", "End", "ArrowDown", " "].includes(event.key)) {
        userScrollDirection = "down";
      }
    };
    /*
     * `scroll` 只做两件事：
     * 1. 用户滚回底部时恢复跟随；
     * 2. 滚动条被用户拖动时，根据实际位移判断是否离开底部。
     * 命令卡片折叠与内容增长可能同时发生，WKWebView 会发送向上滚动事件；
     * 没有滚动条拖拽的事件不代表用户意图。滚轮、触摸和按键在各自监听器处理。
     */
    const onScroll = () => {
      const maxTop = Math.max(0, node.scrollHeight - node.clientHeight);
      const clampedTop = Math.max(0, Math.min(node.scrollTop, maxTop));
      if (node.dataset.userScrolling === "true" &&
        (draggingScrollbar || Math.abs(clampedTop - previousTop.current) > 1)) {
        showStickyDuringScroll();
      }
      const movedUp = clampedTop < previousTop.current - 2;
      previousTop.current = clampedTop;
      lastClientHeight.current = node.clientHeight;
      const gap = maxTop - clampedTop;
      if (draggingScrollbar && movedUp && !smoothGliding.current) release();
      else if (gap < NEAR_BOTTOM && (draggingScrollbar || userScrollDirection === "down")) stick.current = true;
      userScrollDirection = null;
      syncAtBottom();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (event.target !== node) return;
      const rect = node.getBoundingClientRect();
      // 仅在点击右侧滚动条轨道区域时视为拖拽滚动条，点空白边距不显示滚动条。
      if (rect.width > 0 && event.clientX < rect.right - 16) return;
      draggingScrollbar = true;
      userScrollDirection = null;
      showStickyDuringScroll();
    };
    const onPointerUp = () => {
      if (!draggingScrollbar) return;
      draggingScrollbar = false;
      showStickyDuringScroll();
    };

    node.addEventListener("click", onDisclosure, true);
    node.addEventListener("wheel", onWheel, { passive: true });
    node.addEventListener("touchstart", onTouchStart, { passive: true });
    node.addEventListener("touchmove", onTouchMove, { passive: true });
    node.addEventListener("keydown", onKeyDown);
    node.addEventListener("scroll", onScroll, { passive: true });
    node.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    const onSelectionChange = () => {
      if (!hasSelection(node) && stick.current) follow();
    };
    document.addEventListener("selectionchange", onSelectionChange);

    let observer: ResizeObserver | undefined;
    let observedChild: Element | null = null;
    let childMutation: MutationObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(() => {
        resumeAfterCollapse();
        const currentClientHeight = node.clientHeight;
        const viewportChanged = Math.abs(currentClientHeight - lastClientHeight.current) >= 1;
        lastClientHeight.current = currentClientHeight;
        /*
         * 容器自身高度变了（任务面板展开/收起、确认卡/状态条出现或消失、输入框换行）：
         * 若用户正贴在底部，同步立刻落底，避免任务面板展开时把最新消息盖住或闪出「回到底部」按钮；
         * 内容容器自身长高则走 `follow()` 按步长合并。
         */
        if (stick.current && !smoothGliding.current && !hasSelection(node)) {
          if (viewportChanged && followEnabled) {
            clearSettle();
            writeTop(node.scrollHeight);
            return;
          }
          follow();
        }
        syncAtBottom();
      });
      observer.observe(node);
      observedChild = node.firstElementChild;
      if (observedChild) observer.observe(observedChild);

      // 某些滚动容器（如命令输出）会在空态 <p> 与正文 <pre> 间切换唯一子节点，同步改绑观察对象。
      if (typeof MutationObserver !== "undefined") {
        childMutation = new MutationObserver(() => {
          const nextChild = node.firstElementChild;
          if (nextChild === observedChild) return;
          if (observedChild) observer?.unobserve(observedChild);
          observedChild = nextChild;
          if (observedChild) observer?.observe(observedChild);
          if (stick.current) follow();
        });
        childMutation.observe(node, { childList: true });
      }
    }

    return () => {
      node.removeEventListener("click", onDisclosure, true);
      node.removeEventListener("wheel", onWheel);
      node.removeEventListener("touchstart", onTouchStart);
      node.removeEventListener("touchmove", onTouchMove);
      node.removeEventListener("keydown", onKeyDown);
      node.removeEventListener("scroll", onScroll);
      node.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
      document.removeEventListener("selectionchange", onSelectionChange);
      if (userScrollTimer !== undefined) window.clearTimeout(userScrollTimer);
      delete node.dataset.userScrolling;
      childMutation?.disconnect();
      observer?.disconnect();
      clearSettle();
    };
  }, [clearSettle, enabled, follow, followEnabled, syncAtBottom, writeTop]);

  const scrollToBottom = useCallback(
    (options?: { smooth?: boolean }) => {
      stick.current = true;
      const node = ref.current;
      if (!node) return;
      clearSettle();
      const target = Math.max(0, node.scrollHeight - node.clientHeight);
      lastClientHeight.current = node.clientHeight;
      const reducedMotion =
        typeof window !== "undefined" &&
        typeof window.matchMedia === "function" &&
        window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      if (options?.smooth && !reducedMotion && !node.closest('[data-motion="reduced"]') && typeof node.scrollTo === "function") {
        // 立刻标记已贴底让按钮丝滑淡出，并在平滑滚动途中抑制中间帧闪回。
        smoothGliding.current = true;
        if (smoothTimer.current !== null) window.clearTimeout(smoothTimer.current);
        smoothTimer.current = window.setTimeout(() => {
          smoothTimer.current = null;
          smoothGliding.current = false;
          if (stick.current && !hasSelection(node)) writeTop(node.scrollHeight);
          else syncAtBottom();
        }, 550);
        setAtBottom(true);
        node.scrollTo({ top: target, behavior: "smooth" });
        return;
      }
      smoothGliding.current = false;
      writeTop(node.scrollHeight);
    },
    [clearSettle, syncAtBottom, writeTop],
  );

  // 卸载：还没跑的那一帧取消掉，别往已经不在的容器里写。
  useEffect(
    () => () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current);
      frame.current = null;
      if (smoothTimer.current !== null) window.clearTimeout(smoothTimer.current);
      smoothTimer.current = null;
      clearSettle();
    },
    [clearSettle],
  );

  return { ref, stick, follow, restore, atBottom, scrollToBottom };
}
