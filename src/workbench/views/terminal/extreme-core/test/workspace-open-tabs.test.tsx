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
  onOpenPaneTab = vi.fn(),
  onOpenAddress = vi.fn(),
  onCloseTab = vi.fn(),
}: {
  view?: "split" | "expanded";
  tab?: WorkspacePane;
  tabs?: WorkspacePane[];
  onTabChange?: (next: WorkspacePane) => void;
  onOpenPaneTab?: (next: WorkspacePane) => void;
  onOpenAddress?: React.ComponentProps<typeof WorkspacePanel>["onOpenAddress"];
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
        onOpenPaneTab={onOpenPaneTab}
        onOpenAddress={onOpenAddress}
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
  it("常用入口编辑只改变本机排序，重开后继续生效并可恢复默认", async () => {
    const tab = "new:00000000-0000-4000-8000-000000000011";
    const key = "bls-ops.workspace-shortcuts.v1";
    const click = async (parent: HTMLElement, text: string) => {
      const target = Array.from(parent.querySelectorAll("button")).find(b =>
        b.textContent?.trim() === text || b.getAttribute("aria-label") === text);
      expect(target, text).toBeTruthy();
      await act(async () => target!.click());
    };
    try {
      const first = await renderPanel({ tab, tabs: [tab] });
      await click(first.holder, "自定义常用入口");
      await click(first.holder, "侧边聊天");
      await click(first.holder, "Docker 容器");
      await click(first.holder, "完成");
      expect(first.onTabChange).not.toHaveBeenCalled();
      const next = await renderPanel({ tab, tabs: [tab] });
      const names = () => Array.from(next.holder.querySelectorAll("section .grid button")).slice(0, 4).map(b => b.textContent);
      expect(names()).toEqual(["终端", "浏览器", "远程文件", "Docker 容器"]);
      await click(next.holder, "自定义常用入口");
      await click(next.holder, "恢复默认");
      await click(next.holder, "完成");
      expect(names()).toEqual(["侧边聊天", "终端", "浏览器", "远程文件"]);
      await click(next.holder, "SQL 查询");
      expect(next.onTabChange).toHaveBeenCalledWith(tab.replace("new:", "sql:"), tab);
    } finally {
      localStorage.removeItem(key);
    }
  });

  it.each(["split", "expanded"] as const)("新标签仅在提交有效地址后定位到当前会话 (%s)", async (view) => {
    const tab = "new:00000000-0000-4000-8000-000000000001";
    const open = vi.fn().mockResolvedValue(true);
    const { holder } = await renderPanel({ view, tab, tabs: ["files", tab], onOpenAddress: open });
    expect(holder.querySelectorAll('button[aria-label="新建标签页"]')).toHaveLength(1);
    const input = holder.querySelector<HTMLInputElement>('input[aria-label^="搜索工具"]')!;
    const type = async (text: string) => act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const submit = async () => act(async () => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    for (const value of ["nginx.conf", "file:///private", "javascript:void(0)", "https://user:pass@example.test"]) {
      await type(value);
      await submit();
    }
    await type("https://example.test/docs");
    expect(open).not.toHaveBeenCalled();
    await submit();
    expect(open).toHaveBeenCalledWith({ kind: "website", url: "https://example.test/docs" }, tab);
    await type("/etc/sample.conf");
    await submit();
    expect(open).toHaveBeenLastCalledWith({ kind: "directory", path: "/etc/sample.conf", sessionId: "sess-1" }, tab);
    expect(open).toHaveBeenCalledTimes(2);
  });

  it.each(["split", "expanded"] as const)("在已打开标签右侧提供唯一的服务监控入口 (%s)", async (view) => {
    const open = vi.fn();
    const { holder } = await renderPanel({ view, onOpenPaneTab: open });
    const buttons = Array.from(holder.querySelectorAll<HTMLButtonElement>('[role="toolbar"] button'));
    expect(buttons.slice(0, 3).map((node) => node.getAttribute("aria-label"))).toEqual([
      "已打开的标签", "服务监控", "远程文件",
    ]);
    expect(buttons.filter((node) => node.getAttribute("aria-label") === "服务监控")).toHaveLength(1);
    await act(async () => buttons[1].click());
    expect(open).toHaveBeenCalledWith("monitor");
  });

  it("监控已打开时直接切换，不重复添加或改变顺序", async () => {
    const open = vi.fn();
    const { holder, onTabChange } = await renderPanel({
      tab: "files", tabs: ["monitor", "files"], onOpenPaneTab: open,
    });
    const monitor = holder.querySelector<HTMLButtonElement>('[role="toolbar"] [aria-label="服务监控"]');
    await act(async () => monitor!.click());
    expect(onTabChange).toHaveBeenCalledWith("monitor");
    expect(open).not.toHaveBeenCalled();
  });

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
