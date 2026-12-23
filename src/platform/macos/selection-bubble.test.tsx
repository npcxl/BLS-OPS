import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { ChatSelection } from "@/workbench/views/terminal/extreme-core/view/ChatSelection";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { native } from "./bridge";
import { selectionAction } from "./selection-bubble";

vi.mock("./bridge", () => ({ nativeReady: () => true, native: vi.fn(async () => true) }));
vi.mock("@/lib/clipboard-feedback", () => ({ copyTextWithFeedback: vi.fn(async () => true) }));

it("keeps chat text local, rejects stale clicks and falls back when AppKit is unavailable", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const chat = document.body.appendChild(document.createElement("div"));
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const selection = window.getSelection()!;
  const open = vi.fn(), quote = vi.fn();
  const scrollRef = { current: chat };
  const render = (locked: boolean) => act(async () => {
    root.render(<ChatSelection scrollRef={scrollRef} locked={locked} onQuote={quote} onOpen={open} />);
  });
  chat.innerHTML = '<div class="extreme-core-message">private text<a href="https://example.org/docs">docs</a></div>';
  chat.getBoundingClientRect = () => new DOMRect(0, 0, 600, 400);
  const select = async (node: Node) => {
    const range = document.createRange();
    range.selectNodeContents(node);
    Object.defineProperty(range, "getClientRects", { value: () => [new DOMRect(40, 80, 120, 20)] });
    await act(async () => {
      selection.removeAllRanges();
      selection.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      await new Promise(requestAnimationFrame);
    });
    const calls = vi.mocked(native).mock.calls.filter(([kind]) => kind === "selection");
    return calls[calls.length - 1][1] as { token: string; locked: boolean; labels: { open?: string } };
  };
  try {
    await render(true);
    const first = await select(chat.firstChild!.firstChild!);
    expect(first.locked).toBe(true);
    expect(first.labels.open).toBeUndefined();
    expect(JSON.stringify(first)).not.toContain("private text");
    expect(document.querySelector('[data-testid="chat-selection"]')).toBeNull();
    selectionAction(first.token, "quote");
    expect(quote).not.toHaveBeenCalled();
    await act(async () => selectionAction(first.token, "copy"));
    expect(copyTextWithFeedback).toHaveBeenCalledWith("private text");
    await render(false);
    const second = await select(chat.firstChild!.firstChild!);
    selectionAction(first.token, "quote");
    expect(quote).not.toHaveBeenCalled();
    await act(async () => selectionAction(second.token, "quote"));
    expect(quote).toHaveBeenCalledWith("private text");
    const link = await select(chat.querySelector("a")!.firstChild!);
    expect(link.labels.open).toBeTruthy();
    expect(JSON.stringify(link)).not.toContain("example.org");
    await act(async () => selectionAction(link.token, "open"));
    expect(open).toHaveBeenCalledWith("https://example.org/docs");
    const last = await select(chat.firstChild!.firstChild!);
    await act(async () => { chat.dispatchEvent(new Event("scroll")); });
    expect(native).toHaveBeenCalledWith("hideSelection", { token: last.token });
    vi.mocked(native).mockResolvedValueOnce(false);
    await select(chat.firstChild!.firstChild!);
    expect(document.querySelectorAll('[data-testid="chat-selection"] button')).toHaveLength(2);
  } finally {
    await act(async () => root.unmount());
    selection.removeAllRanges();
    host.remove();
    chat.remove();
    vi.unstubAllGlobals();
  }
});
