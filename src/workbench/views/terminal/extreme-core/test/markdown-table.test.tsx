import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import { opsApi } from "@/api/ops-api";
import { createStreamFilter, visibleStream } from "../chat-actions";
import { MessageList } from "../MessageList";
import { REVEAL_SETTLE_MS } from "../stream-reveal";

function streamBy(raw: string, size: number): string {
  const filter = createStreamFilter();
  let out = "";
  for (let i = 0; i < raw.length; i += size) {
    out += filter.push(raw.slice(i, i + size));
  }
  return out + filter.finish();
}

async function renderMessages(
  messages: { id: string; role: "user" | "assistant"; text: string }[],
  opts: { asking?: boolean; sessionId?: string } = {},
) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await act(async () =>
    root.render(
      <MessageList
        messages={messages}
        asking={opts.asking ?? false}
        sessionId={opts.sessionId}
      />,
    ),
  );
  return {
    holder,
    rerender: async (
      next: { id: string; role: "user" | "assistant"; text: string }[],
      asking = false,
    ) => {
      await act(async () =>
        root.render(
          <MessageList messages={next} asking={asking} sessionId={opts.sessionId} />,
        ),
      );
    },
    cleanup: async () => {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    },
  };
}

describe("Markdown 表格末列渲染与流式定稿", () => {
  it("禁用 XMarkdown 默认 table 样式并在 ReplyTable 容器内完整渲染多列末列", async () => {
    const stat = vi.spyOn(opsApi, "sftpStat").mockResolvedValue({
      name: "web-gateway.conf",
      path: "/etc/nginx/conf.d/web-gateway.conf",
      kind: "file",
      size: 512,
      hidden: false,
    });
    const md = [
      "当前服务器检查结果：",
      "",
      "| 名称 | 类型 | 状态 | 镜像 | 端口 | 配置文件 |",
      "| --- | --- | --- | --- | --- | --- |",
      "| web-gateway | docker | Up 3 days | registry.example.com/ops/web-gateway:v2.4.1 | 0.0.0.0:80->80/tcp | /etc/nginx/conf.d/web-gateway.conf |",
    ].join("\n");

    const view = await renderMessages([{ id: "m-wide", role: "assistant", text: md }], {
      sessionId: "sess-1",
    });
    try {
      const root = view.holder.querySelector(".extreme-core-markdown")!;
      for (const tag of ["p", "ul", "ol", "li", "table"]) {
        expect(root.classList.contains(`x-md-disable-${tag}`)).toBe(true);
      }
      expect(root.classList.contains("x-md-disable-th")).toBe(true);
      expect(root.classList.contains("x-md-disable-td")).toBe(true);

      const wrapper = view.holder.querySelector('[data-testid="reply-table"]')!;
      expect(wrapper).toBeTruthy();
      expect(wrapper.parentElement?.parentElement?.className).toContain("min-w-0");

      const headers = [...wrapper.querySelectorAll("th")].map((el) => el.textContent?.trim());
      expect(headers).toEqual(["名称", "类型", "状态", "镜像", "端口", "配置文件"]);

      const cells = [...wrapper.querySelectorAll("tbody tr td")].map((el) =>
        el.textContent?.trim(),
      );
      expect(cells).toEqual([
        "web-gateway",
        "docker",
        "Up 3 days",
        "registry.example.com/ops/web-gateway:v2.4.1",
        "0.0.0.0:80->80/tcp",
        "/etc/nginx/conf.d/web-gateway.conf",
      ]);
      expect(wrapper.querySelectorAll("tbody tr td")[5]?.getAttribute("data-empty")).toBeNull();
    } finally {
      await view.cleanup();
      stat.mockRestore();
    }
  });

  it("合法空值与缺失末列均保留空文本（复制不伪造字符）并标记 data-empty 展示弱化占位", async () => {
    const md = [
      "| 服务 | 状态 | 备注 |",
      "| --- | --- | --- |",
      "| nginx | running | |",
      "| redis | running ||",
      "| mysql | running |",
      "| api | running | 正常 |",
    ].join("\n");

    const view = await renderMessages([{ id: "m-empty", role: "assistant", text: md }]);
    try {
      const rows = [...view.holder.querySelectorAll("tbody tr")];
      expect(rows).toHaveLength(4);
      for (const idx of [0, 1, 2]) {
        const tds = [...rows[idx].querySelectorAll("td")];
        expect(tds).toHaveLength(3);
        // DOM 实际文本为空，拖选/复制时保留真实空数据，视觉「—」由 CSS ::after 提供。
        expect(tds[2].textContent).toBe("");
        expect(tds[2].getAttribute("data-empty")).toBe("true");
      }
      const lastTds = [...rows[3].querySelectorAll("td")];
      expect(lastTds[2].textContent).toBe("正常");
      expect(lastTds[2].getAttribute("data-empty")).toBeNull();
    } finally {
      await view.cleanup();
    }
  });

  it("正确解析转义管道符、保留 `<none>` 尖括号值且流式过滤器不误截断 `<|`", async () => {
    const raw = [
      "| 服务 | 过滤表达式 | 末列说明 |",
      "| --- | --- | --- |",
      "| nginx | ps aux \\| grep nginx | 正常监听 |",
      "| app | `a \\| b` | <none> |",
      "| alert | threshold<\\|warn | 末列保留 |",
    ].join("\n");

    // 验证流式过滤与一次性过滤一致，且保留末列（即使含裸 `<|` 也不被误截断）。
    const rawWithBareAnglePipe = "| alert | threshold<|warn | 末列保留 |";
    expect(visibleStream(rawWithBareAnglePipe)).toBe(rawWithBareAnglePipe);
    expect(streamBy(rawWithBareAnglePipe, 2)).toBe(rawWithBareAnglePipe);
    expect(visibleStream(raw)).toBe(raw);
    expect(streamBy(raw, 2)).toBe(raw);
    expect(streamBy(raw, 3)).toBe(raw);

    const view = await renderMessages([{ id: "m-pipe", role: "assistant", text: raw }]);
    try {
      const rows = [...view.holder.querySelectorAll("tbody tr")];
      expect(rows).toHaveLength(3);
      expect([...rows[0].querySelectorAll("td")].map((td) => td.textContent?.trim())).toEqual([
        "nginx",
        "ps aux | grep nginx",
        "正常监听",
      ]);
      expect([...rows[1].querySelectorAll("td")].map((td) => td.textContent?.trim())).toEqual([
        "app",
        "a | b",
        "<none>",
      ]);
      expect([...rows[2].querySelectorAll("td")].map((td) => td.textContent?.trim())).toEqual([
        "alert",
        "threshold<|warn",
        "末列保留",
      ]);
    } finally {
      await view.cleanup();
    }
  });

  it("表格在回复末尾：流式期间允许最后一行生成，结束后用权威全文定稿且保持净化规则", async () => {
    vi.useFakeTimers();
    const partial = [
      "检查完成：",
      "",
      "| 服务 | 状态 | 端口 |",
      "| --- | --- | --- |",
      "| nginx | running | 80 |",
      "| redis | run",
    ].join("\n");

    const full = [
      "检查完成：",
      "",
      "| 服务 | 状态 | 端口 |",
      "| --- | --- | --- |",
      "| nginx | running | 80 |",
      "| redis | running | <img src=x onerror=alert(1)>6379 |",
    ].join("\n");

    const view = await renderMessages([{ id: "m-end", role: "assistant", text: partial }], {
      asking: true,
    });
    try {
      // 结束流式后用权威全文定稿；终态仍会柔和浮现一小段，推进定时器直到落定。
      await view.rerender([{ id: "m-end", role: "assistant", text: full }], false);
      await act(async () => {
        vi.advanceTimersByTime(3200 + REVEAL_SETTLE_MS);
      });

      const rows = [...view.holder.querySelectorAll("tbody tr")];
      expect(rows).toHaveLength(2);
      const lastCellText = rows[1].querySelectorAll("td")[2]?.textContent?.trim() ?? "";
      expect(lastCellText).toContain("6379");
      // 原始 HTML 被转义且 DOMPurify 净化规则生效：不会挂载真实 img / script 节点。
      expect(view.holder.querySelector("img")).toBeNull();
      expect(view.holder.querySelector("script")).toBeNull();
    } finally {
      await view.cleanup();
      vi.useRealTimers();
    }
  });
});
