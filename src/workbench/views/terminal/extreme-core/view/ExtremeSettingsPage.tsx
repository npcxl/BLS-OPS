/**
 * 超能模式 → 设置。
 *
 * 三层作用域：
 * 1. 超能模式默认值（新任务继承；已有会话可「跟随默认」）；
 * 2. 模型能力（供应商 / 窗口 / 预算 / 输出 / 思考档，仍在 AiProviderSettings）；
 * 3. 当前会话覆盖（模型、上下文、输出、思考档；输入框底栏也能改）。
 *
 * 只放**已经接到执行链路**的选项；模型/连接类仍走原有保存与测试流程。
 */
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Cpu, GitLogoIcon, History, Inbox, ListTodo, Monitor, Quote } from "@/components/icons";
import { GitKeySettings } from "@/workbench/GitKeySettings";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/input";
import { Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { cn } from "@/lib/cn";
import {
  opsApi,
  toErrorMessage,
  type ExtremeChatImportPreview,
} from "@/api/ops-api";
import { isMacOS, modKeyLabel } from "@/lib/platform";
import { formatModelName } from "@/workbench/model-display";
import { useDomainStore } from "@/stores/domain-store";
import { useProviderChoices } from "../use-provider-choices";
import { ModelField } from "@/workbench/ai-models";
import { AiBrand } from "@/workbench/ai-brand";
import {
  appendImportedWorkspaces,
  effectiveModelSetting,
  flushWorkspacesToDb,
  useExtremeStore,
  type ModelSetting,
} from "@/stores/extreme-store";
import type { ExtremeWorkspace } from "../workspace-history";
import {
  APPROVAL_TIMEOUT_OPTIONS,
  COMMAND_TIMEOUT_OPTIONS,
  MAX_ROUNDS_OPTIONS,
  useExtremeSettingsStore,
  type MotionMode,
  type NewTaskPane,
  type PlanCardMode,
  type ReplyLanguage,
  type SoundMode,
  type SendShortcut,
  type SendWhileRunningMode,
  type ToolDetailMode,
} from "@/stores/extreme-settings-store";
import type { ContextMode, OutputStyle } from "../chat-context";
import {
  contextOptions,
  effectiveProvider,
  effortTiers,
  formatTokens,
  modelKey,
} from "../model-choice";
import { playCue, prepareOperationAudio } from "../operation-sound";
import { AiProviderSettings } from "@/workbench/settings-ai";
import { SettingsLayout, type SettingsNavItem } from "@/workbench/SettingsLayout";
import { useSettingsNavigation, type ExtremeSettingsCategory } from "@/workbench/settings-navigation";
import { ListGroup, Switch } from "@/workbench/settings-parts";
import { ExtremeAppearanceCards } from "./ExtremeAppearanceCards";
import {
  DEFAULT_EXTREME_CHAT_IMPORT_OPTIONS,
  ExtremeChatImportModal,
  type ExtremeChatImportOptionDraft,
} from "./ExtremeChatImportModal";

const CATEGORIES: readonly SettingsNavItem<ExtremeSettingsCategory>[] = [
  { id: "models", title: "模型与供应商", icon: Cpu },
  { id: "keys", title: "Git 密钥", icon: GitLogoIcon },
  { id: "conversation", title: "对话与上下文", icon: Quote },
  { id: "execution", title: "执行与计划", icon: ListTodo },
  { id: "notifications", title: "通知", icon: Inbox },
  { id: "backup", title: "恢复与备份", icon: History },
  { id: "appearance", title: "界面与动效", icon: Monitor },
];

function Section({
  hidden,
  description,
  children,
}: {
  hidden: boolean;
  description?: string;
  children: ReactNode;
}) {
  return (
    <div hidden={hidden} className="space-y-3">
      {description && <p className="page-form-help">{description}</p>}
      <ListGroup>{children}</ListGroup>
    </div>
  );
}

function Row({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="page-form-row flex-wrap gap-y-1.5">
      <div className="min-w-[min(100%,190px)] flex-1">
        <p className="page-form-label">{label}</p>
        {hint && <p className="page-form-help">{hint}</p>}
      </div>
      <div className="settings-control ml-auto w-[220px] max-w-full shrink-0">{children}</div>
    </div>
  );
}

function Toggle({
  label,
  description,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  description?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <div className="page-form-row">
      <div className="min-w-0 flex-1">
        <p className="page-form-label">{label}</p>
        {description && <p className="page-form-help">{description}</p>}
      </div>
      <Switch label={label} checked={checked} disabled={disabled} onChange={onChange} />
    </div>
  );
}

function SelectBox<T extends string | number>({
  value,
  options,
  onChange,
  disabled,
  testId,
}: {
  value: T;
  options: { value: T; label: string; icon?: ReactNode }[];
  onChange: (next: T) => void;
  disabled?: boolean;
  testId?: string;
}) {
  return (
    <Select
      className="w-full"
      testId={testId}
      value={String(value)}
      disabled={disabled}
      options={options.map((item) => ({
        value: String(item.value),
        label: item.label,
        icon: item.icon,
      }))}
      onChange={(raw) => {
        const found = options.find((item) => String(item.value) === raw);
        if (found) onChange(found.value);
      }}
    />
  );
}

function formatArchiveSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function ExtremeSettingsPage({
  initialForm,
  providerHint,
  onManagePermissions,
  onManageMcp,
}: {
  onManagePermissions: () => void;
  initialForm?: "model" | "export" | "import";
  providerHint?: string;
  onManageMcp: () => void;
}) {
  const { t } = useTranslation();
  const category = useSettingsNavigation((state) => state.extremeCategory);
  const setCategory = useSettingsNavigation((state) => state.setExtremeCategory);
  const settings = useExtremeSettingsStore();
  const [previewFailed, setPreviewFailed] = useState(false);
  const workspaceId = useExtremeStore((state) => state.workspaceId);
  const workspaceCount = useExtremeStore((state) => state.workspaces.length);
  const workspaces = useExtremeStore((state) => state.workspaces);
  const chatPrefs = useExtremeStore((state) => state.chatPrefs);
  const modelSettings = useExtremeStore((state) => state.modelSettings);
  const modelOverrides = useExtremeStore((state) => state.modelSettingsByWorkspace);
  const setProviderId = useExtremeStore((state) => state.setProviderId);
  const resetChatPreference = useExtremeStore((state) => state.resetChatPreference);
  const resetModelSetting = useExtremeStore((state) => state.resetModelSetting);
  const providers = useProviderChoices();
  const child = providers.find((p) => p.id === settings.childProviderId);
  const [archiveBusy, setArchiveBusy] = useState<"export" | "import" | null>(null);
  const [archiveNotice, setArchiveNotice] = useState<{
    tone: "success" | "danger";
    text: string;
  } | null>(null);
  const [pendingImport, setPendingImport] = useState<{
    path: string;
    preview: ExtremeChatImportPreview;
  } | null>(null);
  /** 会话选择在独立弹窗中完成。 */
  const [exportPickerOpen, setExportPickerOpen] = useState(initialForm === "export" && workspaceCount > 0);
  const [exportSelected, setExportSelected] = useState<string[]>(initialForm === "export" && workspaceId ? [workspaceId] : []);
  const [exportServerMode, setExportServerMode] = useState<"included" | "assign">("included");
  const [importAssignments, setImportAssignments] = useState<Record<string, string>>({});
  const [importOptions, setImportOptions] = useState<ExtremeChatImportOptionDraft>(() => ({
    ...DEFAULT_EXTREME_CHAT_IMPORT_OPTIONS,
  }));
  const servers = useDomainStore((state) => state.servers);
  const refreshServers = useDomainStore((state) => state.refreshServers);



  const defaultProvider = useMemo(
    () => effectiveProvider(providers, null),
    [providers],
  );
  const activeProvider = useMemo(
    () => effectiveProvider(providers, chatPrefs.providerId),
    [providers, chatPrefs.providerId],
  );
  const currentModel = activeProvider && activeProvider.id === chatPrefs.providerId
    ? chatPrefs.providerModel || activeProvider.model : activeProvider?.model;
  const activeKey = activeProvider
    ? modelKey(activeProvider.id, currentModel || activeProvider.model, activeProvider.model)
    : null;
  const activeSetting: ModelSetting | null = activeKey
    ? effectiveModelSetting(
        { workspaceId, modelSettings, modelSettingsByWorkspace: modelOverrides },
        activeKey,
      )
    : null;
  const hasModelOverride = Boolean(
    activeKey && workspaceId && modelOverrides[workspaceId]?.[activeKey],
  );

  const effortOptions = useMemo(
    () => [
      { value: "auto" as const, label: t("默认") },
      ...effortTiers((defaultProvider?.efforts ?? []).map(String)).map((tier) => ({
        value: tier.value,
        // 档位标签是中文常量（低 / 中 / 高）：这里必须过 t()，否则英文界面漏中文。
        label: tier.label === "MAX" ? "MAX" : t(tier.label),
      })),
    ],
    [defaultProvider, t],
  );
  const budgetOptions = useMemo(
    () => [
      { value: 0, label: t("自动") },
      ...contextOptions(defaultProvider?.budgets ?? []).map((value) => ({
        value,
        label: formatTokens(value),
      })),
    ],
    [defaultProvider, t],
  );

  // 模型能力变化后，旧默认档可能已不在菜单里：界面显示回退值，保存值由后端校验。
  const effortValue = effortOptions.some((item) => item.value === settings.defaultEffort)
    ? settings.defaultEffort
    : "auto";
  const budgetValue =
    settings.defaultBudget !== null &&
    budgetOptions.some((item) => item.value === settings.defaultBudget)
      ? settings.defaultBudget
      : 0;

  const updateDefaultContext = (context: ContextMode) => {
    settings.update({ defaultContext: context });
    // 没有显式自定义的会话跟着默认走；自定义的保持不变。
    useExtremeStore.getState().applyDefaultChatPrefs();
  };
  const updateDefaultOutput = (output: OutputStyle) => {
    settings.update({ defaultOutput: output });
    useExtremeStore.getState().applyDefaultChatPrefs();
  };

  /** 可导出的对话：最近活跃的排前面，与左栏顺序一致。 */
  const exportCandidates = useMemo(
    () => [...workspaces].sort((a, b) => b.updatedAt - a.updatedAt),
    [workspaces],
  );
  const allExportSelected =
    exportCandidates.length > 0 && exportSelected.length === exportCandidates.length;
  const workspaceLabel = useCallback(
    (workspace: ExtremeWorkspace) => {
      const custom = workspace.title?.trim();
      if (custom) return custom;
      const first = workspace.messages.find((message) => message.role === "user")?.text.trim();
      return first ? first.slice(0, 60) : t("新对话");
    },
    [t],
  );

  const handleExportChats = useCallback(
    async () => {
      if (exportSelected.length === 0) return;
      setArchiveBusy("export");
      setArchiveNotice(null);
      try {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const date = new Date().toISOString().slice(0, 10);
        const path = await save({
          defaultPath: `bls-ops-chats-${date}.blschat`,
          filters: [{ name: t("BLS-OPS 对话备份"), extensions: ["blschat"] }],
        });
        if (!path) return;
        // 先把内存中尚未防抖落库的当前会话同步进 SQLite，保证导出内容完整。
        if (!(await flushWorkspacesToDb())) {
          throw new Error(t("对话同步失败，未导出备份。请检查存储状态后重试。"));
        }
        const summary = await opsApi.extremeChatExport(path, exportSelected, exportServerMode);
        setExportPickerOpen(false);
        setArchiveNotice({
          tone: "success",
          text: t(
            "已导出 {{workspaces}} 条对话（{{messages}} 条消息、{{tasks}} 条任务，{{size}}）至 {{path}}",
            {
              workspaces: summary.workspaces,
              messages: summary.messages,
              tasks: summary.tasks,
              size: formatArchiveSize(summary.bytes),
              path: summary.path,
            },
          ),
        });
      } catch (cause) {
        setArchiveNotice({ tone: "danger", text: toErrorMessage(cause) });
      } finally {
        setArchiveBusy(null);
      }
    },
    [exportSelected, exportServerMode, t],
  );

  const handlePickImportArchive = useCallback(async () => {
    setArchiveBusy("import");
    setArchiveNotice(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        filters: [{ name: t("BLS-OPS 对话备份"), extensions: ["blschat"] }],
      });
      if (!picked || Array.isArray(picked)) return;
      const preview = await opsApi.extremeChatImportPreview(picked);
      setImportAssignments({});
      setImportOptions({ ...DEFAULT_EXTREME_CHAT_IMPORT_OPTIONS });
      setPendingImport({ path: picked, preview });
    } catch (cause) {
      setArchiveNotice({ tone: "danger", text: toErrorMessage(cause) });
    } finally {
      setArchiveBusy(null);
    }
  }, [t]);

  const requestedImport = useRef(false);
  useEffect(() => {
    if (initialForm !== "import" || requestedImport.current) return;
    requestedImport.current = true;
    void handlePickImportArchive();
  }, [initialForm, handlePickImportArchive]);

  const handleConfirmImport = useCallback(async () => {
    if (!pendingImport) return;
    setArchiveBusy("import");
    setArchiveNotice(null);
    try {
      const isAssign = pendingImport.preview.serverMode === "assign";
      const result = await opsApi.extremeChatImport(
        pendingImport.path,
        isAssign ? importAssignments : undefined,
        {
          pinToTop: importOptions.pinToTop,
          markImportedTitle: importOptions.markImportedTitle,
          titleSuffix: t("（导入）"),
          matchServerByHost: isAssign ? false : importOptions.matchServerByHost,
        },
      );
      const imported = Array.isArray(result.workspaces)
        ? (result.workspaces as unknown as ExtremeWorkspace[])
        : [];
      appendImportedWorkspaces(imported);
      let refreshFailed = false;
      if (pendingImport.preview.serverMode === "included") {
        try { await refreshServers(); } catch { refreshFailed = true; }
      }
      setPendingImport(null);
      setArchiveNotice({
        tone: "success",
        text: t(
          "已导入 {{workspaces}} 条对话（{{messages}} 条消息、{{tasks}} 条任务），已重新分配全新 ID 并保留现有记录。",
          {
            workspaces: result.importedWorkspaces,
            messages: result.importedMessages,
            tasks: result.importedTasks,
          },
        ) + (refreshFailed ? ` ${t("服务器列表刷新失败，请重新打开应用后查看。")}` : ""),
      });
    } catch (cause) {
      setArchiveNotice({ tone: "danger", text: toErrorMessage(cause) });
    } finally {
      setArchiveBusy(null);
    }
  }, [pendingImport, importAssignments, importOptions, refreshServers, t]);

  return (
    <SettingsLayout
      heading={t("设置")}
      items={CATEGORIES.map((item) => ({ ...item, title: t(item.title) }))}
      category={category}
      onCategoryChange={setCategory}
    >
      <div className="flex flex-col gap-3">
        <div hidden={category !== "models"}>
          <AiProviderSettings initialCreate={initialForm === "model"} providerHint={providerHint} />
        </div>
        {category === "keys" && <GitKeySettings />}

        <Section
          hidden={category !== "conversation"}
          description={t("默认值用于新任务；当前会话可在输入框底栏覆盖，下面会显示实际生效值。")}
        >
          <Row
            label={t("默认上下文范围")}
            hint={t("当前会话带上本对话历史、工具结果与附件；仅本条不带历史；自选带勾选材料。启用时，全局记忆独立生效。")}
          >
            <SelectBox
              testId="default-context"
              value={settings.defaultContext}
              options={[
                { value: "session", label: t("当前会话") },
                { value: "only", label: t("仅本条") },
                { value: "picked", label: t("发送前自选") },
              ]}
              onChange={updateDefaultContext}
            />
          </Row>
          <Row
            label={t("默认回复详略")}
            hint={t("只影响回答的写法；命令、路径、日志与错误原文保持可复制。")}
          >
            <SelectBox
              testId="default-output"
              value={settings.defaultOutput}
              options={[
                { value: "auto", label: t("自动") },
                { value: "brief", label: t("简洁结论") },
                { value: "detailed", label: t("详细说明") },
                { value: "structured", label: t("结构化结果") },
              ]}
              onChange={updateDefaultOutput}
            />
          </Row>
          <Row
            label={t("默认回复语言")}
            hint={t("跟随输入使用界面语言；固定语言会覆盖界面语言，仅影响回答正文。")}
          >
            <SelectBox
              testId="default-language"
              value={settings.replyLanguage}
              options={[
                { value: "auto", label: t("跟随输入") },
                { value: "zh", label: t("中文") },
                { value: "en", label: t("英文") },
              ]}
              onChange={(value: ReplyLanguage) => settings.update({ replyLanguage: value })}
            />
          </Row>
          <Row
            label={t("默认思考强度")}
            hint={t("新任务继承；AI 根据任务复杂度决定是否制定计划。切换模型时按模型实际支持的档位校验。")}
          >
            <SelectBox
              testId="default-effort"
              value={effortValue}
              options={effortOptions}
              onChange={(value) => settings.update({ defaultEffort: value })}
            />
          </Row>
          <Row
            label={t("发送快捷键")}
            hint={t("适合多行贴日志或命令时改成 {{mod}} + Enter 发送，普通 Enter 换行。", {
              mod: modKeyLabel(),
            })}
          >
            <SelectBox
              testId="send-shortcut"
              value={settings.sendShortcut}
              options={[
                { value: "enter", label: t("Enter 发送") },
                { value: "mod-enter", label: t("{{mod}} + Enter 发送", { mod: modKeyLabel() }) },
              ]}
              onChange={(value: SendShortcut) => settings.update({ sendShortcut: value })}
            />
          </Row>
          <Row
            label={t("默认上下文预算")}
            hint={t("只影响本轮带入多少内容；模型窗口与最大输出仍由后端按模型能力校验。")}
          >
            <SelectBox
              testId="default-budget"
              value={budgetValue}
              options={budgetOptions}
              onChange={(value) => settings.update({ defaultBudget: value === 0 ? null : value })}
            />
          </Row>

          <div className="mt-1 space-y-1 rounded-lg bg-content/80 px-3 py-2">
            <div className="flex items-center gap-2">
              <p className="text-11 text-fg">{t("当前会话覆盖")}</p>
              <span className="text-10 text-fg-subtle">
                {workspaceId ? t("输入框底栏与此处共用") : t("当前没有打开的对话")}
              </span>
            </div>
            <div className="mt-1.5 space-y-1">
              {[
                {
                  key: "model",
                  label: t("模型"),
                  value: activeProvider
                    ? `${activeProvider.name} · ${currentModel}`
                    : t("跟随默认"),
                  custom: Boolean(chatPrefs.providerId),
                  reset: () => setProviderId(null),
                },
                {
                  key: "context",
                  label: t("上下文范围"),
                  value:
                    chatPrefs.contextCustom === false
                      ? t("跟随默认")
                      : chatPrefs.context === "session"
                        ? t("当前会话")
                        : chatPrefs.context === "only"
                          ? t("仅本条")
                          : t("发送前自选"),
                  custom: chatPrefs.contextCustom !== false,
                  reset: () => resetChatPreference("context"),
                },
                {
                  key: "output",
                  label: t("回复详略"),
                  value:
                    chatPrefs.outputCustom === false
                      ? t("跟随默认")
                      : chatPrefs.output === "brief"
                        ? t("简洁结论")
                        : chatPrefs.output === "detailed"
                          ? t("详细说明")
                          : chatPrefs.output === "structured"
                            ? t("结构化结果")
                            : t("自动"),
                  custom: chatPrefs.outputCustom !== false,
                  reset: () => resetChatPreference("output"),
                },
                {
                  key: "thinking",
                  label: t("思考 / 预算"),
                  value: activeSetting
                    ? `${activeSetting.effort === "auto" ? t("默认") : activeSetting.effort} · ${
                        activeSetting.budget ? formatTokens(activeSetting.budget) : t("自动")
                      }`
                    : t("未配置"),
                  custom: hasModelOverride,
                  reset: () => activeKey && resetModelSetting(activeKey),
                },
              ].map((item) => (
                <div key={item.key} className="flex items-center gap-2 text-11">
                  <span className="w-20 shrink-0 text-fg-subtle">{item.label}</span>
                  <span className="min-w-0 flex-1 truncate text-fg">{item.value}</span>
                  <span className="shrink-0 text-9 text-fg-subtle">
                    {item.custom ? t("自定义") : t("跟随默认")}
                  </span>
                  {item.custom && (
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={item.reset}
                      disabled={!workspaceId}
                    >
                      {t("恢复默认")}
                    </Button>
                  )}
                </div>
              ))}
            </div>
            <p className="mt-1.5 text-10 leading-4 text-fg-subtle">
              {t("点击输入框的上下文用量可查看历史、附件、工具结果与裁剪情况；当前上下文和任务累计分别统计。")}
            </p>
          </div>

        </Section>

        <Section hidden={category !== "backup"}>
          <div className="page-form-row flex-wrap gap-y-2">
            <div className="min-w-[min(100%,220px)] flex-1">
              <p className="page-form-label">{t("导出对话")}</p>
              <p className="page-form-help">
                {t(
                  "打包为带完整性校验的 .blschat 文件。对话中输入的敏感信息可能包含在备份中，请妥善保管。",
                )}
              </p>
            </div>
            <Button
              variant="secondary"
              size="xs"
              data-testid="extreme-chat-export-pick"
              disabled={archiveBusy !== null || workspaceCount === 0}
              onClick={() => {
                setArchiveNotice(null);
                setExportSelected(workspaceId && workspaces.some((item) => item.id === workspaceId) ? [workspaceId] : []);
                setExportPickerOpen(true);
              }}
            >
              {t("导出")}
            </Button>
          </div>

          <div className="page-form-row flex-wrap gap-y-2 border-t border-line/60 pt-3">
            <div className="min-w-[min(100%,220px)] flex-1">
              <p className="page-form-label">{t("导入对话")}</p>
              <p className="page-form-help">
                {t(
                  "校验 .blschat 文件并预览内容，导入时自动为所有对话与任务分配全新 ID（按新增保存，不覆盖已有记录）。",
                )}
              </p>
            </div>
            <div className="ml-auto flex shrink-0 items-center">
              <Button
                variant="secondary"
                size="xs"
                data-testid="extreme-chat-import-btn"
                disabled={archiveBusy !== null}
                onClick={() => void handlePickImportArchive()}
              >
                {archiveBusy === "import" && !pendingImport ? t("读取中…") : t("导入")}
              </Button>
            </div>
          </div>

          {archiveNotice && (
            <p
              data-testid="extreme-chat-archive-notice"
              className={cn(
                "mx-3 mb-2 rounded-[8px] px-2.5 py-1.5 text-11 leading-relaxed",
                archiveNotice.tone === "danger"
                  ? "bg-danger/10 text-danger"
                  : "bg-success/12 text-success",
              )}
            >
              {archiveNotice.text}
            </p>
          )}
        </Section>

        <Section
          hidden={category !== "execution"}
          description={t("计划卡显隐与工具详情默认展开只影响界面；权限与审批仍在「权限」页。")}
        >
          <Row
            label={t("计划卡")}
            hint={t("「生成后展开」只在第一份计划出现时展开一次；手动收起后进度更新不再抢焦点。")}
          >
            <SelectBox
              testId="plan-card-mode"
              value={settings.planCard}
              options={[
                { value: "expand", label: t("生成后展开") },
                { value: "collapsed", label: t("默认收起") },
              ]}
              onChange={(value: PlanCardMode) => settings.update({ planCard: value })}
            />
          </Row>
          <Row
            label={t("工具详情")}
            hint={t("普通命令行的默认展开状态；当前对话里手动展开优先，失败原因和待确认操作始终可见。")}
          >
            <SelectBox
              testId="tool-detail-mode"
              value={settings.toolDetails}
              options={[
                { value: "collapsed", label: t("默认折叠") },
                { value: "expanded", label: t("默认展开") },
              ]}
              onChange={(value: ToolDetailMode) => settings.update({ toolDetails: value })}
            />
          </Row>
          <Row label={t("子代理模型")} hint={t("仅用于只读子任务。目标和调查证据会发送给所选模型。")}>
            <SelectBox
              testId="child-provider"
              value={settings.childProviderId}
              options={[
                { value: "", label: t("跟随主模型") },
                ...providers.map((p) => ({ value: p.id, label: p.name + " · " + formatModelName(p.model), icon: <AiBrand baseUrl={p.baseUrl} size={22} /> })),
                ...(settings.childProviderId && !providers.some((p) => p.id === settings.childProviderId)
                  ? [{ value: settings.childProviderId, label: t("模型不可用，请重新选择") }] : []),
              ]}
              onChange={(childProviderId: string) => settings.update({ childProviderId, childModel: "" })}
            />
          </Row>
          {child && (
            <Row label={t("子代理型号")}>
              <ModelField key={child.id} id={child.id} baseUrl={child.baseUrl ?? ""}
                updatedAt={child.updatedAt} catalog={child.catalog}
                saved={child.model} value={settings.childModel || child.model}
                onChange={(childModel) => settings.update({ childModel: childModel === child.model ? "" : childModel })} />
            </Row>
          )}
          <Row
            label={t("执行中发消息")}
            hint={t("运行中直接发消息时的默认处理方式；输入框底栏仍可按次切换。")}
          >
            <SelectBox
              testId="send-while-running-default"
              value={settings.sendWhileRunning}
              options={[
                { value: "queue", label: t("排队等待完成") },
                { value: "steer", label: t("补充给当前任务") },
              ]}
              onChange={(value: SendWhileRunningMode) =>
                settings.update({ sendWhileRunning: value })
              }
            />
          </Row>
          <Toggle
            label={t("自动重连")}
            description={t("打开已有对话或连接意外中断时自动重连。网络异常最多尝试 3 次，认证失败或主动断开后停止。")}
            checked={settings.autoReconnect}
            onChange={(autoReconnect) => settings.update({ autoReconnect })}
          />
          <Row
            label={t("最大执行轮数")}
            hint={t("默认不限轮数，可随时停止。服务器对话仍有 30 分钟的单任务时限，长任务可能消耗更多 Token。")}
          >
            <SelectBox
              testId="max-rounds"
              value={settings.maxRounds}
              options={MAX_ROUNDS_OPTIONS.map((n) => ({
                value: n,
                label: n === 0 ? t("不限轮数") : t("{{n}} 轮", { n }),
              }))}
              onChange={(value: number) => settings.update({ maxRounds: value })}
            />
          </Row>
          <Row
            label={t("单条命令超时")}
            hint={t("单条远程命令的最长运行时间；构建或大文件解压可适当调长。")}
          >
            <SelectBox
              testId="command-timeout"
              value={settings.commandTimeoutSeconds}
              options={COMMAND_TIMEOUT_OPTIONS.map((sec) => ({
                value: sec,
                label: t("{{n}} 分钟", { n: Math.round(sec / 60) }),
              }))}
              onChange={(value: number) => settings.update({ commandTimeoutSeconds: value })}
            />
          </Row>
          <Row label={t("数据库慢查询提醒")}
            hint={t("数据库任务中的 SQL 超过此时间会询问是否停止，提醒最晚在超时前出现。")}>
            <SelectBox testId="database-slow" value={settings.databaseSlowSeconds}
              options={[2, 5, 10, 15, 30].map(value => ({ value, label: t("{{n}} 秒", { n: value }) }))}
              onChange={value => settings.update({ databaseSlowSeconds: value })} />
          </Row>
          <Row label={t("数据库查询超时")}
            hint={t("超时自动请求取消，取此处和连接超时设置中较短的时间。继续等待不会延长上限。")}>
            <SelectBox testId="database-timeout" value={settings.databaseTimeoutSeconds}
              options={[10, 15, 30, 60, 120, 300].map(value => ({ value, label: t("{{n}} 秒", { n: value }) }))}
              onChange={value => settings.update({ databaseTimeoutSeconds: value })} />
          </Row>
          <Toggle label={t("模型发起只读 SQL 前确认")}
            description={t("关闭后允许只读 SQL 自动执行并将结果发送给模型。写入和删除始终单独确认。")}
            checked={settings.databaseConfirmRead}
            onChange={value => settings.update({ databaseConfirmRead: value })} />
          <Row
            label={t("审批等待超时")}
            hint={t("写/危险操作挂起等待人工确认的最长时间；选「不超时」将一直等待直到你操作或取消。")}
          >
            <SelectBox
              testId="approval-timeout"
              value={settings.approvalTimeoutSeconds}
              options={APPROVAL_TIMEOUT_OPTIONS.map((sec) => ({
                value: sec,
                label: sec === 0 ? t("不超时") : t("{{n}} 分钟", { n: Math.round(sec / 60) }),
              }))}
              onChange={(value: number) => settings.update({ approvalTimeoutSeconds: value })}
            />
          </Row>
          <Row
            label={t("执行前说明")}
            hint={t("每组操作开始前保留一句简短说明；相同目的连续命令共用一次，目的改变时再补。")}
          >
            <span className="text-11 text-fg-muted">{t("始终开启")}</span>
          </Row>
          <div className="flex flex-wrap gap-2 px-3 py-2">
            <Button variant="ghost" size="sm" onClick={onManagePermissions}>
              {t("管理权限与备份")}
            </Button>
            <Button variant="ghost" size="sm" onClick={onManageMcp}>
              {t("管理 MCP 连接")}
            </Button>
          </div>
        </Section>

        <Section
          hidden={category !== "notifications"}
          description={t("前台操作提示音和后台桌面通知可分别设置。切换对话或恢复历史时不会重复提醒。")}
        >
          <Row label={t("操作提示音")} hint={t("仅在当前对话播放。重要提醒包括任务结果、等待确认和提问，连续命令不逐条响铃。")}>
            <SelectBox
              testId="operation-sound-mode"
              value={settings.soundMode}
              options={[
                { value: "all", label: t("全部操作提示音") },
                { value: "important", label: t("仅重要提醒") },
                { value: "off", label: t("关闭") },
              ]}
              onChange={(value: SoundMode) => {
                setPreviewFailed(false);
                settings.update({ soundMode: value });
              }}
            />
          </Row>
          {settings.soundMode !== "off" && (
            <>
              <Row label={t("提示音音量")} hint={t("只调整应用内提示音，不改变系统音量。")}>
                <div className="flex items-center gap-2">
                  <input type="range" className="min-w-0 flex-1 cursor-pointer accent-accent"
                    min={0} max={100} step={1} aria-label={t("提示音音量")}
                    value={settings.soundVolume} aria-valuetext={settings.soundVolume + "%"}
                    onChange={(event) => settings.update({ soundVolume: event.currentTarget.valueAsNumber })}
                  />
                  <span className="w-9 text-right text-12 tabular-nums text-fg-muted">{settings.soundVolume}%</span>
                </div>
              </Row>
              <Row label={t("试听")} hint={previewFailed ? t("当前无法播放提示音，文字提示仍然可用。") : undefined}>
                <div className="flex flex-wrap justify-end gap-1.5">
                  {([["attention", "等待确认"], ["success", "完成"], ["failed", "失败"]] as const).map(([cue, label]) => (
                    <Button key={cue} size="xs" variant="secondary" disabled={!settings.soundVolume}
                      aria-label={t("试听{{sound}}提示音", { sound: t(label) })}
                      onPointerDown={prepareOperationAudio} onKeyDown={prepareOperationAudio}
                      onClick={() => setPreviewFailed(!playCue(cue, settings.soundVolume))}
                    >
                      {t(label)}
                    </Button>
                  ))}
                </div>
              </Row>
            </>
          )}
          <Toggle
            label={t("后台通知")}
            description={t("总开关；关闭后三类通知都不发。")}
            checked={settings.notifications.enabled}
            onChange={(enabled) => settings.setNotification({ enabled })}
          />
          <Toggle
            label={t("等待确认")}
            description={
              isMacOS()
                ? t("通过 macOS 系统通知提醒，回到应用即可允许或拒绝。")
                : t("待确认通知可以直接允许或拒绝，与聊天审批卡共用同一个审批 ID。")
            }
            checked={settings.notifications.approval}
            disabled={!settings.notifications.enabled}
            onChange={(approval) => settings.setNotification({ approval })}
          />
          <Toggle
            label={t("任务完成")}
            description={t("点击通知回到对应任务。")}
            checked={settings.notifications.success}
            disabled={!settings.notifications.enabled}
            onChange={(success) => settings.setNotification({ success })}
          />
          <Toggle
            label={t("任务失败")}
            description={t("点击通知回到失败的任务与真实错误。")}
            checked={settings.notifications.failed}
            disabled={!settings.notifications.enabled}
            onChange={(failed) => settings.setNotification({ failed })}
          />
        </Section>

        <Section hidden={category !== "appearance"}>
          <ExtremeAppearanceCards
            value={settings.appearance}
            onChange={(appearance) => settings.update({ appearance })}
          />
          <Toggle
            label={t("跟随最新回复")}
            description={t("在底部时平滑跟随；向上阅读时暂停，点「回到底部」恢复。")}
            checked={settings.followLatest}
            onChange={(followLatest) => settings.update({ followLatest })}
          />
          <Row
            label={t("新任务右侧工作区")}
            hint={t("只决定新建任务的默认展开；已有会话仍保留自己的标签、宽度与展开状态。")}
          >
            <SelectBox
              testId="new-task-pane"
              value={settings.newTaskPane}
              options={[
                { value: "closed", label: t("收起") },
                { value: "open", label: t("打开") },
              ]}
              onChange={(value: NewTaskPane) => settings.update({ newTaskPane: value })}
            />
          </Row>
          <Row
            label={t("动效")}
            hint={t("跟随系统会尊重系统的减弱动效偏好；选择正常动效可在应用内恢复加载动画。")}
          >
            <SelectBox
              testId="motion-mode"
              value={settings.motion}
              options={[
                { value: "system", label: t("跟随系统") },
                { value: "normal", label: t("正常动效") },
                { value: "reduced", label: t("减弱动效") },
              ]}
              onChange={(value: MotionMode) => settings.update({ motion: value })}
            />
          </Row>
        </Section>

      </div>

      <Modal
        open={exportPickerOpen}
        title={t("选择要导出的对话")}
        description={t("选择要备份的对话。备份可能包含对话中的敏感信息，请妥善保管。")}
        size="md"
        busy={archiveBusy === "export"}
        onClose={() => setExportPickerOpen(false)}
        footer={
          <div className="flex items-center justify-end gap-2">
            <Button variant="ghost" onClick={() => setExportPickerOpen(false)} disabled={archiveBusy !== null}>
              {t("取消")}
            </Button>
            <Button variant="primary" data-testid="extreme-chat-export-selected"
              disabled={archiveBusy !== null || exportSelected.length === 0}
              onClick={() => void handleExportChats()}
            >
              {archiveBusy === "export" ? t("导出中…") : t("导出选中（{{n}}）", { n: exportSelected.length })}
            </Button>
          </div>
        }
      >
        <div data-testid="extreme-chat-export-picker">
          {archiveNotice?.tone === "danger" && (
            <p role="alert" className="mb-3 rounded-lg bg-danger/[0.08] px-3 py-2 text-12 text-danger">
              {archiveNotice.text}
            </p>
          )}
          <fieldset className="mb-3 space-y-2 rounded-xl bg-fg/[0.03] p-3">
            <legend className="text-12 font-medium text-fg">{t("服务器关联方式")}</legend>
            <label className="flex items-start gap-2 text-11 text-fg">
              <input type="radio" name="chat-server-mode" checked={exportServerMode === "included"} onChange={() => setExportServerMode("included")} />
              <span>{t("关联服务器导出：同时备份服务器和跳板机配置，导入时匹配或创建并关联；不包含密码、私钥和凭据，新建的服务器需重新配置；服务器分组不导出。")}</span>
            </label>
            <label className="flex items-start gap-2 text-11 text-fg">
              <input type="radio" name="chat-server-mode" checked={exportServerMode === "assign"} onChange={() => setExportServerMode("assign")} />
              <span>{t("不导出服务器配置：导入时为每条对话选择已有服务器。历史服务记录仅供参考，需要重新检查。")}</span>
            </label>
          </fieldset>
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="text-12 text-fg-muted">{t("已选 {{n}} / {{total}}", { n: exportSelected.length, total: exportCandidates.length })}</span>
            <Button variant="ghost" size="xs" onClick={() => setExportSelected(allExportSelected ? [] : exportCandidates.map((item) => item.id))}>
              {allExportSelected ? t("取消全选") : t("全选")}
            </Button>
          </div>
          <div className="max-h-[min(50vh,360px)] space-y-1 overflow-y-auto rounded-xl bg-fg/[0.03] p-1">
            {exportCandidates.map((workspace) => (
              <label key={workspace.id} className="flex min-h-11 cursor-pointer items-center gap-3 rounded-lg px-3 py-2 hover:bg-fg/[0.06]">
                <Checkbox checked={exportSelected.includes(workspace.id)} onChange={(event) =>
                  setExportSelected((prev) => event.target.checked ? [...prev, workspace.id] : prev.filter((id) => id !== workspace.id))} />
                <span className="min-w-0 flex-1 truncate text-13 text-fg">{workspaceLabel(workspace)}</span>
                <span className="max-w-[35%] shrink truncate text-11 text-fg-subtle">{workspace.server}</span>
              </label>
            ))}
          </div>
        </div>
      </Modal>

      <ExtremeChatImportModal
        pendingImport={pendingImport}
        busy={archiveBusy === "import"}
        errorText={archiveNotice?.tone === "danger" ? archiveNotice.text : null}
        servers={servers}
        assignments={importAssignments}
        onAssignmentsChange={setImportAssignments}
        options={importOptions}
        onOptionsChange={setImportOptions}
        formatSize={formatArchiveSize}
        onClose={() => setPendingImport(null)}
        onConfirm={() => void handleConfirmImport()}
      />
    </SettingsLayout>
  );
}
