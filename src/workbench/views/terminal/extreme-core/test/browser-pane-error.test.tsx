/**
 * @vitest-environment happy-dom
 */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { BrowserPane } from "../BrowserPane";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
}));

const cleanups: Array<() => void> = [];

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  Object.defineProperty(HTMLElement.prototype, "offsetParent", {
    configurable: true,
    get() {
      return document.body;
    },
  });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    x: 400,
    y: 48,
    left: 400,
    top: 48,
    right: 880,
    bottom: 648,
    width: 480,
    height: 600,
    toJSON: () => ({}),
  } as DOMRect);
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1200 });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 800 });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private cb: () => void;
      constructor(cb: () => void) {
        this.cb = cb;
      }
      observe() {
        (window as unknown as { __triggerBrowserResize?: () => void }).__triggerBrowserResize = this.cb;
      }
      disconnect() {}
    },
  );
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
    cb(0);
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => undefined);
});

afterEach(() => {
  while (cleanups.length > 0) cleanups.pop()?.();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

describe("BrowserPane 错误格式化与临时边界错误恢复", () => {
  it("后端结构化 OpsError 对象显示真实原因而非 [object Object]，边界恢复后自动收起红条", async () => {
    vi.spyOn(opsApi, "extremeBrowserOpen").mockResolvedValue(true);
    vi.spyOn(opsApi, "extremeBrowserShow").mockResolvedValue(undefined);
    vi.spyOn(opsApi, "extremeBrowserHistoryState").mockResolvedValue({
      canGoBack: false,
      canGoForward: false,
    });
    const boundsSpy = vi
      .spyOn(opsApi, "extremeBrowserBounds")
      .mockRejectedValueOnce({ stage: "input", message: "网页区域超出窗口客户区" })
      .mockResolvedValueOnce(undefined);

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    cleanups.push(() => {
      act(() => root.unmount());
      holder.remove();
    });

    await act(async () => {
      root.render(
        <BrowserPane
          workspaceId="ws-1"
          url="https://test.xlcig.cn/auth/login"
          onUrlChange={vi.fn()}
        />,
      );
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(holder.textContent).not.toContain("[object Object]");
    expect(holder.textContent).toContain("网页区域超出窗口客户区");

    // 布局变化后 bounds 同步恢复成功：自动收起残留的临时红条
    await act(async () => {
      (window as unknown as { __triggerBrowserResize?: () => void }).__triggerBrowserResize?.();
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(boundsSpy).toHaveBeenCalledTimes(2);
    expect(holder.textContent).not.toContain("网页区域超出窗口客户区");
  });
});
