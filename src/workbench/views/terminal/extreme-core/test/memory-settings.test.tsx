import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import type { ExtremeMemory } from "@/api/types/extreme";
import { DEFAULT_EXTREME_SETTINGS, useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { MemorySettings } from "../view/MemorySettings";

describe("记忆页", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    useExtremeSettingsStore.setState({ ...DEFAULT_EXTREME_SETTINGS });
    document.body.innerHTML = "";
  });

  it("shows a title and exposes details and actions when expanded", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const list = vi.spyOn(opsApi, "extremeMemoryList").mockResolvedValue([{
      id: "m1", scope: "global", serverId: null, workspaceId: null,
      title: "部署偏好", content: "上线前先检查并备份", source: "user", updatedAt: 1000,
    }]);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => { root.render(<MemorySettings />); });
      const activeNav = holder.querySelector<HTMLButtonElement>('.settings-nav-item[aria-current="page"]');
      expect(activeNav?.textContent).toContain("已保存的记忆");
      const details = holder.querySelector("details");
      expect(details?.querySelector("summary")?.textContent).toContain("部署偏好");
      expect(details?.open).toBe(false);
      await act(async () => { details!.open = true; });
      expect(details?.textContent).toContain("上线前先检查并备份");
      expect(details?.querySelectorAll("button").length).toBe(2);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
      list.mockRestore();
    }
  });

  it("自动经验标注服务器和过期状态，只允许删除，不能误转为全局", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.spyOn(opsApi, "extremeMemoryList").mockResolvedValue([{
      id: "recovery:sample", scope: "server", serverId: "srv-1", workspaceId: null,
      content: "docker-compose ps → docker compose ps", source: "observed:recovery-v1", updatedAt: 1,
    }]);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<MemorySettings />));
      const details = holder.querySelector("details")!;
      expect(details.textContent).toContain("操作经验");
      expect(details.textContent).toContain("仅限服务器 srv-1");
      expect(details.textContent).toContain("已过期，不再引用");
      expect(details.textContent).not.toContain("编辑");
      expect(details.textContent).toContain("删除");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("支持添加、编辑、删除记忆，且关闭记忆开关后仍可管理已有条目", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    let stored: ExtremeMemory[] = [
      {
        id: "m1",
        scope: "global",
        serverId: null,
        workspaceId: null,
        title: "部署偏好",
        content: "上线前先检查并备份",
        source: "user",
        updatedAt: 1000,
      },
    ];
    vi.spyOn(opsApi, "extremeMemoryList").mockImplementation(async () => [...stored]);
    const save = vi.spyOn(opsApi, "extremeMemorySave").mockImplementation(async (entry) => {
      stored = [entry, ...stored.filter((item) => item.id !== entry.id)];
    });
    const remove = vi.spyOn(opsApi, "extremeMemoryDelete").mockImplementation(async (id) => {
      stored = stored.filter((item) => item.id !== id);
    });

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const setValue = (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
      const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value);
      el.dispatchEvent(new Event("input", { bubbles: true }));
    };

    try {
      await act(async () => { root.render(<MemorySettings />); });

      // 切到记忆设置关闭开关，再回到已保存的记忆仍可管理
      const settingsNav = Array.from(holder.querySelectorAll<HTMLButtonElement>(".settings-nav-item")).find(
        (item) => item.textContent?.includes("记忆设置"),
      )!;
      await act(async () => settingsNav.click());
      const learning = holder.querySelector<HTMLInputElement>('[aria-label="操作自动纠错"]')!;
      expect(learning.getAttribute("aria-checked")).toBe("true");
      await act(async () => learning.click());
      expect(useExtremeSettingsStore.getState().recoveryMemoryEnabled).toBe(false);
      await act(async () => learning.click());
      const toggle = holder.querySelector<HTMLButtonElement>('[role="switch"]')!;
      await act(async () => toggle.click());
      expect(useExtremeSettingsStore.getState().memoryEnabled).toBe(false);
      expect(learning.getAttribute("aria-checked")).toBe("false");

      const savedNav = Array.from(holder.querySelectorAll<HTMLButtonElement>(".settings-nav-item")).find(
        (item) => item.textContent?.includes("已保存的记忆"),
      )!;
      await act(async () => savedNav.click());
      expect(holder.textContent).toContain("部署偏好");

      // 点右上角添加记忆并保存
      const addBtn = holder.querySelector<HTMLButtonElement>('[data-testid="memory-add-button"]')!;
      await act(async () => addBtn.click());
      const titleInput = document.querySelector<HTMLInputElement>('input[aria-label="记忆标题"]')!;
      const textarea = document.querySelector<HTMLTextAreaElement>("textarea")!;
      await act(async () => {
        setValue(titleInput, "回滚规则");
        setValue(textarea, "异常时先回滚配置");
      });
      const submitBtn = Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(
        (button) => button.textContent?.trim() === "添加记忆" && !button.dataset.testid,
      )!;
      await act(async () => submitBtn.click());
      expect(save).toHaveBeenCalledTimes(1);
      expect(holder.textContent).toContain("回滚规则");

      // 展开后编辑再删除一条记忆
      const details = holder.querySelector("details")!;
      await act(async () => { details.open = true; });
      const editBtn = Array.from(details.querySelectorAll<HTMLButtonElement>("button")).find(
        (button) => button.textContent?.trim() === "编辑",
      )!;
      await act(async () => editBtn.click());
      const editTextarea = document.querySelector<HTMLTextAreaElement>("textarea")!;
      await act(async () => setValue(editTextarea, "异常时先回滚并通知"));
      const saveEditBtn = Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(
        (button) => button.textContent?.trim() === "保存修改",
      )!;
      await act(async () => saveEditBtn.click());
      expect(save).toHaveBeenCalledTimes(2);
      expect(holder.textContent).toContain("异常时先回滚并通知");

      const deleteBtn = Array.from(holder.querySelector("details")!.querySelectorAll<HTMLButtonElement>("button")).find(
        (button) => button.textContent?.trim() === "删除",
      )!;
      await act(async () => deleteBtn.click());
      const dialog = Array.from(document.querySelectorAll('[role="dialog"]')).find((el) =>
        el.textContent?.includes("删除长期记忆？"),
      )!;
      const dialogButtons = Array.from(dialog.querySelectorAll<HTMLButtonElement>("button"));
      const confirmBtn = dialogButtons[dialogButtons.length - 1]!;
      await act(async () => confirmBtn.click());
      expect(remove).toHaveBeenCalledTimes(1);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
