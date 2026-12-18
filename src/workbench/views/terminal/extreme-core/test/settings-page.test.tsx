import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";

const dialogMocks = vi.hoisted(() => ({
  save: vi.fn(),
  open: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: dialogMocks.save,
  open: dialogMocks.open,
}));
import { opsApi } from "@/api/ops-api";
import {
  DEFAULT_EXTREME_SETTINGS,
  useExtremeSettingsStore,
} from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useSettingsNavigation } from "@/workbench/settings-navigation";
import { ExtremeSettingsPage } from "../view/ExtremeSettingsPage";

describe("超能设置页", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    useExtremeSettingsStore.setState({ ...DEFAULT_EXTREME_SETTINGS });
    useSettingsNavigation.setState({ extremeCategory: "models" });
    useExtremeStore.getState().exit();
    document.body.innerHTML = "";
  });

  it("浅色外观可即时切换，并保存为超能设置", async () => {
    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([]);
    useSettingsNavigation.setState({ extremeCategory: "appearance" });
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<ExtremeSettingsPage onManagePermissions={() => undefined} onManageMcp={() => undefined} />));
      const group = holder.querySelector(".extreme-appearance-cards")!;
      const radios = Array.from(group.querySelectorAll<HTMLInputElement>('input[type="radio"]'));
      expect(radios.map((radio) => radio.labels?.[0]?.textContent?.trim())).toEqual(["默认", "护眼", "渐变"]);
      expect(radios.filter((radio) => radio.checked).map((radio) => radio.value)).toEqual(["default"]);

      for (const appearance of ["eye-comfort", "gradient"]) {
        const radio = radios.find((item) => item.value === appearance)!;
        await act(async () => radio.click());
        expect(radios.filter((item) => item.checked)).toEqual([radio]);
        expect(useExtremeSettingsStore.getState().appearance).toBe(appearance);
        const saved = JSON.parse(localStorage.getItem("bls-ops.extreme-settings.v1") ?? "{}");
        expect(saved.appearance).toBe(appearance);
      }
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("导入无服务器配置的备份时必须逐条选择服务器", async () => {
    const previousServers = useDomainStore.getState().servers;
    useDomainStore.setState({ servers: [{ ...emptyServer(), id: "server-b", name: "B", host: "b.example", username: "root" }] });
    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([]);
    vi.spyOn(opsApi, "extremeChatImportPreview").mockResolvedValue({
      serverMode: "assign", servers: 0, appVersion: "1", exportedAt: 1, bytes: 100, workspaces: 1, messages: 1, tasks: 0,
      items: [{ id: "chat-a", title: "历史对话", server: "A", messages: 1, updatedAt: 1 }],
    });
    const imported = vi.spyOn(opsApi, "extremeChatImport").mockResolvedValue({ importedWorkspaces: 0, importedMessages: 0, importedTasks: 0, workspaces: [] });
    dialogMocks.open.mockResolvedValue("/tmp/manual.blschat");
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<ExtremeSettingsPage onManagePermissions={() => undefined} onManageMcp={() => undefined} />));
      const backup = [...holder.querySelectorAll<HTMLButtonElement>(".settings-navigation nav button")].find((b) => b.textContent === "恢复与备份")!;
      await act(async () => backup.click());
      await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="extreme-chat-import-btn"]')!.click());
      const confirm = document.querySelector<HTMLButtonElement>('[data-testid="extreme-chat-import-confirm"]')!;
      expect(confirm.disabled).toBe(true);
      const select = document.querySelector<HTMLSelectElement>('[aria-label="为 历史对话 选择服务器"]')!;
      await act(async () => { select.value = "server-b"; select.dispatchEvent(new Event("change", { bubbles: true })); });
      expect(confirm.disabled).toBe(false);
      const hostMatchSwitch = document.querySelector<HTMLElement>(
        '[role="switch"][aria-label="跨机按主机地址自动关联服务器"]',
      )!;
      expect(hostMatchSwitch.querySelector<HTMLInputElement>('input[type="checkbox"]')!.disabled).toBe(true);
      await act(async () => confirm.click());
      expect(imported).toHaveBeenCalledWith(
        "/tmp/manual.blschat",
        { "chat-a": "server-b" },
        {
          pinToTop: true,
          markImportedTitle: true,
          titleSuffix: "（导入）",
          matchServerByHost: false,
        },
      );
    } finally {
      await act(async () => root.unmount()); holder.remove(); useDomainStore.setState({ servers: previousServers });
    }
  });

  it("改默认上下文即时保存，并同步到跟随默认的当前会话", async () => {
    useExtremeStore.getState().enter("srv-settings", "生产", "ssh-settings", "root@10.0.0.1");
    useExtremeStore.getState().ensureWorkspace();
    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([
      {
        id: "p1",
        name: "DeepSeek",
        provider_kind: "openai_compatible",
        base_url: "https://api.deepseek.com",
        model: "deepseek-chat",
        has_api_key: true,
        enabled: true,
        is_default: true,
        allow_insecure_http: false,
        timeout_seconds: 60,
        max_output_tokens: 8192,
        context_window: 128000,
        context_budgets: [64000, 128000],
        reasoning_efforts: ["low", "high"],
        capability_known: true,
        capability_overridden: false,
        created_at: 1,
        updated_at: 1,
      },
    ]);

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <ExtremeSettingsPage
          onManagePermissions={() => undefined}
          onManageMcp={() => undefined}
        />,
      );
    });

    try {
      const navigation = holder.querySelector(".settings-navigation nav")!;
      expect(holder.querySelector('button[aria-label="返回对话"]')).toBeNull();
      const detail = holder.querySelector(".settings-detail")!;
      const pick = async (title: string) => {
        const button = [...navigation.querySelectorAll("button")]
          .find((entry) => entry.textContent === title)!;
        await act(async () => button.click());
        expect(button.getAttribute("aria-current")).toBe("page");
        expect(detail.querySelector("h1")?.textContent).toBe(title);
      };
      expect(detail.querySelector("h1")?.textContent).toBe("模型与供应商");
      await pick("对话与上下文");

      const trigger = holder.querySelector<HTMLButtonElement>(
        '[data-testid="default-context"]',
      )!;
      expect(trigger.closest("[hidden]")).toBeNull();
      await act(async () => trigger.click());
      const option = Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      ).find((node) => node.textContent?.includes("仅本条"))!;
      await act(async () => option.click());
      expect(useExtremeSettingsStore.getState().defaultContext).toBe("only");
      expect(useExtremeStore.getState().chatPrefs.context).toBe("only");

      const shortcutTrigger = holder.querySelector<HTMLButtonElement>(
        '[data-testid="send-shortcut"]',
      )!;
      await act(async () => shortcutTrigger.click());
      const modEnterOption = Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      ).find((node) => /((Ctrl|⌘)\s*\+\s*Enter)/.test(node.textContent ?? ""))!;
      await act(async () => modEnterOption.click());
      expect(useExtremeSettingsStore.getState().sendShortcut).toBe("mod-enter");

      await pick("执行与计划");
      const childProvider = holder.querySelector<HTMLButtonElement>('[data-testid="child-provider"]')!;
      await act(async () => childProvider.click());
      const deepSeek = [...document.querySelectorAll<HTMLButtonElement>('[role="option"]')]
        .find((item) => item.textContent?.includes("deepseek-chat"))!;
      await act(async () => deepSeek.click());
      const childModel = holder.querySelector<HTMLInputElement>('[role="combobox"][aria-label="选择具体模型"]')!;
      await act(async () => childModel.click());
      await act(async () => document.querySelector<HTMLButtonElement>('[role="option"][title="deepseek-v4-pro"]')!.click());
      expect(useExtremeSettingsStore.getState()).toMatchObject({ childProviderId: "p1", childModel: "deepseek-v4-pro" });
      await act(async () => useExtremeSettingsStore.getState().update({ childProviderId: "", childModel: "" }));
      const autoReconnect = holder.querySelector<HTMLButtonElement>('[role="switch"][aria-label="自动重连"]')!;
      expect(autoReconnect.getAttribute("aria-checked")).toBe("true");
      await act(async () => autoReconnect.click());
      expect(useExtremeSettingsStore.getState().autoReconnect).toBe(false);
      await act(async () => autoReconnect.click());
      expect(useExtremeSettingsStore.getState().autoReconnect).toBe(true);
      const maxRoundsTrigger = holder.querySelector<HTMLButtonElement>(
        '[data-testid="max-rounds"]',
      )!;
      await act(async () => maxRoundsTrigger.click());
      const sixtyRounds = Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      ).find((node) => node.textContent?.includes("60 轮"))!;
      await act(async () => sixtyRounds.click());
      expect(useExtremeSettingsStore.getState().maxRounds).toBe(60);

      const approvalTimeoutTrigger = holder.querySelector<HTMLButtonElement>(
        '[data-testid="approval-timeout"]',
      )!;
      await act(async () => approvalTimeoutTrigger.click());
      const noTimeout = Array.from(
        document.querySelectorAll<HTMLButtonElement>('[role="option"]'),
      ).find((node) => node.textContent?.includes("不超时"))!;
      await act(async () => noTimeout.click());
      expect(useExtremeSettingsStore.getState().approvalTimeoutSeconds).toBe(0);

      await pick("通知");
      expect(trigger.closest("[hidden]")).not.toBeNull();
      const notify = holder.querySelector<HTMLButtonElement>(
        '[role="switch"][aria-label="后台通知"]',
      )!;
      expect(notify.closest("[hidden]")).toBeNull();
      const volume = holder.querySelector<HTMLInputElement>('input[aria-label="提示音音量"]')!;
      expect(volume.value).toBe("30");
      expect(holder.querySelector('button[aria-label="试听完成提示音"]')).toBeTruthy();
      await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="operation-sound-mode"]')!.click());
      const mute = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]'))
        .find((node) => node.textContent?.trim() === "关闭")!;
      await act(async () => mute.click());
      expect(useExtremeSettingsStore.getState().soundMode).toBe("off");
      expect(holder.querySelector('input[aria-label="提示音音量"]')).toBeNull();
      expect(useExtremeSettingsStore.getState().notifications.enabled).toBe(true);
      await act(async () => notify.click());
      expect(useExtremeSettingsStore.getState().notifications.enabled).toBe(false);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("支持导出 .blschat 压缩备份与预览后按新增导入（保留现有对话）", async () => {
    useExtremeStore.setState({ workspaces: [] });
    useExtremeStore.getState().enter("srv-1", "prod-a", "ssh-1", "root@10.0.0.1");
    const existingWsId = useExtremeStore.getState().ensureWorkspace();
    useExtremeStore.getState().pushMessage({
      id: "msg-existing",
      role: "user",
      text: "现有对话消息",
    });

    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([]);
    const syncSpy = vi.spyOn(opsApi, "extremeWorkspaceSync").mockResolvedValue(undefined);
    const exportSpy = vi.spyOn(opsApi, "extremeChatExport").mockResolvedValue({
      path: "/tmp/bls-ops-chats.blschat",
      bytes: 1280,
      uncompressedBytes: 9600,
      exportedAt: 1700000000000,
      workspaces: 1,
      messages: 1,
      tasks: 0,
    });
    const previewSpy = vi.spyOn(opsApi, "extremeChatImportPreview").mockResolvedValue({
      appVersion: "0.1.43",
      exportedAt: 1700000000000,
      bytes: 1280,
      workspaces: 1,
      messages: 2,
      tasks: 1,
      items: [
        {
          id: "old-ws-1",
          title: "排查 Nginx 502",
          server: "prod-a",
          messages: 2,
          updatedAt: 1700000001000,
        },
      ],
    });
    const importSpy = vi.spyOn(opsApi, "extremeChatImport").mockResolvedValue({
      importedWorkspaces: 1,
      importedMessages: 2,
      importedTasks: 1,
      workspaces: [
        {
          id: "ws-fresh-imported-id",
          serverId: "srv-1",
          server: "prod-a",
          host: "10.0.0.1",
          serverKey: '["prod-a","10.0.0.1"]',
          sessionId: "",
          folders: [],
          draft: "",
          title: "排查 Nginx 502",
          updatedAt: 1700000001000,
          messages: [
            { id: "msg-new-1", role: "user", text: "帮我看下 Nginx 502" },
            { id: "msg-new-2", role: "assistant", text: "已定位上游超时", taskId: "task-new-1" },
          ],
        },
      ],
    });
    dialogMocks.save.mockResolvedValue("/tmp/bls-ops-chats.blschat");
    dialogMocks.open.mockResolvedValue("/tmp/bls-ops-chats.blschat");

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <ExtremeSettingsPage
          onManagePermissions={() => undefined}
          onManageMcp={() => undefined}
        />,
      );
    });

    try {
      const navButtons = [...holder.querySelectorAll<HTMLButtonElement>(".settings-navigation nav button")];
      const backupTab = navButtons.find((b) => b.textContent === "恢复与备份")!;
      await act(async () => backupTab.click());

      // 1) 导出全部对话
      const exportBtn = holder.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-export-pick"]',
      )!;
      await act(async () => exportBtn.click());
      const confirmExport = document.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-export-selected"]',
      )!;
      await act(async () => confirmExport.click());
      expect(syncSpy).toHaveBeenCalled();
      expect(exportSpy).toHaveBeenCalledWith("/tmp/bls-ops-chats.blschat", [existingWsId], "included");
      expect(holder.querySelector('[data-testid="extreme-chat-archive-notice"]')?.textContent).toContain(
        "已导出 1 条对话",
      );

      // 2) 选择文件预览并确认导入
      const importBtn = holder.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-import-btn"]',
      )!;
      await act(async () => importBtn.click());
      expect(previewSpy).toHaveBeenCalledWith("/tmp/bls-ops-chats.blschat");
      const modal = document.querySelector('[data-testid="extreme-chat-import-modal"]')!;
      expect(modal).toBeTruthy();
      expect(modal.textContent).toContain("排查 Nginx 502");
      expect(modal.textContent).toContain("重新分配全新 ID");
      expect(modal.textContent).toContain("导入选项与说明");
      expect(modal.textContent).toContain("导入后置顶显示");
      expect(modal.textContent).toContain("标题追加「（导入）」标识");
      expect(modal.textContent).toContain("跨机按主机地址自动关联服务器");

      // 用户在弹窗中按需调整导入行为：关闭标题标识、开启跨机按主机地址匹配
      const titleMarkSwitch = modal.querySelector<HTMLButtonElement>(
        '[role="switch"][aria-label="标题追加「（导入）」标识"]',
      )!;
      const hostMatchSwitch = modal.querySelector<HTMLButtonElement>(
        '[role="switch"][aria-label="跨机按主机地址自动关联服务器"]',
      )!;
      expect(titleMarkSwitch.getAttribute("aria-checked")).toBe("true");
      expect(hostMatchSwitch.getAttribute("aria-checked")).toBe("false");
      await act(async () => titleMarkSwitch.click());
      await act(async () => hostMatchSwitch.click());

      const confirmBtn = document.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-import-confirm"]',
      )!;
      await act(async () => confirmBtn.click());
      expect(importSpy).toHaveBeenCalledWith("/tmp/bls-ops-chats.blschat", undefined, {
        pinToTop: true,
        markImportedTitle: false,
        titleSuffix: "（导入）",
        matchServerByHost: true,
      });

      // 现有对话保留 + 新导入对话以全新 ID 追加进列表
      const allIds = useExtremeStore.getState().workspaces.map((w) => w.id);
      expect(allIds).toContain(existingWsId);
      expect(allIds).toContain("ws-fresh-imported-id");
      expect(allIds.length).toBe(2);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("导出对话支持按对话多选，只导出勾选的那几条", async () => {
    useExtremeStore.setState({ workspaces: [], workspaceId: null });
    useExtremeStore.getState().enter("srv-1", "prod-a", "ssh-1", "root@10.0.0.1");
    const onlyId = useExtremeStore.getState().ensureWorkspace();
    useExtremeStore.getState().pushMessage({
      id: "msg-multi",
      role: "user",
      text: "只导出这一条",
    });

    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([]);
    vi.spyOn(opsApi, "extremeWorkspaceSync").mockResolvedValue(undefined);
    const exportSpy = vi.spyOn(opsApi, "extremeChatExport").mockResolvedValue({
      path: "/tmp/one.blschat",
      bytes: 10,
      uncompressedBytes: 20,
      exportedAt: 1700000000000,
      workspaces: 1,
      messages: 1,
      tasks: 0,
    });
    dialogMocks.save.mockResolvedValue("/tmp/one.blschat");

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    await act(async () => {
      root.render(
        <ExtremeSettingsPage
          onManagePermissions={() => undefined}
          onManageMcp={() => undefined}
        />,
      );
    });

    try {
      const navButtons = [
        ...holder.querySelectorAll<HTMLButtonElement>(".settings-navigation nav button"),
      ];
      const backupTab = navButtons.find((b) => b.textContent === "恢复与备份")!;
      await act(async () => backupTab.click());

      const pickButton = holder.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-export-pick"]',
      )!;
      expect(pickButton.disabled).toBe(false);
      await act(async () => pickButton.click());
      const picker = document.querySelector('[data-testid="extreme-chat-export-picker"]')!;
      expect(picker).toBeTruthy();

      const box = picker.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
      expect(box.checked).toBe(true);

      const selectedButton = document.querySelector<HTMLButtonElement>(
        '[data-testid="extreme-chat-export-selected"]',
      )!;
      expect(selectedButton.disabled).toBe(false);
      await act(async () => selectedButton.click());
      expect(exportSpy).toHaveBeenCalledWith("/tmp/one.blschat", [onlyId], "included");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("同步失败时保留选择并提示，不导出旧数据库内容", async () => {
    useExtremeStore.setState({ workspaces: [], workspaceId: null });
    useExtremeStore.getState().enter("srv-1", "prod-a", "ssh-1", "root@10.0.0.1");
    useExtremeStore.getState().ensureWorkspace();
    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([]);
    vi.spyOn(opsApi, "extremeWorkspaceSync").mockRejectedValue(new Error("disk unavailable"));
    const exportSpy = vi.spyOn(opsApi, "extremeChatExport");
    dialogMocks.save.mockResolvedValue("/tmp/backup.blschat");
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    try {
      await act(async () => root.render(<ExtremeSettingsPage onManagePermissions={() => undefined} onManageMcp={() => undefined} />));
      const backup = [...holder.querySelectorAll<HTMLButtonElement>(".settings-navigation nav button")]
        .find((button) => button.textContent === "恢复与备份")!;
      await act(async () => backup.click());
      await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="extreme-chat-export-pick"]')!.click());
      await act(async () => document.querySelector<HTMLButtonElement>('[data-testid="extreme-chat-export-selected"]')!.click());
      expect(exportSpy).not.toHaveBeenCalled();
      expect(document.querySelector('[data-testid="extreme-chat-export-picker"] [role="alert"]')?.textContent).toContain("对话同步失败");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
