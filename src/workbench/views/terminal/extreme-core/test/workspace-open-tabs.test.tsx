/**
 * @vitest-environment happy-dom
 */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { WorkspacePanel } from "../WorkspacePanel";
import type { WorkspacePane } from "@/stores/extreme-store";

const cleanups: Array<() => void> = [];

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
});

afterEach(() => {
  while (cleanups.length > 0) {
    cleanups.pop()?.();
  }
  document.body.innerHTML = "";
  vi.unstubAllGlobals();
});

async function renderPanel({
  view = "split",
  tab = "logs",
  tabs = ["logs", "files", "attachments", "terminal", "changes"],
  onTabChange = vi.fn(),
  onCloseTab = vi.fn(),
}: {
  view?: "split" | "expanded";
  tab?: WorkspacePane;
  tabs?: WorkspacePane[];
  onTabChange?: (next: WorkspacePane) => void;
  onCloseTab?: (id: WorkspacePane) => void;
} = {}) {
  const holder = document.createElement("div");
  document.body.appendChild(holder);
  const root = createRoot(holder);
  cleanups.push(() => {
    act(() => root.unmount());
    holder.remove();
  });

  await act(async () => {
    root.render(
      <WorkspacePanel
        sessionId="sess-1"
        serverName="aliyun"
        view={view}
        width={420}
        tab={tab}
        tabs={tabs}
        terminalTab="output"
        onTabChange={onTabChange}
        onOpenPaneTab={vi.fn()}
        onCloseTab={onCloseTab}
        onTerminalTabChange={vi.fn()}
        onWidthChange={vi.fn()}
        onOuterDragStart={vi.fn()}
        onDraggingChange={vi.fn()}
        onCollapse={vi.fn()}
        onExpand={vi.fn()}
        onRestore={vi.fn()}
        files={<div />}
        output={<div />}
        manual={<div />}
        logs={<div />}
        changes={<div />}
        browser={<div />}
        attachments={[]}
        selectedIds={[]}
        onSelectedChange={vi.fn()}
        onPreviewAttachment={vi.fn()}
        onRetryAttachment={vi.fn()}
        onRemoveAttachment={vi.fn()}
        onOpenRemotePath={vi.fn()}
        runLabel="空闲"
        steps={[]}
        onFocusStep={vi.fn()}
        outputCount={0}
      />,
    );
  });

  return { holder, onTabChange, onCloseTab };
}

describe("WorkspacePanel 顶栏样式与已打开标签浮窗", () => {
  it("去掉顶栏图标组左侧竖线，点击「已打开的标签」图标展示全部标签并可点击切换", async () => {
    const onTabChange = vi.fn();
    const onCloseTab = vi.fn();
    const { holder } = await renderPanel({
      view: "split",
      tab: "logs",
      tabs: ["logs", "files", "attachments", "terminal"],
      onTabChange,
      onCloseTab,
    });

    const toolbar = holder.querySelector<HTMLElement>('[role="toolbar"][aria-label="远程工作区"]');
    expect(toolbar).toBeTruthy();
    expect(toolbar!.className).not.toContain("border-l");

    const trigger = holder.querySelector<HTMLButtonElement>(
      '.extreme-core-pane-toolbar button[aria-label="已打开的标签"]',
    );
    expect(trigger).toBeTruthy();
    expect(trigger!.getAttribute("aria-expanded")).toBe("false");

    await act(async () => {
      trigger!.click();
    });

    expect(trigger!.getAttribute("aria-expanded")).toBe("true");
    const menu = document.body.querySelector<HTMLElement>('[role="menu"][aria-label="已打开的标签"]');
    expect(menu).toBeTruthy();
    expect(menu!.textContent).toContain("共 4 个标签");

    const items = Array.from(menu!.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'));
    expect(items.map((el) => el.getAttribute("data-open-tab-id"))).toEqual([
      "logs",
      "files",
      "attachments",
      "terminal",
    ]);
    expect(items[0].getAttribute("aria-checked")).toBe("true");
    expect(items[3].getAttribute("aria-checked")).toBe("false");

    // 点击目标标签直接切换并收起浮窗
    await act(async () => {
      items[3].click();
    });

    expect(onTabChange).toHaveBeenCalledTimes(1);
    expect(onTabChange).toHaveBeenCalledWith("terminal");
    expect(document.body.querySelector('[role="menu"][aria-label="已打开的标签"]')).toBeNull();
  });

  it("支持在浮窗内关闭单个标签而不误触发切换，并支持 Esc 关闭浮窗", async () => {
    const onTabChange = vi.fn();
    const onCloseTab = vi.fn();
    const { holder } = await renderPanel({
      view: "expanded",
      tab: "files",
      tabs: ["files", "logs", "changes"],
      onTabChange,
      onCloseTab,
    });

    const trigger = holder.querySelector<HTMLButtonElement>('button[aria-label="已打开的标签"]');
    expect(trigger).toBeTruthy();

    await act(async () => {
      trigger!.click();
    });

    const menu = document.body.querySelector<HTMLElement>('[role="menu"][aria-label="已打开的标签"]');
    expect(menu).toBeTruthy();

    const closeButtons = Array.from(
      menu!.querySelectorAll<HTMLButtonElement>('button[aria-label="关闭标签"]'),
    );
    expect(closeButtons).toHaveLength(3);

    await act(async () => {
      closeButtons[1].click();
    });

    expect(onCloseTab).toHaveBeenCalledWith("logs");
    expect(onTabChange).not.toHaveBeenCalled();

    // Esc 关闭浮窗
    await act(async () => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });
    expect(document.body.querySelector('[role="menu"][aria-label="已打开的标签"]')).toBeNull();
  });
});
