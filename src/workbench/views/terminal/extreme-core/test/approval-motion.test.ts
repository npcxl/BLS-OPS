import { expect, it, vi } from "vitest";
import { prepareApprovalMotion } from "../approval-motion";
import { workModeCopy } from "../command-presentation";

it("旧审批只改自称，保留命令、路径和第三方名称", () => {
  expect(workModeCopy("平台自动备份在目录上做 `cmp` 时失败")).toBe("在 Work 模式下，自动备份在目录上做 `cmp` 时失败");
  const raw = "云平台已连接，`平台自动备份` /tmp/平台备份\n```sh\necho 平台自动备份\n```";
  expect(workModeCopy(raw)).toBe(raw);
});

it("允许收进操作行，拒绝横向回弹，动画结束后移除副本，减弱动效时跳过", async () => {
  const root = document.body.appendChild(document.createElement("div"));
  root.className = "extreme-core";
  root.innerHTML = '<section data-approval-key="task:call"><div><button id="submit">允许</button></div></section>';
  const card = root.querySelector("section > div") as HTMLElement;
  const original = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "animate");
  const animate = vi.fn((_frames: Keyframe[]) => ({ finished: Promise.resolve() }));
  Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, value: animate });
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  card.getBoundingClientRect = () => new DOMRect(100, 200, 500, 130);
  try {
    root.dataset.motion = "reduced";
    expect(prepareApprovalMotion("task:call", true)).toBeUndefined();
    root.dataset.motion = "normal";
    const allow = prepareApprovalMotion("task:call", true);
    const deny = prepareApprovalMotion("task:call", false);
    expect(animate).not.toHaveBeenCalled();
    card.remove();
    allow?.();
    expect(root.querySelector("#submit")).toBeNull();
    expect(animate.mock.calls[0][0].some(frame => String(frame.transform).includes("scale(.035)"))).toBe(true);
    await Promise.resolve();
    expect(root.children).toHaveLength(1);
    deny?.();
    expect(animate.mock.calls[1][0].some(frame => String(frame.transform).includes("translateX(-5px)"))).toBe(true);
    await Promise.resolve();
    expect(root.children).toHaveLength(1);
  } finally {
    root.remove();
    vi.unstubAllGlobals();
    if (original) Object.defineProperty(HTMLElement.prototype, "animate", original);
    else Reflect.deleteProperty(HTMLElement.prototype, "animate");
  }
});
