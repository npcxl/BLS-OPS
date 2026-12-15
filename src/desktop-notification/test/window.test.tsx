import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

const mocks = vi.hoisted(() => {
  const handlers = new Map<string, ((event: { payload: unknown }) => void)[]>();
  const glassState = {
    mounts: 0,
    unmounts: 0,
    lastOnFirstFrame: undefined as (() => void) | undefined,
    lastOnError: undefined as (() => void) | undefined,
  };
  const invoke = vi.fn(async (cmd: string) => {
    if (cmd === "desktop_notification_pending") return null;
    if (cmd === "desktop_notification_frame") return new ArrayBuffer(16);
    return null;
  });
  return {
    handlers,
    glassState,
    invoke,
    emit(name: string, payload: unknown = {}) {
      for (const handler of handlers.get(name) ?? []) handler({ payload });
    },
    reset() {
      handlers.clear();
      glassState.mounts = 0;
      glassState.unmounts = 0;
      glassState.lastOnFirstFrame = undefined;
      glassState.lastOnError = undefined;
      invoke.mockClear();
    },
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: (event: unknown) => void) => {
    const list = mocks.handlers.get(name) ?? [];
    list.push(handler as never);
    mocks.handlers.set(name, list);
    return () => {
      const current = mocks.handlers.get(name) ?? [];
      mocks.handlers.set(
        name,
        current.filter((entry) => entry !== handler),
      );
    };
  },
}));

vi.mock("@/components/ui/glass-surface", async () => {
  const React = await import("react");
  return {
    default: function MockGlassSurface({
      onFirstFrame,
      onError,
      children,
    }: {
      onFirstFrame?: () => void;
      onError?: () => void;
      children?: React.ReactNode;
    }) {
      mocks.glassState.lastOnFirstFrame = onFirstFrame;
      mocks.glassState.lastOnError = onError;
      React.useEffect(() => {
        mocks.glassState.mounts += 1;
        return () => {
          mocks.glassState.unmounts += 1;
        };
      }, []);
      return React.createElement("div", { "data-testid": "mock-glass-surface" }, children);
    },
  };
});

import { DesktopNotificationWindow } from "../window";

function makeFrameBuffer(seq: number, width = 2, height = 2): ArrayBuffer {
  const buffer = new ArrayBuffer(16 + width * height * 4);
  const view = new DataView(buffer);
  view.setBigUint64(0, BigInt(seq), true);
  view.setUint32(8, width, true);
  view.setUint32(12, height, true);
  return buffer;
}

