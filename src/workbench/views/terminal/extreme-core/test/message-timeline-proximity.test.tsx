import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageTimeline } from "../MessageTimeline";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

const MESSAGES: ExtremeMessage[] = [
  { id: "u-1", role: "user", text: "检查 nginx 状态" },
  { id: "a-1", role: "assistant", text: "运行正常" },
  { id: "u-2", role: "user", text: "查看磁盘占用" },
  { id: "a-2", role: "assistant", text: "使用率 42%" },
];

describe("MessageTimeline proximity reveal", () => {
  let holder: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    holder = document.createElement("div");
    document.body.appendChild(holder);
    root = createRoot(holder);
  });

  afterEach(() => {
    act(() => root.unmount());
    holder.remove();
    document.body.innerHTML = "";
  });

  it("快速连点时间轴以最后一次为准，切换会话取消未落地的跳转", () => {
    vi.useFakeTimers();
    const box = document.createElement("div");
    box.dataset.motion = "reduced";
    box.innerHTML = '<div data-message-id="u-1"></div>';
    box.scrollTo = vi.fn();
    const stick = { current: true };
    const scrollRef = { current: box };
    const render = (id: string) => act(() => root.render(<MessageTimeline
      messages={MESSAGES} workspaceId={id} asking={false} stick={stick} scrollRef={scrollRef} />));
    const ticks = () => holder.querySelectorAll<HTMLButtonElement>(".extreme-core-timeline button");
    try {
      render("A");
      act(() => {
        ticks()[1].click();
        ticks()[0].click();
        vi.advanceTimersByTime(40);
      });
      expect(stick.current).toBe(false);
      expect(box.scrollTo).toHaveBeenCalledTimes(1);
      expect(box.scrollTo).toHaveBeenCalledWith({ top: 0, behavior: "auto" });
      vi.mocked(box.scrollTo).mockClear();
      act(() => ticks()[1].click());
      render("B");
      act(() => vi.advanceTimersByTime(40));
      expect(box.scrollTo).not.toHaveBeenCalled();
      act(() => {
        ticks()[1].click();
        vi.advanceTimersByTime(40);
      });
      expect(box.scrollTo).toHaveBeenCalledTimes(1);
      expect(stick.current).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it("默认隐藏，指针靠近时间轴时淡入，离开后隐藏", () => {
    const scrollEl = document.createElement("div");
    const stick = { current: true };
    act(() => {
      root.render(
        <div data-testid="chat-area">
          <MessageTimeline
            messages={MESSAGES}
            asking={false}
            workspaceId="w-1"
            scrollRef={{ current: scrollEl }}
            stick={stick}
          />
        </div>,
      );
    });

    const area = holder.querySelector<HTMLElement>('[data-testid="chat-area"]')!;
    const host = holder.querySelector<HTMLElement>(".extreme-core-timeline")!;
    const dock = holder.querySelector<HTMLElement>(".extreme-core-timeline-dock")!;

    // 时间轴相对聊天区域定位，不能跟随有最大宽度的居中正文偏移。
    expect(dock.parentElement).toBe(host);
    expect(dock.classList.contains("left-1")).toBe(true);
    expect(host.querySelector(".extreme-core-column")).toBeNull();

    host.getBoundingClientRect = () =>
      ({ left: 0, right: 800, top: 0, bottom: 600, width: 800, height: 600, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    dock.getBoundingClientRect = () =>
      ({ left: 0, right: 32, top: 0, bottom: 600, width: 32, height: 600, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

    // 初始不可见。
    expect(dock.getAttribute("data-visible")).toBe("false");

    // 指针在聊天区右侧远离时间轴 → 仍隐藏。
    act(() => {
      area.dispatchEvent(new MouseEvent("pointermove", { clientX: 400, clientY: 200, bubbles: true }));
    });
    expect(dock.getAttribute("data-visible")).toBe("false");

    // 指针靠近时间轴左缘缓冲带 → 淡入显示。
    act(() => {
      area.dispatchEvent(new MouseEvent("pointermove", { clientX: 60, clientY: 200, bubbles: true }));
    });
    expect(dock.getAttribute("data-visible")).toBe("true");

    // 移回远处 → 淡出隐藏。
    act(() => {
      area.dispatchEvent(new MouseEvent("pointermove", { clientX: 300, clientY: 200, bubbles: true }));
    });
    expect(dock.getAttribute("data-visible")).toBe("false");

    // 再次靠近后离开容器 → 隐藏。
    act(() => {
      area.dispatchEvent(new MouseEvent("pointermove", { clientX: 20, clientY: 200, bubbles: true }));
    });
    expect(dock.getAttribute("data-visible")).toBe("true");
    act(() => {
      area.dispatchEvent(new MouseEvent("pointerleave", { bubbles: false }));
    });
    expect(dock.getAttribute("data-visible")).toBe("false");
  });

  it("高频连续 pointermove 不会反复取消 rAF，单条动画循环平滑推进刻度 --effect", () => {
    const scrollEl = document.createElement("div");
    const stick = { current: true };
    const manyMessages: ExtremeMessage[] = Array.from({ length: 16 }, (_, idx) =>
      idx % 2 === 0
        ? { id: `u-${idx}`, role: "user", text: `问题 ${idx}` }
        : { id: `a-${idx}`, role: "assistant", text: `回答 ${idx}` },
    );

    const rafQueue = new Map<number, FrameRequestCallback>();
    let nextId = 1;
    const cancelSpy = vi.fn((id: number) => {
      rafQueue.delete(id);
    });
    const rafSpy = vi.fn((cb: FrameRequestCallback) => {
      const id = nextId++;
      rafQueue.set(id, cb);
      return id;
    });
    vi.stubGlobal("requestAnimationFrame", rafSpy);
    vi.stubGlobal("cancelAnimationFrame", cancelSpy);

    try {
      act(() => {
        root.render(
          <div data-testid="chat-area">
            <MessageTimeline
              messages={manyMessages}
              asking={false}
              workspaceId="w-smooth"
              scrollRef={{ current: scrollEl }}
              stick={stick}
            />
          </div>,
        );
      });

      const list = holder.querySelector<HTMLUListElement>(".extreme-core-timeline ul")!;
      list.getBoundingClientRect = () =>
        ({ left: 0, right: 20, top: 100, bottom: 210, width: 20, height: 110, x: 0, y: 100, toJSON: () => ({}) }) as DOMRect;

      // 排空初始挂载与测量的 rAF 队列直到动画静置，再模拟高频移动鼠标。
      let now = performance.now();
      for (let guard = 0; guard < 80 && rafQueue.size > 0; guard += 1) {
        now += 16;
        const batch = Array.from(rafQueue.values());
        rafQueue.clear();
        act(() => {
          for (const cb of batch) cb(now);
        });
      }
      cancelSpy.mockClear();
      rafSpy.mockClear();

      // 连续触发 10 次高频 pointermove（模拟 120Hz/1000Hz 鼠标/触控板）
      for (let step = 0; step < 10; step += 1) {
        act(() => {
          list.dispatchEvent(
            new MouseEvent("pointermove", { clientX: 8, clientY: 110 + step * 5, bubbles: true }),
          );
        });
      }

      // 关键断言：高频 pointermove 期间绝不取消正在等待的 rAF，且只排队 1 次
      expect(cancelSpy).not.toHaveBeenCalled();
      expect(rafSpy).toHaveBeenCalledTimes(1);

      // 推进一帧后，指针附近刻度立刻产生平滑非零 --effect
      const firstCb = Array.from(rafQueue.values())[0];
      rafQueue.clear();
      act(() => {
        firstCb(now + 16);
      });
      const items = Array.from(list.querySelectorAll<HTMLLIElement>("li[data-line-item]"));
      const effects = items.map((el) => parseFloat(el.style.getPropertyValue("--effect") || "0"));
      expect(Math.max(...effects)).toBeGreaterThan(0.1);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
