import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { useChatScroll } from "../use-chat-scroll";

it("keeps following when a command card collapses as new output grows", async () => {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const frames: FrameRequestCallback[] = [];
  let api!: ReturnType<typeof useChatScroll>;
  let height = 2000;
  let viewport = 600;
  function View() {
    api = useChatScroll(true);
    return <div ref={api.ref}><div>messages</div></div>;
  }
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => frames.push(callback));
  try {
    await act(async () => root.render(<View />));
    const node = holder.firstElementChild as HTMLDivElement;
    Object.defineProperties(node, {
      scrollHeight: { get: () => height },
      clientHeight: { get: () => viewport },
    });
    await act(async () => {
      api.follow();
      frames.shift()?.(0);
    });
    expect(node.scrollTop).toBe(1400);

    // The command card collapses while the next output increases total height.
    height = 2100;
    viewport = 650;
    node.scrollTop = 1250;
    await act(async () => {
      node.dispatchEvent(new Event("scroll"));
      api.follow();
      frames.shift()?.(0);
    });
    expect(api.stick.current).toBe(true);
    expect(node.scrollTop).toBe(1450);

    await act(async () => {
      node.dispatchEvent(new WheelEvent("wheel", { deltaY: -30 }));
      node.scrollTop = 1000;
      node.dispatchEvent(new Event("scroll"));
      height = 2200;
      api.follow();
      frames.shift()?.(0);
    });
    expect(api.stick.current).toBe(false);
    expect(node.scrollTop).toBe(1000);

    // A layout-generated scroll near the bottom must not override an upward gesture.
    node.scrollTop = 1520;
    await act(async () => node.dispatchEvent(new Event("scroll")));
    expect(api.stick.current).toBe(false);
    await act(async () => {
      node.dispatchEvent(new WheelEvent("wheel", { deltaY: 20 }));
      node.scrollTop = 1550;
      node.dispatchEvent(new Event("scroll"));
    });
    expect(api.stick.current).toBe(true);

    const selection = window.getSelection()!;
    const range = document.createRange();
    range.selectNodeContents(node.firstElementChild!);
    selection.removeAllRanges();
    selection.addRange(range);
    height = 2400;
    await act(async () => {
      api.follow();
      frames.shift()?.(0);
    });
    expect(node.scrollTop).toBe(1550);
    await act(async () => {
      selection.removeAllRanges();
      document.dispatchEvent(new Event("selectionchange"));
      frames.shift()?.(0);
    });
    expect(node.scrollTop).toBe(1750);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
  }
});
