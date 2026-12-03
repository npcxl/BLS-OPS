import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import {
  DEFAULT_EXTREME_SETTINGS,
  useExtremeSettingsStore,
} from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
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
      await act(async () => notify.click());
      expect(useExtremeSettingsStore.getState().notifications.enabled).toBe(false);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
