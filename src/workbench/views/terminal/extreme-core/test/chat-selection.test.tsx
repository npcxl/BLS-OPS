import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { selectedWebsite } from "../browser-address";
import { ChatSelection } from "../view/ChatSelection";

vi.mock("@/lib/clipboard-feedback", () => ({ copyTextWithFeedback: vi.fn(async () => true) }));
it("只接受单个网页地址，忽略危险协议、凭据和普通文本", () => {
  expect(selectedWebsite(" https://example.org/a?q=3#abc。 ")).toBe("https://example.org/a?q=3#abc");
  expect(selectedWebsite("ops.example.com/page")).toBe("https://ops.example.com/page");
  expect(selectedWebsite("http://localhost:3000")).toBe("http://localhost:3000/");
  for (const value of [
    "普通文字",
    "请访问 https://example.org",
    "javascript:alert(1)",
    "file:///tmp/a",
    "https://user:password@example.org",
    "/etc/nginx",
    "data:text/html,x",
  ])
    expect(selectedWebsite(value)).toBeNull();
});

it("消息内选区支持原样复制、引用、打开链接，选区移出消息后关闭", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const chat = document.body.appendChild(document.createElement("div"));
  chat.innerHTML =
    '<div class="extreme-core-message">前文 选中的内容 后文</div><div class="extreme-core-message"><a href="https://example.org/read">阅读文档</a></div><p>外部</p>';
  chat.getBoundingClientRect = () => new DOMRect(0, 0, 640, 400);
  const quote = vi.fn(),
    open = vi.fn();
  const selection = window.getSelection()!;
  const choose = async (node: Node, start: number, end: number) => {
    const range = document.createRange();
    range.setStart(node, start);
    range.setEnd(node, end);
    Object.defineProperty(range, "getClientRects", { value: () => [new DOMRect(50, 120, 100, 16)] });
    await act(async () => {
      selection.removeAllRanges();
      selection.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      await new Promise(requestAnimationFrame);
    });
  };
  const buttons = () =>
    Array.from(document.querySelectorAll<HTMLButtonElement>('[data-testid="chat-selection"] button'));
  try {
    await act(async () =>
      root.render(
        <ChatSelection scrollRef={{ current: chat }} locked={false} onQuote={quote} onOpen={open} />,
      ),
    );
    await choose(chat.firstChild!.firstChild!, 3, 8);
    expect(buttons().map((b) => b.textContent)).toEqual(["复制", "添加到对话"]);
    await act(async () => buttons()[0].click());
    expect(copyTextWithFeedback).toHaveBeenCalledWith("选中的内容");
    await choose(chat.firstChild!.firstChild!, 3, 8);
    await act(async () => buttons()[1].click());
    expect(quote).toHaveBeenCalledWith("选中的内容");
    await choose(chat.querySelector("a")!.firstChild!, 0, 4);
    expect(buttons()[2].textContent).toBe("在右侧打开");
    await act(async () => buttons()[2].click());
    expect(open).toHaveBeenCalledWith("https://example.org/read");
    await choose(chat.querySelector("p")!.firstChild!, 0, 2);
    expect(buttons()).toHaveLength(0);
  } finally {
    await act(async () => root.unmount());
    selection.removeAllRanges();
    chat.remove();
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});
