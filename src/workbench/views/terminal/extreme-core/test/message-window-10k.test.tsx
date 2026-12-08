import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { buildDemoMessages } from "../demo/Chat10kDemo";
import {
  buildTurnOffsets,
  computeInitialTurnRange,
  computeNextRangeForScroll,
  findTurnIndexAtOffset,
  groupMessagesIntoTurns,
  INITIAL_WINDOW_TURNS,
  MAX_MOUNTED_TURNS,
  MAX_TIMELINE_TICKS,
  sampleTimelineIndices,
} from "../message-window";
import type { MessageWindowController } from "../use-message-window";
import { ChatColumn } from "../view/ChatColumn";

const NOOP = () => undefined;
const NOOP_ASYNC = async () => undefined;
const NOOP_OPEN = async () => false;

describe("message-window 10,000 条消息引擎压测与算法正确性", () => {
  it("10,000 条消息分组、前缀高度表与末尾流式 O(1) 增量快路径", () => {
    const messages = buildDemoMessages(10_000);
    const t0 = performance.now();
    const turns = groupMessagesIntoTurns(messages);
    const offsets = buildTurnOffsets(turns, new Map());
    const initialMs = performance.now() - t0;

    expect(turns).toHaveLength(5_000);
    expect(offsets.length).toBe(5_001);
    expect(offsets[5_000]).toBeGreaterThan(500_000);
    // 5,000 轮首轮建表应在极短时间内完成（宽松上限防 CI 抖动）。
    expect(initialMs).toBeLessThan(200);

    // 模拟流式末尾 token 追加：仅最后一条文本变长，前面 4,999 轮引用完全复用。
    const streamed = messages.slice();
    const last = streamed[streamed.length - 1];
    streamed[streamed.length - 1] = { ...last, text: `${last.text}\n新增流式行` };

    const t1 = performance.now();
    const nextTurns = groupMessagesIntoTurns(streamed, { messages, turns });
    const nextOffsets = buildTurnOffsets(
      nextTurns,
      new Map(),
      { turns, offsets, measureVersion: 0 },
      0,
    );
    const incrementalMs = performance.now() - t1;

    expect(nextTurns[0]).toBe(turns[0]);
    expect(nextTurns[4_998]).toBe(turns[4_998]);
    expect(nextTurns[4_999]).not.toBe(turns[4_999]);
    expect(nextOffsets[4_999]).toBe(offsets[4_999]);
    expect(nextOffsets[5_000]).toBeGreaterThanOrEqual(offsets[5_000]);
    expect(incrementalMs).toBeLessThan(50);
  });

  it("方向性预加载与大幅跳转二分定位始终受控在 MAX_MOUNTED_TURNS 内", () => {
    const messages = buildDemoMessages(10_000);
    const turns = groupMessagesIntoTurns(messages);
    const offsets = buildTurnOffsets(turns, new Map());
    const totalHeight = offsets[turns.length];

    let range = computeInitialTurnRange(turns.length, true);
    expect(range).toEqual({ start: 5_000 - INITIAL_WINDOW_TURNS, end: 5_000 });

    // 向上滚动进入方向性前瞻预加载区（+1400px 超过基础 1000px，但命中 up 方向 1800px 提前量）
    const nearTopOfWindow = offsets[range.start] + 1400;
    const idleRange = computeNextRangeForScroll({
      current: range,
      offsets,
      scrollTop: nearTopOfWindow,
      clientHeight: 800,
      direction: "idle",
    });
    expect(idleRange).toBe(range);
    const upRange = computeNextRangeForScroll({
      current: range,
      offsets,
      scrollTop: nearTopOfWindow,
      clientHeight: 800,
      direction: "up",
    });
    expect(upRange.start).toBeLessThan(range.start);
    expect(upRange.end - upRange.start).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);

    // 滚动条直接拖到中段（大幅跳转）：直接二分定位，不逐批拖慢
    const midOffset = totalHeight * 0.5;
    const jumped = computeNextRangeForScroll({
      current: upRange,
      offsets,
      scrollTop: midOffset,
      clientHeight: 800,
      direction: "up",
    });
    const expectedCenter = findTurnIndexAtOffset(offsets, midOffset + 400);
    expect(expectedCenter).toBeGreaterThanOrEqual(jumped.start);
    expect(expectedCenter).toBeLessThan(jumped.end);
    expect(jumped.end - jumped.start).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);

    // 连续模拟 120 次高频滚动，挂载数永不突破上限
    range = jumped;
    for (let step = 0; step < 120; step += 1) {
      const y = Math.max(0, midOffset - step * 900);
      range = computeNextRangeForScroll({
        current: range,
        offsets,
        scrollTop: y,
        clientHeight: 800,
        direction: "up",
      });
      expect(range.end - range.start).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);
    }
  });

  it("时间轴抽样：5,000 轮压缩到 <= 100 刻度且始终保留首轮、末轮与活跃轮", () => {
    const sampled = sampleTimelineIndices(5_000, 2_345, MAX_TIMELINE_TICKS);
    expect(sampled.length).toBeLessThanOrEqual(MAX_TIMELINE_TICKS);
    expect(sampled[0]).toBe(0);
    expect(sampled[sampled.length - 1]).toBe(4_999);
    expect(sampled).toContain(2_345);
    // 严格递增无重复
    for (let i = 1; i < sampled.length; i += 1) {
      expect(sampled[i]).toBeGreaterThan(sampled[i - 1]);
    }
  });
});

