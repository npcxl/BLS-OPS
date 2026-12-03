import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { DEFAULT_BACKUP_POLICY } from "../permissions";
import { ExtremePermissionsPage } from "../view/ExtremePermissionsPage";

describe("权限页", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    useExtremePermissionsStore.setState({
      defaultMode: "ask",
      byServer: {},
      byWorkspace: {},
      protectedPaths: [],
      backup: { ...DEFAULT_BACKUP_POLICY },
      allowSudo: true,
    });
    document.body.innerHTML = "";
  });

  it("按左侧分类切换并把当前任务覆盖、跟随默认、提权与备份开关落到 store", async () => {
    vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([]);
    vi.spyOn(opsApi, "aiAgentFileChanges").mockResolvedValue([]);
    vi.spyOn(opsApi, "extremeTaskList").mockResolvedValue([]);
    useExtremePermissionsStore.setState({
      defaultMode: "ask",
      byServer: {},
      byWorkspace: {},
      protectedPaths: [],
      backup: { ...DEFAULT_BACKUP_POLICY },
      allowSudo: true,
    });
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <ExtremePermissionsPage
          workspaceId="w1"
          workspaceTitle="任务一"
          serverId="s1"
          onManageMcp={() => undefined}
          onRestoreBackup={() => undefined}
        />,
      );
    });

    const nav = (label: string) =>
      Array.from(holder.querySelectorAll<HTMLButtonElement>(".settings-nav-item")).find(
        (item) => item.textContent?.includes(label),
      )!;

    try {
      expect(nav("执行权限").getAttribute("aria-current")).toBe("page");
      expect(holder.querySelector('[role="switch"][aria-label="删除前备份"]')).toBeNull();

      const radios = Array.from(holder.querySelectorAll<HTMLButtonElement>('[role="radio"]'));
      // 前三个是全局默认，中间三个是当前服务器默认，后三个是当前任务覆盖。
      expect(radios.length).toBe(9);
      await act(async () => radios[3].click());
      expect(useExtremePermissionsStore.getState().byServer.s1).toBe("readonly");
      const followGlobal = Array.from(holder.querySelectorAll("button")).find((button) =>
        button.textContent?.includes("跟随全局"),
      );
      expect(followGlobal).toBeTruthy();
      await act(async () => followGlobal!.click());
      expect(useExtremePermissionsStore.getState().byServer.s1).toBeUndefined();

      await act(async () => radios[6].click());
      expect(useExtremePermissionsStore.getState().byWorkspace.w1).toBe("readonly");

      const follow = Array.from(holder.querySelectorAll("button")).find((button) =>
        button.textContent?.includes("跟随默认"),
      );
      expect(follow).toBeTruthy();
      await act(async () => follow!.click());
      expect(useExtremePermissionsStore.getState().byWorkspace.w1).toBeUndefined();

      const sudo = holder.querySelector<HTMLButtonElement>(
        '[role="switch"][aria-label="允许提权"]',
      )!;
      await act(async () => sudo.click());
      expect(useExtremePermissionsStore.getState().allowSudo).toBe(false);

      const pathInput = holder.querySelector<HTMLInputElement>(
        '[data-testid="protected-path-input"]',
      )!;
      const pathAdd = holder.querySelector<HTMLButtonElement>(
        '[data-testid="protected-path-add"]',
      )!;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      await act(async () => {
        setter?.call(pathInput, "/etc/nginx/");
        pathInput.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await act(async () => pathAdd.click());
      expect(useExtremePermissionsStore.getState().protectedPaths).toEqual(["/etc/nginx"]);

      // 切换到备份与恢复分类
      await act(async () => nav("备份与恢复").click());
      expect(nav("备份与恢复").getAttribute("aria-current")).toBe("page");
      expect(holder.querySelector('[role="radio"]')).toBeNull();

      const toggle = holder.querySelector<HTMLButtonElement>(
        '[role="switch"][aria-label="删除前备份"]',
      )!;
      await act(async () => toggle.click());
      expect(useExtremePermissionsStore.getState().backup.beforeDelete).toBe(false);
      expect(toggle.getAttribute("aria-checked")).toBe("false");

      // 切换到外部工具与应用范围分类
      await act(async () => nav("外部工具").click());
      expect(holder.textContent).toContain("当前会话没有可用的外部 MCP 连接");
      await act(async () => nav("应用范围").click());
      expect(holder.textContent).toContain("Agent 工具 / 写文件 / 删除 / 服务重启");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
