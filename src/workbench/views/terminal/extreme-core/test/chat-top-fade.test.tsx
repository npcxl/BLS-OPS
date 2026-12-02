import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useChatScroll } from "../use-chat-scroll";

describe("聊天顶部渐隐滚动状态", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("只在用户滚动期间启用粘性消息，停下后恢复", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    function Harness() {
      const scroll = useChatScroll(true);
      return <div ref={scroll.ref}><div /></div>;
    }
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<Harness />));
      const scroller = holder.firstElementChild as HTMLDivElement;
      expect(scroller.dataset.userScrolling).toBeUndefined();
      scroller.dispatchEvent(new WheelEvent("wheel", { deltaY: -30 }));
      expect(scroller.dataset.userScrolling).toBe("true");
      vi.advanceTimersByTime(400);
      expect(scroller.dataset.userScrolling).toBe("true");
      scroller.dispatchEvent(new WheelEvent("wheel", { deltaY: -30 }));
      vi.advanceTimersByTime(649);
      expect(scroller.dataset.userScrolling).toBe("true");
      vi.advanceTimersByTime(1);
      expect(scroller.dataset.userScrolling).toBeUndefined();
      scroller.dispatchEvent(new Event("scroll"));
      expect(scroller.dataset.userScrolling).toBeUndefined();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("在顶部隐藏，滚过 8px 后显现并保持，回到顶部恢复隐藏且滚动过程不触发逐帧重渲染", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    let renders = 0;
    let scrollApi!: ReturnType<typeof useChatScroll>;

    function Harness() {
      renders += 1;
      scrollApi = useChatScroll(true);
      return (
        <div className="extreme-core-chat-layout" data-scrolled-top="false">
          <div ref={scrollApi.ref} className="extreme-core-chat">
            <div style={{ height: 1200 }} />
          </div>
          <div aria-hidden="true" className="extreme-core-chat-top-fade" />
        </div>
      );
    }

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<Harness />));
      const host = holder.querySelector<HTMLElement>(".extreme-core-chat-layout")!;
      const scroller = holder.querySelector<HTMLDivElement>(".extreme-core-chat")!;
      Object.defineProperty(scroller, "clientHeight", { value: 400, configurable: true });
      Object.defineProperty(scroller, "scrollHeight", { value: 1200, configurable: true });

      expect(host.dataset.scrolledTop).toBe("false");

      // 仍在阈值内（<= 8px）：保持隐藏
      scroller.scrollTop = 8;
      scroller.dispatchEvent(new Event("scroll"));
      expect(host.dataset.scrolledTop).toBe("false");

      // 超过 8px：显现（先记录此时的渲染次数，确保后续连续滚动不再触发重渲染）
      scroller.scrollTop = 9;
      scroller.dispatchEvent(new Event("scroll"));
      expect(host.dataset.scrolledTop).toBe("true");
      const rendersAfterCrossing = renders;

      // 快速向下继续滚动并在中间停住：保持显现且无额外 React 重渲染
      for (const top of [24, 96, 240, 420, 300]) {
        scroller.scrollTop = top;
        scroller.dispatchEvent(new Event("scroll"));
        expect(host.dataset.scrolledTop).toBe("true");
      }
      expect(renders).toBe(rendersAfterCrossing);

      // 滚回顶部：恢复隐藏
      scroller.scrollTop = 0;
      scroller.dispatchEvent(new Event("scroll"));
      expect(host.dataset.scrolledTop).toBe("false");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
