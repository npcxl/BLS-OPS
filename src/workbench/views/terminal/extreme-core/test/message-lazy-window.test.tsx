/**
 * 长对话（10,000 条消息 / 5,000 轮）懒加载、预加载与时间轴居中对齐测试。
 */
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import { MessageTimeline } from "../MessageTimeline";
import {
  buildTurnOffsets,
  computeNextRangeForScroll,
  findTurnIndexAtOffset,
  groupMessagesIntoTurns,
  IDLE_PRELOAD_TURNS,
  INITIAL_WINDOW_TURNS,
  MAX_MOUNTED_TURNS,
  PRELOAD_MARGIN_PX,
} from "../message-window";
import type { MessageWindowController } from "../use-message-window";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

/** 构造包含 `turnCount * 2` 条消息（例如 5,000 轮 = 10,000 条）的仿真长对话。 */
function buildLargeConversation(turnCount: number): ExtremeMessage[] {
  const list: ExtremeMessage[] = new Array(turnCount * 2);
  const baseTs = 1_700_000_000_000;
  for (let i = 0; i < turnCount; i += 1) {
    list[i * 2] = {
      id: `u-${i}`,
      role: "user",
      text: `第 ${i + 1} 轮排查：检查服务 web-${i % 20} 的端口与内存占用`,
      createdAt: baseTs + i * 2000,
    };
    list[i * 2 + 1] = {
      id: `a-${i}`,
      role: "assistant",
      text: `已完成第 ${i + 1} 轮检查：进程状态正常，RSS 内存 ${120 + (i % 80)} MB，端口 8080 监听正常。`,
      createdAt: baseTs + i * 2000 + 800,
    };
  }
  return list;
}

