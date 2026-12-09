import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { NewTaskPage } from "../NewTaskPage";
import { ServerConnectionPopover } from "../view/ServerConnectionPopover";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

describe("右侧断连悬浮弹窗与重连反馈", () => {
  const prevLang = i18n.language;

  beforeEach(async () => {
    document.body.innerHTML = "";
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(async () => {
    document.body.innerHTML = "";
    await i18n.changeLanguage(prevLang);
  });

  it("未连接时在右侧持续提供重新连接入口", async () => {
    const onReconnect = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <ServerConnectionPopover
          disconnected
          serverExists
          serverName="aliyun"
          reconnecting={false}
          onReconnect={onReconnect}
        />,
      );
    });

    const card = holder.querySelector('[data-testid="server-connection-popover"]') as HTMLElement;
    expect(card).not.toBeNull();
    expect(card.className).toContain("right-3");
    expect(card.textContent).toContain("aliyun 未连接");

    const reconnectBtn = [...card.querySelectorAll("button")].find((btn) =>
      btn.textContent?.includes("重新连接"),
    ) as HTMLButtonElement;
    expect(reconnectBtn).toBeTruthy();
    expect(reconnectBtn.disabled).toBe(false);
    await act(async () => reconnectBtn.click());
    expect(onReconnect).toHaveBeenCalledTimes(1);

    expect([...card.querySelectorAll("button")]).toEqual([reconnectBtn]);

    await act(async () => root.unmount());
  });

  it("新任务欢迎页的提示和成功回执居中，已有对话保持右上角", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const props = { serverExists: true, reconnecting: false, onReconnect: () => undefined };
    await act(async () => root.render(<ServerConnectionPopover {...props} disconnected centered />));
    expect(holder.querySelector('[data-testid="server-connection-popover"]')?.className).toContain("left-1/2");
    await act(async () => root.render(<ServerConnectionPopover {...props} disconnected={false} reconnectedName="aliyun" centered />));
    expect(holder.querySelector('[data-testid="server-connection-popover"]')?.className).toContain("left-1/2");
    await act(async () => root.render(<ServerConnectionPopover {...props} disconnected />));
    expect(holder.querySelector('[data-testid="server-connection-popover"]')?.className).toContain("right-3");
    await act(async () => root.unmount());
  });

  it("重连中展示加载态并禁用按钮，失败后显示原因与重试，成功后给短暂回执", async () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);

    // 1. 连接中
    await act(async () => {
      root.render(
        <ServerConnectionPopover
          disconnected
          serverExists
          serverName="aliyun"
          reconnecting
          onReconnect={() => undefined}
        />,
      );
    });
    const loadingCard = holder.querySelector('[data-testid="server-connection-popover"]')!;
    expect(loadingCard.getAttribute("data-state")).toBe("reconnecting");
    expect(loadingCard.textContent).toContain("正在重新连接 aliyun…");
    const loadingBtn = loadingCard.querySelector("button") as HTMLButtonElement;
    expect(loadingBtn.disabled).toBe(true);
    expect(loadingBtn.getAttribute("aria-busy")).toBe("true");
    expect(loadingCard.querySelector(".animate-spin")).not.toBeNull();

    // 2. 重连失败
    await act(async () => {
      root.render(
        <ServerConnectionPopover
          disconnected
          serverExists
          serverName="aliyun"
          reconnecting={false}
          reconnectError="连接超时 (tcp)"
          onReconnect={() => undefined}
        />,
      );
    });
    const errorCard = holder.querySelector('[data-testid="server-connection-popover"]')!;
    expect(errorCard.getAttribute("data-state")).toBe("error");
    expect(errorCard.textContent).toContain("连接超时 (tcp)");
    expect(errorCard.textContent).toContain("重试连接");
    expect([...errorCard.querySelectorAll("button")].map((button) => button.textContent?.trim()))
      .toEqual(["重试连接"]);

    // 3. 重连成功短暂回执
    await act(async () => {
      root.render(
        <ServerConnectionPopover
          disconnected={false}
          reconnectedName="aliyun"
          serverExists
          serverName="aliyun"
          reconnecting={false}
          onReconnect={() => undefined}
        />,
      );
    });
    const okCard = holder.querySelector('[data-testid="server-connection-popover"]')!;
    expect(okCard.getAttribute("data-state")).toBe("reconnected");
    expect(okCard.textContent).toContain("已重新连接到 aliyun");

    await act(async () => root.render(
      <ServerConnectionPopover disconnected={false} serverExists reconnecting={false} onReconnect={() => undefined} />,
    ));
    expect(holder.querySelector('[data-testid="server-connection-popover"]')).toBeNull();

    await act(async () => root.unmount());
  });
});

describe("新建任务页按钮样式与取消交互", () => {
  const prevLang = i18n.language;
  const prevServers = useDomainStore.getState().servers;

  beforeEach(async () => {
    document.body.innerHTML = "";
    await i18n.changeLanguage("zh-CN");
    useDomainStore.setState({
      servers: [
        {
          ...emptyServer(),
          id: "srv-1",
          name: "Ali-test",
          host: "117.72.118.165",
          port: 22,
          username: "root",
        },
      ],
    });
  });

  afterEach(async () => {
    document.body.innerHTML = "";
    useDomainStore.setState({ servers: prevServers });
    await i18n.changeLanguage(prevLang);
  });

  it("主按钮使用统一中性色样式，并提供取消按钮与 Esc 取消", async () => {
    const onEntered = vi.fn();
    const onCancel = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(<NewTaskPage currentServerId="srv-1" onEntered={onEntered} onCancel={onCancel} />);
    });

    const buttons = [...holder.querySelectorAll("button")];
    const createBtn = buttons.find((btn) => btn.textContent?.trim() === "新建任务") as HTMLButtonElement;
    expect(createBtn).toBeTruthy();
    // 与应用其他操作按钮保持一致（secondary: 中性灰），不再使用蓝色主色。
    expect(createBtn.className).toContain("bg-fg/[0.06]");
    expect(createBtn.className).not.toContain("bg-accent");

    const cancelButtons = buttons.filter((btn) => btn.textContent?.trim() === "取消");
    expect(cancelButtons.length).toBeGreaterThanOrEqual(1);
    await act(async () => cancelButtons[cancelButtons.length - 1].click());
    expect(onCancel).toHaveBeenCalledTimes(1);

    await act(async () => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    });
    expect(onCancel).toHaveBeenCalledTimes(2);

    await act(async () => root.unmount());
  });
});