describe("DesktopNotificationWindow 渲染与生命周期", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mocks.reset();
    document.body.innerHTML = "";
    // jsdom 无 canvas 2d 上下文，提供最小 mock 验证帧写入与 GlassSurface 挂载。
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      putImageData: vi.fn(),
    } as unknown as CanvasRenderingContext2D);
    if (typeof globalThis.ImageData === "undefined") {
      vi.stubGlobal(
        "ImageData",
        class {
          constructor(
            public data: Uint8ClampedArray,
            public width: number,
            public height: number,
          ) {}
        },
      );
    }
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  it("常驻实色提醒不拉取桌面帧或创建 WebGL，关闭后清理订阅", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => root.render(<DesktopNotificationWindow />));
    await act(async () => {
      mocks.emit("desktop-notification:show", {
        id: "extreme-running", title: "后台运行", durationMs: 0, solid: true, dismissLabel: "关闭通知",
      });
    });
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(holder.querySelector('button[aria-label="关闭通知"]')).not.toBeNull();
    expect(holder.querySelector(".bg-surface-1")).not.toBeNull();
    expect(mocks.invoke.mock.calls.some(([cmd]) => cmd === "desktop_notification_frame")).toBe(false);
    expect(mocks.glassState.mounts).toBe(0);
    await act(async () => mocks.emit("desktop-notification:reset"));
    expect(holder.textContent).toBe("");
    await act(async () => root.unmount());
    expect([...mocks.handlers.values()].flat()).toHaveLength(0);
  });

  it("同 id 就地更新不重置玻璃与首帧，不闪烁也不重建 GlassSurface", async () => {
    mocks.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "desktop_notification_pending") return null;
      if (cmd === "desktop_notification_frame") return makeFrameBuffer(1);
      return null;
    });

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<DesktopNotificationWindow />);
      await Promise.resolve();
    });

    await act(async () => {
      mocks.emit("desktop-notification:show", {
        id: "extreme-approval-1|call-1",
        title: "确认重载 Nginx",
        durationMs: 0,
        buttons: [
          { key: "deny", label: "拒绝执行" },
          { key: "allow", label: "允许本次" },
        ],
      });
      await Promise.resolve();
    });

    expect(holder.querySelector('[data-testid="mock-glass-surface"]')).not.toBeNull();
    expect(mocks.glassState.mounts).toBe(1);

    await act(async () => {
      mocks.glassState.lastOnFirstFrame?.();
    });
    const card = holder.querySelector(".rounded-\\[16px\\]") as HTMLElement;
    expect(card.className).toContain("opacity-100");
    // 文案使用主题色令牌而非写死 text-black，深色主题下同样可读。
    expect(holder.innerHTML).not.toContain("text-black");

    // 同一条审批就地更新为「已允许」：卡片保持可见，GlassSurface 不卸载重装。
    await act(async () => {
      mocks.emit("desktop-notification:show", {
        id: "extreme-approval-1|call-1",
        title: "已允许 · 正在执行",
        durationMs: 4000,
      });
      await Promise.resolve();
    });

    expect(card.className).toContain("opacity-100");
    expect(holder.textContent).toContain("已允许 · 正在执行");
    expect(mocks.glassState.mounts).toBe(1);
    expect(mocks.glassState.unmounts).toBe(0);

    await act(async () => root.unmount());
  });

  it("退场淡出期间保留原背景，若中途收到同 id 更新则取消旧关闭定时器", async () => {
    mocks.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "desktop_notification_pending") return null;
      if (cmd === "desktop_notification_frame") return makeFrameBuffer(1);
      return null;
    });

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<DesktopNotificationWindow />);
      await Promise.resolve();
    });

    await act(async () => {
      mocks.emit("desktop-notification:show", {
        id: "extreme-running",
        title: "还有任务在后台运行",
        durationMs: 0,
      });
      await Promise.resolve();
    });
    await act(async () => {
      mocks.glassState.lastOnFirstFrame?.();
    });

    // 点关闭进入 leaving：淡出期间 GlassSurface 仍保持挂载（不能先抽底色只剩浮字）。
    const closeBtn = holder.querySelector('button[aria-label]') as HTMLButtonElement;
    await act(async () => {
      closeBtn.click();
    });
    expect(holder.querySelector('[data-testid="mock-glass-surface"]')).not.toBeNull();
    expect(mocks.glassState.unmounts).toBe(0);

    // 50ms 后同 id 刷新：应取消退场定时器并恢复可见，200ms 后不会误调 dismiss。
    await act(async () => {
      vi.advanceTimersByTime(50);
      mocks.emit("desktop-notification:show", {
        id: "extreme-running",
        title: "还有 2 个任务在后台运行",
        durationMs: 0,
      });
      vi.advanceTimersByTime(200);
    });

    const dismissCalls = mocks.invoke.mock.calls.filter(
      ([cmd]) => cmd === "desktop_notification_dismiss",
    );
    expect(dismissCalls).toHaveLength(0);
    expect(holder.querySelector(".rounded-\\[16px\\]")?.className).toContain("opacity-100");

    await act(async () => root.unmount());
  });

  it("WebGL 失败回调触发时立刻回退实色底，不白等 700ms 超时", async () => {
    mocks.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "desktop_notification_pending") return null;
      if (cmd === "desktop_notification_frame") return makeFrameBuffer(1);
      return null;
    });

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<DesktopNotificationWindow />);
      await Promise.resolve();
    });

    await act(async () => {
      mocks.emit("desktop-notification:show", {
        id: "notice-fallback",
        title: "任务完成",
        durationMs: 0,
      });
      await Promise.resolve();
    });

    await act(async () => {
      mocks.glassState.lastOnError?.();
    });

    expect(holder.querySelector(".bg-surface-1")).not.toBeNull();
    expect(holder.querySelector(".rounded-\\[16px\\]")?.className).toContain("opacity-100");

    await act(async () => root.unmount());
  });
});