describe("长对话懒加载与预加载（10,000 条消息压测 Demo）", () => {
  let holder: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    holder = document.createElement("div");
    document.body.appendChild(holder);
    root = createRoot(holder);
  });

  afterEach(() => {
    vi.useRealTimers();
    act(() => root.unmount());
    holder.remove();
    document.body.innerHTML = "";
  });

  it("10,000 条消息的轮次切分、前缀高度构建与二分查找毫秒级完成", () => {
    const messages = buildLargeConversation(5000);
    expect(messages.length).toBe(10_000);

    const t0 = performance.now();
    const turns = groupMessagesIntoTurns(messages);
    const offsets = buildTurnOffsets(turns, new Map());
    const midOffset = offsets[turns.length] * 0.5;
    const midIdx = findTurnIndexAtOffset(offsets, midOffset);
    const jumpRange = computeNextRangeForScroll({
      current: { start: turns.length - INITIAL_WINDOW_TURNS, end: turns.length },
      offsets,
      scrollTop: midOffset,
      clientHeight: 800,
    });
    const elapsed = performance.now() - t0;

    expect(turns.length).toBe(5000);
    expect(midIdx).toBeGreaterThan(2000);
    expect(midIdx).toBeLessThan(3000);
    expect(jumpRange.end - jumpRange.start).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);
    expect(midIdx).toBeGreaterThanOrEqual(jumpRange.start);
    expect(midIdx).toBeLessThan(jumpRange.end);
    // 纯算法阶段 10,000 条数据应在几十毫秒内完成，无卡顿。
    expect(elapsed).toBeLessThan(200);
  });

  it("10,000 条对话渲染保持有界 DOM：支持首屏尾锚定、空闲预加载、滚近预加载、大幅跳转与流式追加", () => {
    vi.useFakeTimers();
    const messages = buildLargeConversation(5000);
    const scrollRef = createRef<HTMLDivElement>();
    const stickRef = { current: true };
    const controllerRef = createRef<MessageWindowController | null>();

    // 1) 首屏挂载 10,000 条消息：只渲染末尾 24 轮（48 条），不卡死主线程
    const mountStart = performance.now();
    act(() => {
      root.render(
        <div ref={scrollRef} style={{ height: 800, overflowY: "auto" }}>
          <MessageList
            messages={messages}
            asking={false}
            workspaceId="ws-10k"
            scrollRef={scrollRef}
            stickRef={stickRef}
            windowControllerRef={controllerRef}
          />
        </div>,
      );
    });
    const mountMs = performance.now() - mountStart;

    const listEl = holder.querySelector<HTMLElement>(".extreme-core-messages")!;
    expect(listEl.dataset.windowed).toBe("true");
    expect(Number(listEl.dataset.totalTurns)).toBe(5000);
    expect(Number(listEl.dataset.renderedTurns)).toBe(INITIAL_WINDOW_TURNS);
    expect(holder.querySelectorAll("[data-chat-turn]").length).toBe(INITIAL_WINDOW_TURNS);
    expect(holder.querySelector('[data-testid="extreme-messages-top-spacer"]')).toBeTruthy();
    expect(holder.querySelector('[data-testid="extreme-messages-bottom-spacer"]')).toBeNull();
    // 末尾最新一条消息已就绪，最早一条未挂载
    expect(holder.querySelector('[data-message-id="a-4999"]')).toBeTruthy();
    expect(holder.querySelector('[data-message-id="u-0"]')).toBeNull();
    // 即便在 happy-dom 下，首屏渲染仍保持流畅（不挂载上万节点）
    expect(mountMs).toBeLessThan(1500);

    // 2) 空闲预加载：主线程空闲后自动向顶部预热一批历史轮次
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(holder.querySelectorAll("[data-chat-turn]").length).toBe(
      INITIAL_WINDOW_TURNS + IDLE_PRELOAD_TURNS,
    );

    // 3) 向上滚近窗口顶部预加载阈值（未到顶就提前加载）
    const scroller = scrollRef.current!;
    Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 800 });
    const topSpacer = holder.querySelector<HTMLElement>(
      '[data-testid="extreme-messages-top-spacer"]',
    )!;
    const spacerHeight = parseFloat(topSpacer.style.height);
    expect(spacerHeight).toBeGreaterThan(100_000);

    scroller.scrollTop = Math.max(0, spacerHeight + PRELOAD_MARGIN_PX * 0.4);
    act(() => {
      scroller.dispatchEvent(new Event("scroll"));
      vi.advanceTimersByTime(32);
    });
    const afterPreloadCount = holder.querySelectorAll("[data-chat-turn]").length;
    expect(afterPreloadCount).toBeGreaterThan(INITIAL_WINDOW_TURNS + IDLE_PRELOAD_TURNS);
    expect(afterPreloadCount).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);

    // 4) 拖动滚动条直接跳到 10,000 条对话正中间（约第 2500 轮）
    scroller.scrollTop = spacerHeight * 0.5;
    act(() => {
      scroller.dispatchEvent(new Event("scroll"));
      vi.advanceTimersByTime(32);
    });
    expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(
      MAX_MOUNTED_TURNS,
    );
    expect(holder.querySelector('[data-testid="extreme-messages-top-spacer"]')).toBeTruthy();
    expect(holder.querySelector('[data-testid="extreme-messages-bottom-spacer"]')).toBeTruthy();
    expect(holder.querySelector('[data-message-id="a-4999"]')).toBeNull();

    // 5) 时间轴跳转到未挂载的历史轮次（例如第 101 轮 u-100），再一键回到底部
    act(() => {
      expect(controllerRef.current?.ensureMessageMounted("u-100")).toBe(true);
    });
    expect(holder.querySelector('[data-message-id="u-100"]')).toBeTruthy();
    expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(
      MAX_MOUNTED_TURNS,
    );

    act(() => {
      controllerRef.current?.jumpToBottom();
    });
    expect(holder.querySelector('[data-message-id="a-4999"]')).toBeTruthy();

    // 6) 流式更新第 10,000 条消息：只更新末尾气泡，耗时极短且不破坏窗口上限
    const updated = messages.slice();
    updated[updated.length - 1] = {
      ...updated[updated.length - 1],
      text: `${updated[updated.length - 1].text}\n补充检查：磁盘与负载正常。`,
    };
    const streamStart = performance.now();
    act(() => {
      root.render(
        <div ref={scrollRef} style={{ height: 800, overflowY: "auto" }}>
          <MessageList
            messages={updated}
            asking
            workspaceId="ws-10k"
            scrollRef={scrollRef}
            stickRef={stickRef}
            windowControllerRef={controllerRef}
          />
        </div>,
      );
    });
    const streamMs = performance.now() - streamStart;
    expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(
      MAX_MOUNTED_TURNS,
    );
    expect(streamMs).toBeLessThan(300);
  });

  it("时间轴刻度轨道保持 h-full + my-auto 上下居中对齐，其余渲染逻辑不变", () => {
    const scrollEl = document.createElement("div");
    const stick = { current: true };
    act(() => {
      root.render(
        <MessageTimeline
          messages={buildLargeConversation(4)}
          asking={false}
          workspaceId="ws-center"
          scrollRef={{ current: scrollEl }}
          stick={stick}
        />,
      );
    });
    const rail = holder.querySelector<HTMLElement>(".extreme-core-timeline-rail")!;
    const nav = rail.querySelector<HTMLElement>("nav")!;
    expect(rail.className).toContain("h-full");
    expect(rail.className).toContain("flex-col");
    expect(nav.className).toContain("my-auto");
    expect(rail.querySelectorAll("[data-line-item]").length).toBe(4);
  });
});
