import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { StageDisclosure } from "../view/StageDisclosure";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(1208);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function mount() {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const animations: Animation[] = [];
  const animate = vi.spyOn(HTMLElement.prototype, "animate").mockImplementation(() => {
    const animation = { playState: "running", cancel: vi.fn(), onfinish: null } as unknown as Animation;
    animations.push(animation);
    return animation;
  });
  const render = (open: boolean, label: string, immediate = false) => act(() => {
    root.render(<StageDisclosure open={open} immediate={immediate}>{() => <p>{label}</p>}</StageDisclosure>);
  });
  return { host, render, animations, animate, cleanup() {
    act(() => root.unmount());
    host.remove();
  } };
}

it("收起结束到卸载之间保持零高度，期间新命令不触发列表重绘", () => {
  const { host, render, animations, animate, cleanup } = mount();
  try {
    render(true, "原列表");
    render(false, "原列表");
    render(false, "新命令");
    expect(animate).toHaveBeenCalledTimes(1);
    const [frames, options] = animate.mock.calls[0];
    expect(options).toMatchObject({ fill: "forwards" });
    expect(frames).toMatchObject([{ height: "1208px" }, { height: "0px", opacity: 0 }]);
    expect(host.querySelector("[inert]")?.textContent).toBe("原列表");
    act(() => { animations[0].onfinish?.(new Event("finish") as AnimationPlaybackEvent); });
    expect(host.childElementCount).toBe(0);
    expect(animations[0].cancel).toHaveBeenCalledOnce();
    render(true, "新命令");
    expect(host.textContent).toBe("新命令");
    expect(animate.mock.calls[1][1]).toMatchObject({ fill: "none" });
  } finally { cleanup(); }
});

it("快速反向展开沿用当前高度和透明度，立即收起时清理旧动画", () => {
  const { host, render, animations, animate, cleanup } = mount();
  try {
    render(true, "详情");
    render(false, "详情");
    const node = host.firstElementChild as HTMLElement;
    node.style.height = "58px";
    node.style.opacity = "0.4";
    render(true, "新详情");
    expect(animations[0].onfinish).toBeNull();
    expect(animations[0].cancel).toHaveBeenCalledOnce();
    expect((animate.mock.calls[1][0] as Keyframe[])[0]).toMatchObject({ height: "58px", opacity: "0.4" });
    expect(host.textContent).toBe("新详情");
    render(false, "详情", true);
    expect(host.childElementCount).toBe(0);
    expect(animate).toHaveBeenCalledTimes(2);
  } finally { cleanup(); }
});
