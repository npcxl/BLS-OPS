import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import {
  alignToBatchBoundary,
  alignToGraphemeBoundary,
  commonPrefixLength,
  computeRevealStep,
  healStreamingTail,
  INITIAL_CHUNK_INTERVAL_MS,
  REVEAL_BATCH_INTERVAL_MS,
  REVEAL_SETTLE_MS,
} from "../stream-reveal";

describe("stream-reveal 纯函数", () => {
  it("字素簇边界对齐：绝不把 emoji 代理对劈成两半", () => {
    const text = "状态🚀正常";
    // "状态" 占 0..2，"🚀" 占 2..4
    expect(alignToGraphemeBoundary(text, 3)).toBe(4);
    expect(alignToGraphemeBoundary(text, 2)).toBe(2);
    expect(alignToGraphemeBoundary(text, 100)).toBe(text.length);
  });

  it("批边界对齐：不截断英文词和加粗标记，顺带收齐临近标点短语", () => {
    expect(alignToBatchBoundary("检查 nginx 服务状态，正常。", 6)).toBe(9);
    expect(alignToBatchBoundary("先查看状态，再排查日志。", 4)).toBe(6);
    expect(alignToBatchBoundary("重点 **配置** 核对", 4)).toBe(5);
  });

  it("公共前缀计算：终态轻度规整时保留已显示前缀", () => {
    expect(commonPrefixLength("检查完成：\n\n第一项 ", "检查完成：\n\n第一项\n第二项")).toBe(10);
    expect(commonPrefixLength("🚀abc", "🚀abd")).toBe(4);
  });

  it("节拍器：突发大块数据平滑分批，排空阶段保持从容统一流速", () => {
    const burst = computeRevealStep({
      remaining: 800,
      deltaMs: REVEAL_BATCH_INTERVAL_MS,
      chunkIntervalMs: INITIAL_CHUNK_INTERVAL_MS,
      draining: false,
      credit: 0,
    });
    expect(burst.advance).toBeGreaterThan(4);
    // 统一批节拍每批仅放出自然词组量，不一下子倾倒半屏
    expect(burst.advance).toBeLessThanOrEqual(20);

    // 排空期按统一舒适速度分批播完（240 字约 1.2~2.2 秒）
    let left = 240;
    let credit = 0;
    let batches = 0;
    while (left > 0 && batches < 80) {
      const step = computeRevealStep({
        remaining: left,
        deltaMs: REVEAL_BATCH_INTERVAL_MS,
        chunkIntervalMs: INITIAL_CHUNK_INTERVAL_MS,
        draining: true,
        credit,
      });
      left -= step.advance;
      credit = step.credit;
      batches += 1;
    }
    expect(left).toBe(0);
    expect(batches).toBeGreaterThanOrEqual(12);
    expect(batches * REVEAL_BATCH_INTERVAL_MS).toBeLessThanOrEqual(2300);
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

  it.each([false, true])("回复首段被更正时不闪空白或倒退到旧内容，减少动效=%s", async reduced => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    holder.className = "extreme-core";
    holder.dataset.motion = reduced ? "reduced" : "normal";
    const root = createRoot(holder);
    const show = async (text: string, asking: boolean) => act(async () => {
      root.render(<MessageList messages={[{ id: "update", role: "assistant", text }]} asking={asking} />);
    });
    try {
      const suffix = reduced ? "检查记录".repeat(480) : "";
      await show("正在查服务" + suffix, true);
      if (reduced) {
        await act(async () => { vi.advanceTimersByTime(100); });
        await show("正在查服务" + suffix + "。", true);
      }
      await show("核对结果已更新" + suffix, reduced);
      expect(holder.textContent).toContain("核对结果已更新");
      expect(holder.textContent).not.toContain("正在查服务");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.useRealTimers();
      vi.unstubAllGlobals();
    }
  });

  it("流式突发大块正文分批淡入，结束后在限定时间内显示全文", async () => {
    vi.useFakeTimers();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    try {
      const initial = "**状态摘要**：`nginx` 正常运行，";
      const burst = initial + "以下是详细核对记录，包含端口监听、配置校验与日志抽检，所有核心服务均已通过健康检查并保持稳定运行状态。".repeat(90);

      await act(async () =>
        root.render(
          <MessageList
            messages={[{ id: "live-1", role: "assistant", text: initial }]}
            asking
          />,
        ),
      );

      expect(holder.querySelector('[data-streaming="true"]')).toBeTruthy();
      expect(holder.querySelector("strong")?.textContent).toBe("状态摘要");

      // 突发大块正文紧接着流式结束（asking: false）：不会一帧拍全，而是分批放出
      await act(async () =>
        root.render(
          <MessageList
            messages={[{ id: "live-1", role: "assistant", text: burst }]}
            asking={false}
          />,
        ),
      );
      expect(holder.querySelector(".extreme-core-markdown-live")).toBeTruthy();
      expect((holder.textContent ?? "").length).toBeLessThan(burst.length);

      // 推进几拍：内容按批渐增
      const lenBefore = (holder.textContent ?? "").length;
      await act(async () => {
        vi.advanceTimersByTime(REVEAL_BATCH_INTERVAL_MS * 4);
      });
      expect((holder.textContent ?? "").length).toBeGreaterThan(lenBefore);

      // 排空 + 尾批淡入完成后切回静态 Markdown
      await act(async () => {
        vi.advanceTimersByTime(1400 + REVEAL_SETTLE_MS);
      });
      expect(holder.querySelector(".extreme-core-markdown-live")).toBeNull();
      expect(holder.textContent?.match(/所有核心服务均已通过健康检查/g)).toHaveLength(90);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.useRealTimers();
      vi.unstubAllGlobals();
    }
  });

  it("首个工具步骤到达时保持正文 MarkdownBody 挂载，不卸载闪跳", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    try {
      const text = "我先检查服务器上的 Nginx 配置。";
      const plainMsg: ExtremeMessage = {
        id: "m-tool",
        role: "assistant",
        taskId: "t-1",
        text,
      };
      await act(async () =>
        root.render(<MessageList messages={[plainMsg]} asking />),
      );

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

      // 同一个 DOM 节点保留挂载，前文完整显示
      const liveNodeAfter = holder.querySelector(".extreme-core-markdown-blocks");
      expect(liveNodeAfter).toBe(liveNodeBefore);
      expect(liveNodeAfter?.textContent?.trim()).toBe(text);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    }
  });

  it("「正在整理结果」结束后终态正文一次性到达时仍按批柔和浮现并最终完整落定", async () => {
    vi.useFakeTimers();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    try {
      // 1) 工具步骤已完成，正处于「正在整理结果」阶段（尚无尾部总结正文）
      const organizingMsg: ExtremeMessage = {
        id: "m-organize",
        role: "assistant",
        taskId: "t-org",
        text: "",
        parts: [
          { kind: "step", id: "s-org-0", taskId: "t-org", stepIndex: 0, label: "检查服务状态" },
        ],
      };
      await act(async () =>
        root.render(<MessageList messages={[organizingMsg]} asking />),
      );

      // 2) 后端终态一次性吐出总结并置 asking = false：不整段硬拍，分批浮现
      const summary =
        "已完成全部检查：Nginx、PostgreSQL 与 Redis 均处于正常运行状态，端口监听、磁盘占用及最近 200 行日志未发现异常报错。建议后续按需开启日志轮转并关注晚高峰内存波动。".repeat(2);
      const finishedMsg: ExtremeMessage = {
        ...organizingMsg,
        text: summary,
        parts: [
          ...organizingMsg.parts!,
          { kind: "text", id: "text-final-org", text: summary },
        ],
      };
      await act(async () =>
        root.render(<MessageList messages={[finishedMsg]} asking={false} />),
      );

      expect(holder.querySelector(".extreme-core-markdown-live")).toBeTruthy();
      expect((holder.textContent ?? "").length).toBeLessThan(summary.length);

      await act(async () => {
        vi.advanceTimersByTime(3200 + REVEAL_SETTLE_MS);
      });
      expect(holder.querySelector(".extreme-core-markdown-live")).toBeNull();
      expect(holder.textContent).toContain("建议后续按需开启日志轮转");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      vi.useRealTimers();
      vi.unstubAllGlobals();
    }
  });
});
