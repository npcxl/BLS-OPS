import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import {
  alignToGraphemeBoundary,
  commonPrefixLength,
  computeRevealStep,
  healStreamingTail,
  INITIAL_CHUNK_INTERVAL_MS,
} from "../stream-reveal";

describe("stream-reveal 纯函数", () => {
  it("字素簇边界对齐：绝不把 emoji 代理对劈成两半", () => {
    const text = "状态🚀正常";
    // "状态" 占 0..2，"🚀" 占 2..4
    expect(alignToGraphemeBoundary(text, 3)).toBe(4);
    expect(alignToGraphemeBoundary(text, 2)).toBe(2);
    expect(alignToGraphemeBoundary(text, 100)).toBe(text.length);
  });

  it("公共前缀计算：终态轻度规整时保留已显示前缀", () => {
    expect(commonPrefixLength("检查完成：\n\n第一项 ", "检查完成：\n\n第一项\n第二项")).toBe(10);
    expect(commonPrefixLength("🚀abc", "🚀abd")).toBe(4);
  });

  it("节拍器：突发大块数据平滑分帧，排空阶段约 240ms 内顺畅播完", () => {
    const burst = computeRevealStep({
      remaining: 800,
      deltaMs: 16,
      chunkIntervalMs: INITIAL_CHUNK_INTERVAL_MS,
      draining: false,
      credit: 0,
    });
    expect(burst.advance).toBeGreaterThan(0);
    expect(burst.advance).toBeLessThan(80);

    // 排空期推进更快，能在十余帧内播完剩余积压
    let left = 240;
    let credit = 0;
    let frames = 0;
    while (left > 0 && frames < 40) {
      const step = computeRevealStep({
        remaining: left,
        deltaMs: 16,
        chunkIntervalMs: INITIAL_CHUNK_INTERVAL_MS,
        draining: true,
        credit,
      });
      left -= step.advance;
      credit = step.credit;
      frames += 1;
    }
    expect(left).toBe(0);
    expect(frames).toBeGreaterThan(3);
    expect(frames).toBeLessThan(25);
  });

  it("尾巴自愈：自动闭合半截加粗/行内代码，不隐藏表格，不误伤围栏代码", () => {
    expect(healStreamingTail("正在检查 **Nginx 配置")).toBe("正在检查 **Nginx 配置**");
    expect(healStreamingTail("路径为 `/etc/nginx/nginx.conf")).toBe(
      "路径为 `/etc/nginx/nginx.conf`",
    );
    // 仅有裸标记、尚无正文时不补全空标签
    expect(healStreamingTail("重点：**")).toBe("重点：**");
    // 未闭合围栏代码原样交给 marked 实时渲染代码块
    const fence = "```bash\necho **hello\n`date";
    expect(healStreamingTail(fence)).toBe(fence);
    // 表格绝不被吞掉或隐藏
    const table = "| 服务 | 状态 |\n| --- | --- |\n| nginx | running |";
    expect(healStreamingTail(table)).toBe(table);
  });
});

