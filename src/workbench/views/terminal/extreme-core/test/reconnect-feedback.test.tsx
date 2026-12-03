import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { StatusStack } from "../view/StatusStack";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

function baseProps(overrides: Partial<Parameters<typeof StatusStack>[0]> = {}) {
  return {
    askError: null,
    retryMessage: null,
    currentApprovals: [],
    tasks: {},
    decideApprovalById: async () => undefined,
    openPaneTab: () => undefined,
    openChanges: () => undefined,
    sessionId: null,
    hasBoundServer: true,
    serverExists: true,
    serverName: "aliyun",
    reconnecting: false,
    reconnectError: null,
    reconnect: vi.fn(),
    notice: null,
    setNotice: () => undefined,
    stopOverdueId: null,
    activeTask: undefined,
    forceStop: async () => undefined,
    staleTask: null,
    stopPending: false,
    statusLine: "",
    recheckTask: async () => undefined,
    executing: false,
    ...overrides,
  };
}

describe("超能模式断连重连反馈", () => {
  const prevLang = i18n.language;

  beforeEach(async () => {
    document.body.innerHTML = "";
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(async () => {
    document.body.innerHTML = "";
    await i18n.changeLanguage(prevLang);
  });

  it("未连接时显示断连提示与可点击的「重新连接」按钮", async () => {
    const reconnect = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<StatusStack {...baseProps({ reconnect })} />);
    });

    expect(holder.textContent).toContain("服务器未连接：发送与执行都不可用。");
    const button = holder.querySelector("button") as HTMLButtonElement;
    expect(button.textContent).toContain("重新连接");
    expect(button.disabled).toBe(false);

    await act(async () => {
      button.click();
    });
    expect(reconnect).toHaveBeenCalledTimes(1);

    await act(async () => root.unmount());
  });

  it("点击重连后立即切到「连接中…」状态并禁用按钮防止重复点击", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<StatusStack {...baseProps({ reconnecting: true })} />);
    });

    expect(holder.textContent).toContain("正在重新连接 aliyun…");
    const button = holder.querySelector("button") as HTMLButtonElement;
    expect(button.textContent).toContain("连接中…");
    expect(button.disabled).toBe(true);
    expect(button.getAttribute("aria-busy")).toBe("true");
    expect(holder.querySelector(".animate-spin")).not.toBeNull();

    await act(async () => root.unmount());
  });

  it("重连失败后就地展示失败原因并恢复「重新连接」按钮可再次重试", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <StatusStack
          {...baseProps({
            reconnecting: false,
            reconnectError: "连接超时 (tcp)",
          })}
        />,
      );
    });

    expect(holder.textContent).toContain("重新连接失败：连接超时 (tcp)");
    const button = holder.querySelector("button") as HTMLButtonElement;
    expect(button.textContent).toContain("重新连接");
    expect(button.disabled).toBe(false);

    await act(async () => root.unmount());
  });
});