describe("ChatColumn 10,000 条对话渲染、跳转与流式压测", () => {
  it("挂载 10,000 条消息时仅渲染受控窗口与抽样刻度，支持任意跳转与实时流式更新", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    const messages = buildDemoMessages(10_000);
    const scrollRef = createRef<HTMLDivElement>();
    const stickRef = { current: true };
    const windowControllerRef = createRef<MessageWindowController | null>();

    const renderColumn = async (list: ExtremeMessage[], asking = false) => {
      await act(async () => {
        root.render(
          <ChatColumn
            welcome={false}
            scrollRef={scrollRef}
            stickToBottom={stickRef}
            atBottom={true}
            scrollToBottom={NOOP}
            messages={list}
            asking={asking}
            attachments={[]}
            sessionTasks={{}}
            openArtifact={NOOP}
            sessionId={null}
            openWorkspaceTarget={NOOP_OPEN}
            resumeTask={NOOP_ASYNC}
            quoteMessage={NOOP}
            editMessage={NOOP}
            retryInterrupted={NOOP}
            resendMessage={NOOP}
            openChanges={NOOP}
            onOpenOutput={NOOP}
            plan={null}
            panelOpen={false}
            setPanelOpen={NOOP}
            executing={false}
            doneCount={0}
            currentStep={null}
            failedStep={null}
            notice={null}
            setNotice={NOOP}
            workspaceId="ws-10k"
            windowControllerRef={windowControllerRef}
          />,
        );
      });
    };

    try {
      const mountStart = performance.now();
      await renderColumn(messages, false);
      const mountElapsed = performance.now() - mountStart;

      // 1. 窗口化生效：10,000 条消息（5,000 轮）只挂末尾初始窗口，而非 5,000 轮全挂
      const listEl = holder.querySelector<HTMLElement>(".extreme-core-messages")!;
      expect(listEl.dataset.windowed).toBe("true");
      expect(Number(listEl.dataset.totalTurns)).toBe(5_000);
      const initialMounted = holder.querySelectorAll("[data-chat-turn]").length;
      expect(initialMounted).toBeGreaterThan(0);
      expect(initialMounted).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);
      expect(holder.querySelector('[data-testid="extreme-messages-top-spacer"]')).toBeTruthy();

      // 2. 左侧时间轴同样抽样受控（<= 100 根，绝不是 5,000 根）
      const timelineTicks = holder.querySelectorAll("[data-line-item]").length;
      expect(timelineTicks).toBeGreaterThan(0);
      expect(timelineTicks).toBeLessThanOrEqual(MAX_TIMELINE_TICKS);

      // 3. 跳转到第 50 轮（原本未挂载）：瞬间切入窗口并回收尾部
      await act(async () => {
        const ok = windowControllerRef.current?.ensureMessageMounted("demo-u-50");
        expect(ok).toBe(true);
      });
      expect(holder.querySelector('[data-chat-turn="demo-u-50"]')).toBeTruthy();
      expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);
      expect(holder.querySelector('[data-testid="extreme-messages-bottom-spacer"]')).toBeTruthy();

      // 4. 跳到中段第 2,500 轮
      await act(async () => {
        windowControllerRef.current?.jumpToTurnIndex(2_499);
      });
      expect(holder.querySelector('[data-chat-turn="demo-u-2500"]')).toBeTruthy();
      expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);

      // 5. 跳回末尾并在 10,000 条历史之上流式追加新消息
      await act(async () => {
        windowControllerRef.current?.jumpToBottom();
      });
      const nextList: ExtremeMessage[] = [
        ...messages,
        { id: "demo-u-5001", role: "user", text: "第 5001 轮提问" },
        { id: "demo-a-5001", role: "assistant", text: "正在流式回复中…" },
      ];
      const streamStart = performance.now();
      await renderColumn(nextList, true);
      const streamElapsed = performance.now() - streamStart;

      expect(holder.querySelector('[data-chat-turn="demo-u-5001"]')).toBeTruthy();
      expect(holder.querySelectorAll("[data-chat-turn]").length).toBeLessThanOrEqual(MAX_MOUNTED_TURNS);

      // 首屏与增量更新均保持轻快（happy-dom 宽松阈值，真实浏览器更快）
      expect(mountElapsed).toBeLessThan(8_000);
      expect(streamElapsed).toBeLessThan(2_000);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    }
  });
});
