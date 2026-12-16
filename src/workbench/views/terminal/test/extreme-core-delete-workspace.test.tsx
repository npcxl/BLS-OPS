import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { ExtremeCoreView } from "../extreme-core/ExtremeCoreView";

const win = vi.hoisted(() => ({
  close: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  scaleFactor: vi.fn(async () => 1),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => null),
  Channel: class {},
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));
vi.mock("@/components/ui/Galaxy", () => ({ default: () => null }));
vi.mock("@/components/ui/AeroShards", () => ({ default: () => null }));

it("删除最后一个任务后直接退出空任务窗口并打开新建任务页", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.getState().enter("srv-edge", "prod-edge-01", "sess-edge", "root@10.24.0.18:22");
  useExtremeStore.getState().addWorkspace([]);
  const wsId = useExtremeStore.getState().workspaceId;
  expect(wsId).toBeTruthy();

  try {
    await act(async () => root.render(<ExtremeCoreView />));

    // 点击任务行右侧「会话操作」菜单按钮
    const menuBtn = holder.querySelector<HTMLButtonElement>('button[aria-label="会话操作"]');
    expect(menuBtn).toBeTruthy();
    await act(async () => {
      menuBtn!.click();
    });

    // 点击「删除对话」
    const deleteItem = [...document.querySelectorAll("button, [role='menuitem']")].find((el) =>
      el.textContent?.includes("删除对话"),
    ) as HTMLElement | undefined;
    expect(deleteItem).toBeTruthy();
    await act(async () => {
      deleteItem!.click();
    });

    // 确认弹窗点「删除」
    const confirmBtn = [...document.querySelectorAll("button")].find(
      (el) => el.textContent?.trim() === "删除",
    );
    expect(confirmBtn).toBeTruthy();
    await act(async () => {
      confirmBtn!.click();
    });

    expect(useExtremeStore.getState().workspaceId).toBeNull();
    expect(useExtremeStore.getState().workspaces).toHaveLength(0);
    // 应该已经打开「新建任务」页，而不是停留在欢迎态空窗口
    const newTaskRegion = holder.querySelector('[role="region"][aria-label="新建任务"]');
    expect(newTaskRegion).toBeTruthy();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});