describe("MessageList 流式呈现与平滑排空", () => {
  it("历史消息立即完整渲染，不进入流式或排空态", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    try {
      await act(async () =>
        root.render(
          <MessageList
            messages={[{ id: "hist-1", role: "assistant", text: "**已完成**检查。" }]}
            asking={false}
          />,
        ),
      );
      expect(holder.querySelector(".extreme-core-markdown-live")).toBeNull();
      expect(holder.querySelector("strong")?.textContent).toBe("已完成");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    }
  });

  it("流式期间实时渲染富文本并在结束时平滑排空而非一帧倾倒", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    const queue = new Map<number, FrameRequestCallback>();
    let nextId = 1;
    let clock = 100;
    const rafSpy = vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      const id = nextId++;
      queue.set(id, cb);
      return id;
    });
    const cafSpy = vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
      queue.delete(id);
    });
    const stepFrame = async (ms = 16) => {
      clock += ms;
      const pending = [...queue.entries()];
      queue.clear();
      await act(async () => {
        for (const [, cb] of pending) cb(clock);
      });
    };

    try {
      const initial = "**状态摘要**：`nginx` 正常运行，";
      const burst = initial + "以下是详细核对记录，包含端口监听、配置校验与日志抽检，所有核心服务均已通过健康检查并保持稳定运行状态。".repeat(3);

      await act(async () =>
        root.render(
          <MessageList
            messages={[{ id: "live-1", role: "assistant", text: initial }]}
            asking
          />,
        ),
      );

      // 走 4 帧让实时流式播出一截，并验证半截/完整 Markdown 实时成富文本（非裸星号）
      for (let i = 0; i < 6; i += 1) await stepFrame(16);
      expect(holder.querySelector('[data-streaming="true"]')).toBeTruthy();
      expect(holder.querySelector("strong")?.textContent).toBe("状态摘要");

      // 突发大块正文紧接着流式结束（asking: false）：应进入 draining 平滑排空，而不是 1 帧全拍出来
      await act(async () =>
        root.render(
          <MessageList
            messages={[{ id: "live-1", role: "assistant", text: burst }]}
            asking={false}
          />,
        ),
      );
      expect(holder.querySelector('[data-streaming="draining"]')).toBeTruthy();
      const midLen = holder.textContent?.length ?? 0;
      expect(midLen).toBeLessThan(burst.length);

      // 连续推进若干帧直到排空完成，平滑落定到最终 Markdown
      for (let i = 0; i < 30 && queue.size > 0; i += 1) await stepFrame(16);
      expect(holder.querySelector(".extreme-core-markdown-live")).toBeNull();
      expect(holder.textContent).toContain("所有核心服务均已通过健康检查");
    } finally {
      rafSpy.mockRestore();
      cafSpy.mockRestore();
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    }
  });

  it("首个工具步骤到达时保持正文 MarkdownBody 挂载，不卸载闪跳", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    const queue = new Map<number, FrameRequestCallback>();
    let nextId = 1;
    let clock = 100;
    const rafSpy = vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      const id = nextId++;
      queue.set(id, cb);
      return id;
    });
    const cafSpy = vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
      queue.delete(id);
    });
    const stepFrame = async (ms = 16) => {
      clock += ms;
      const pending = [...queue.entries()];
      queue.clear();
      await act(async () => {
        for (const [, cb] of pending) cb(clock);
      });
    };

    try {
      const text = "我先检查服务器上的 Nginx 配置文件与端口监听状态，确认没有异常后再给出完整清理建议。";
      const plainMsg: ExtremeMessage = {
        id: "m-tool",
        role: "assistant",
        taskId: "t-1",
        text,
      };
      await act(async () =>
        root.render(<MessageList messages={[plainMsg]} asking />),
      );

      await stepFrame(16);
      await stepFrame(16);
      const liveNodeBefore = holder.querySelector(".extreme-core-markdown-live");
      expect(liveNodeBefore).toBeTruthy();

      // 首个工具到来：切换成 parts（使用与 partsOf 一致的 text-${id}）
      const withStep: ExtremeMessage = {
        ...plainMsg,
        parts: [
          { kind: "text", id: "text-m-tool", text },
          { kind: "step", id: "s0", taskId: "t-1", stepIndex: 0, label: "检查配置" },
        ],
      };
      await act(async () =>
        root.render(<MessageList messages={[withStep]} asking />),
      );

      // 同一个 DOM 节点保留挂载并进入 draining，没有卸载重建
      const liveNodeAfter = holder.querySelector(".extreme-core-markdown-live");
      expect(liveNodeAfter).toBe(liveNodeBefore);
      expect(liveNodeAfter?.getAttribute("data-streaming")).toBe("draining");
    } finally {
      rafSpy.mockRestore();
      cafSpy.mockRestore();
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    }
  });
});
