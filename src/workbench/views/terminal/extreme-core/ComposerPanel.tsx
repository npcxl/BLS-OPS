import { UsageSource } from "./view/UsageSource";
import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Attachment01Icon } from "@hugeicons/core-free-icons";
import { Loader2, CornerDownLeft, Lock, Settings, ShieldCheck, Unplug } from "@/components/icons";
import { cn } from "@/lib/cn";
import { altKeyLabel, modKeyLabel } from "@/lib/platform";
import { Select } from "@/components/ui/select";
import { Tooltip } from "@/components/ui/tooltip";
import type { ContextUsage } from "@/api/types/agent";
import type { ModelSetting } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import PromptBar, {
  type PromptBarCommand,
  type PromptBarModel,
  type PromptBarSendDetail,
  type PromptBarSource,
} from "@/components/ui/prompt-bar";
import { FileKindIcon } from "./FileKindIcon";
import { PERMISSION_HINT, type PermissionMode } from "./permissions";
import { PICKED_KIND_LABEL, type ContextMode, type DraftTextCard, type PickedContext } from "./chat-context";
import { OperationFeedback } from "./OperationFeedback";
import { ComposerMenu } from "./ComposerMenu";
import { AttachmentSendStatus, type AttachmentSendState } from "./AttachmentSendStatus";
import { ComposerContextCard } from "./ComposerContextCard";
import { DraftTextReference } from "./InlineMessageText";
import { ComposerMcpMenu } from "./view/ComposerMcpMenu";
import type { McpCapabilityState } from "./view/use-mcp-capabilities";
import {
  contextOptions,
  effortTiers,
  effectiveProvider,
  formatTokens,
  matchBudget,
  modelKey,
  normalizeEffortChoice,
  type EffortChoice,
  type ModelSelection,
  type ProviderChoice,
} from "./model-choice";
import { AiBrand } from "@/workbench/ai-brand";
import { ChatModelMenu } from "@/workbench/ai-models";
import { FreeBadge } from "@/workbench/free-model-catalog";
import { ConnectPreset } from "@/workbench/settings-ai";
import type { ProviderSetup } from "@/workbench/ai-provider-presets";
import { useFreeIds } from "@/stores/free-models";

export interface ComposerPanelProps {
  databasePermissions?: React.ReactNode;
  extraCommands?: PromptBarCommand[];
  extraSources?: PromptBarSource[];
  taskTools?: React.ReactNode;
  /** 草稿：唯一来源是页面，这里只读写。 */
  draft: string;
  attachmentSendState?: AttachmentSendState;
  onDismissAttachmentSend?: () => void;
  onRemoveFailedAttachment?: () => void;
  onDraftChange: (value: string) => void;
  textCards?: readonly DraftTextCard[];
  onRemoveTextCard?: (id: string) => void;
  /** 点击发送那一刻锁定模型 / 强度 / 预算，页面后续只认这份快照。 */
  onSend: (text: string, selection: ModelSelection, modeOverride?: "steer" | "queue") => void;
  /** 停止：整个聊天区**唯一**的停止入口（Prompt Bar 右下角那个键）。 */
  onCancel: () => void;
  /**
   * 现在有可停止的运行（Agent 循环 / 部署计划 / 状态待核对）。
   *
   * 发送键据此变成停止键；"能不能停"由页面统一判断，组件不再自己猜。
   */
  busy: boolean;
  /** ＋：打开右栏的「附件」标签。 */
  onOpenAttachments: () => void;
  /** /diff 或快捷入口：打开右栏「文件变更」。 */
  onOpenChangesPane?: () => void;
  /** /clear 或上下文面板快捷入口：清空当前对话上下文。 */
  onClearContext?: () => void;
  /** /new 或上下文面板快捷入口：新开对话。 */
  onNewWorkspace?: () => void;
  /** 当前对话是否有可清空内容。 */
  hasContext?: boolean;
  /** 最近一轮请求的上下文用量（Rust 裁剪后的估算）。 */
  contextUsage?: ContextUsage | null;
  /** 本任务实际带入的附件名（用量面板里的材料构成）。 */
  attachmentNames?: string[];
  /** 本任务计划步骤数（用量面板里的材料构成）。 */
  planSteps?: number;
  /** 右栏勾选、本次发送要带的附件名（输入区只负责展示与移除）。 */
  selectedAttachments: string[];
  /** 与 `selectedAttachments` 一一对应的文本预览（悬停附件胶囊时显示前 5 行）。 */
  selectedAttachmentPreviews?: string[];
  onRemoveAttachment: (name: string) => void;
  /** 按精确下标移除附件，避免同名文件无法逐个移除。 */
  onRemoveAttachmentAt?: (index: number) => void;
  /** 拦截纯文本粘贴：返回 true 表示已转为 `.txt` 附件。 */
  onPasteText?: (text: string) => boolean;
  /** 正在讨论的附件（上下文）。 */
  focusLabel: string | null;
  onClearFocus: () => void;
  /** 当前权限模式：只读 / 完全权限。 */
  permission: PermissionMode;
  onPermissionChange: (next: PermissionMode) => void;
  /** 打开权限页（当前会话设置 + 默认值 + 备份）。 */
  onManagePermissions?: () => void;
  /** 服务器是否已连接：未连接时发送禁用并说明原因，草稿仍可编辑。 */
  connected?: boolean;
  reconnectStatus?: string;
  onCancelReconnect?: () => void;
  /** 当前会话是否已绑定服务器（无服务器冷启动时引导去「选择服务器」而非「重新连接」）。 */
  hasServer?: boolean;
  /** 未连接时用户按回车尝试发送：给上层弹提示，避免静默无反应。 */
  onSendBlocked?: () => void;
  /** 上下文范围（按会话）：当前会话 / 仅本条 / 自选。 */
  contextMode: ContextMode;
  onContextModeChange: (mode: ContextMode) => void;
  /** 自选上下文里已勾选的材料。 */
  picked: PickedContext[];
  onRemovePicked: (id: string) => void;
  /** 已配置且启用的模型。 */
  providers: ProviderChoice[];
  /** 这条会话选中的模型；`null` = 默认提供方。 */
  providerId: string | null;
  providerModel?: string;
  onProviderChange: (id: string | null, model?: string) => void;
  /** 按模型记住的上下文预算与思考强度。 */
  modelSettings: Record<string, ModelSetting>;
  onModelSettingChange: (key: string, patch: Partial<ModelSetting>) => void;
  /** 是否有运行在飞：此时选的是「下一条」用的模型。 */
  running: boolean;
  /**
   * 执行中发送方式：补充给当前任务（下一步生效）/ 完成后排队。
   * 只影响"下一条消息"，不改变正在跑的这一步。
   */
  sendWhileRunning: "steer" | "queue";
  onSendWhileRunningChange: (mode: "steer" | "queue") => void;
  /** 正文最多几行（约聊天区三分之一），超出后在输入框内部滚动。 */
  maxRows: number;
  minRows: number;
  suspended?: boolean;
  /** 下栏的 MCP 能力勾选（内置技能 + 已连接 MCP）。 */
  mcp?: McpCapabilityState;
  onOpenMcpMarket?: () => void;
  onManageMcp?: () => void;
}

/**
 * 「权限」入口：收起时只显示当前权限，点开才出现三档。
 *
 * 用统一 `Select`（Prompt Bar 同款）；`tone="warning"` 保留「完全权限」的
 * 警示色 —— 这是一个一旦误设就会直接改生产文件的开关。
 */
function PermissionSelect({
  permission,
  onChange,
  onManage,
}: {
  permission: PermissionMode;
  onChange: (next: PermissionMode) => void;
  onManage: () => void;
}) {
  const { t } = useTranslation();
  /*
   * 悬停说明要跟界面语言：`PERMISSION_HINT` 是中文常量（还被测试断言），
   * 英文界面在这里给英文等价说明，不改常量本身。
   */
  const permissionHint = t(PERMISSION_HINT[permission], { defaultValue: PERMISSION_HINT[permission] });
  return (
    <Select
      variant="menu"
      className="shrink-0"
      menuMinWidth={292}
      tone={permission === "full" ? "warning" : "default"}
      ariaLabel={t("权限")}
      title={permissionHint}
      value={permission}
      onChange={(value) => {
        if (value === "manage") {
          onManage();
          return;
        }
        onChange(value as PermissionMode);
      }}
      options={[
        {
          value: "readonly",
          label: t("只读"),
          description: t("只执行查询；写入 / 删除会被拒绝，提权禁用"),
          icon: <Lock size={12} />,
        },
        {
          value: "ask",
          label: t("按需确认"),
          description: t("查询直接执行；写 / 改 / 删逐条确认"),
          icon: <ShieldCheck size={12} />,
        },
        {
          value: "full",
          label: t("完全访问"),
          description: t("写入 / 修改 / 删除直接执行；严重操作仍确认"),
          icon: <ShieldCheck size={12} />,
          tone: "warning",
        },
        {
          value: "manage",
          label: t("管理权限"),
          description: t("默认值、提权、备份与外部工具"),
          icon: <Settings size={12} />,
          separatorBefore: true,
        },
      ]}
    />
  );
}

/**
 * 「上下文」入口：范围（会话 / 仅本条 / 自选）与模型声明的上下文档位。
 *
 * 两个维度各用一个统一 `Select`；模型与思考强度仍然在 Prompt Bar 自己的
 * 菜单里（它们与输入框绑定，不在这里拆开）。
 */
function ContextSelects({
  contextMode,
  onContextModeChange,
  contextWindow,
  budget,
  budgets,
  onBudgetChange,
  running,
}: {
  contextMode: ContextMode;
  onContextModeChange: (mode: ContextMode) => void;
  contextWindow: number;
  budget: number | null;
  budgets: number[];
  onBudgetChange: (budget: number | null) => void;
  running: boolean;
}) {
  const { t } = useTranslation();
  const runningHint = running
    ? t("下一条消息生效；正在跑的任务沿用启动时的模型与设置。")
    : undefined;
  const windowHint = contextWindow > 0
    ? t("上下文窗口 {{tokens}} Token，输入预算为回复和工具调用预留空间。", { tokens: contextWindow.toLocaleString() })
    : t("服务商未返回上下文上限，使用保守的输入预算。可在高级设置中手动指定。");
  const autoLabel = contextWindow > 0 ? t("自动") + " · " + formatTokens(contextWindow) : t("自动");

  return (
    <>
      <Select
        variant="menu"
        className="shrink-0"
        menuMinWidth={248}
        ariaLabel={t("上下文范围")}
        title={runningHint ?? t("上下文范围")}
        value={contextMode}
        onChange={(value) => onContextModeChange(value as ContextMode)}
        options={[
          {
            value: "session",
            label: t("当前会话"),
            description: t("携带本对话历史、工具结果与附件"),
          },
          {
            value: "only",
            label: t("仅本条"),
            description: t("忽略历史消息，只发送本条内容"),
          },
          {
            value: "picked",
            label: t("自选"),
            description: t("仅携带你在右侧勾选的参考材料"),
          },
        ]}
      />
      {budgets.length > 0 ? (
        <Select
          variant="menu"
          className="shrink-0"
          ariaLabel={t("上下文长度")}
          menuMinWidth={254}
          title={runningHint ?? windowHint}
          value={budget === null ? "auto" : String(budget)}
          onChange={(value) => onBudgetChange(value === "auto" ? null : Number(value))}
          options={[
            { value: "auto", label: autoLabel, description: windowHint },
            ...budgets.map((value) => ({ value: String(value), label: formatTokens(value) })),
          ]}
        />
      ) : (
        <span
          className="shrink-0 px-1 text-10 text-fg-subtle"
          title={windowHint}
        >
          {autoLabel}
        </span>
      )}
    </>
  );
}

/**
 * 超能的输入区：**官方 React Bits Prompt Bar 直接作为输入框**。
 *
 * 组件自己负责正文、@ 引用、/ 命令、模型、思考强度、附件与发送/停止；
 * 项目特有的「上下文范围 / 预算 / 权限」放在输入框下方一行。
 *
 * - 颜色全部由 token 传入（`--surface-1` / `--fg` / `--surface-2` / `--ai`），
 *   亮暗主题自动跟随，不用官方那套深色默认皮肤；
 * - 附件在右栏勾选，这里只显示与移除（受控）；
 * - 选中的模型 / 强度在**发送时**落到 store，`ask` 读最新值发请求。
 */
export function ComposerPanel({
  databasePermissions, extraCommands, extraSources, taskTools,
  draft,
  attachmentSendState,
  onDismissAttachmentSend,
  onRemoveFailedAttachment,
  onDraftChange,
  onSend,
  onCancel,
  busy,
  onOpenAttachments,
  onOpenChangesPane,
  onClearContext,
  onNewWorkspace,
  hasContext = false,
  contextUsage,
  attachmentNames = [],
  planSteps = 0,
  selectedAttachments,
  selectedAttachmentPreviews,
  onRemoveAttachment,
  onRemoveAttachmentAt,
  onPasteText,
  focusLabel,
  onClearFocus,
  permission,
  onPermissionChange,
  onManagePermissions,
  connected = true,
  reconnectStatus,
  onCancelReconnect,
  hasServer = true,
  onSendBlocked,
  contextMode,
  onContextModeChange,
  picked,
  onRemovePicked,
  textCards = [],
  onRemoveTextCard,
  providers,
  providerId,
  providerModel,
  onProviderChange,
  modelSettings,
  onModelSettingChange,
  running,
  sendWhileRunning,
  onSendWhileRunningChange,
  maxRows,
  minRows,
  suspended,
  mcp,
  onOpenMcpMarket,
  onManageMcp,
}: ComposerPanelProps) {
  const { t } = useTranslation();
  const usageAnchorRef = useRef<HTMLButtonElement | null>(null);
  const [usageOpen, setUsageOpen] = useState(false);
  const sendModeAnchorRef = useRef<HTMLButtonElement | null>(null);
  const [sendModeOpen, setSendModeOpen] = useState(false);
  const provider = effectiveProvider(providers, providerId);
  const freeIds = useFreeIds(provider?.baseUrl);
  const [setup, setSetup] = useState<ProviderSetup | null>(null);
  const defaultEffortChoice = useExtremeSettingsStore((state) => state.defaultEffort);
  const defaultBudgetChoice = useExtremeSettingsStore((state) => state.defaultBudget);
  const sendShortcut = useExtremeSettingsStore((state) => state.sendShortcut);
  const modKey = modKeyLabel();
  const altKey = altKeyLabel();
  const primarySendKey = sendShortcut === "mod-enter" ? `${modKey}+Enter` : "Enter";
  const altSendKey =
    sendShortcut === "mod-enter" ? `${altKey}+${modKey}+Enter` : `${altKey}+Enter`;
  const attachmentsForceQueue = running && selectedAttachments.length > 0;
  const effectiveSendWhileRunning: "steer" | "queue" = attachmentsForceQueue
    ? "queue"
    : sendWhileRunning;
  const busySendHint = attachmentsForceQueue
    ? t("有附件，将在本轮完成后发送")
    : sendWhileRunning === "steer"
      ? t("{{primary}} 补充给当前任务 · {{alt}} 加入队列", {
          primary: primarySendKey,
          alt: altSendKey,
        })
      : t("{{primary}} 加入队列 · {{alt}} 立即补充", {
          primary: primarySendKey,
          alt: altSendKey,
        });
  const setting = provider
    ? modelSettings[modelKey(provider.id, provider.model, provider.configuredModel)] ?? {
        effort: defaultEffortChoice,
        budget: defaultBudgetChoice,
      }
    : undefined;

  const models = useMemo<PromptBarModel[]>(
    () => providers.map((item) => ({ key: item.id, name: item.model, tag: item.name })),
    [providers],
  );

  // 思考强度：模型支持的档位 + 「默认」（= 不传 reasoning_effort）。
  const effortChoices = useMemo(() => {
    const tiers = provider ? effortTiers(provider.efforts) : [];
    return [
      { value: "auto" as EffortChoice, label: t("默认") },
      ...tiers.map((tier) => ({
        value: tier.value as EffortChoice,
        label: tier.label === "MAX" ? "MAX" : t(tier.label),
      })),
    ];
  }, [provider, t]);
  /*
   * 「MAX」= 该模型实际支持的最高档（对外统一叫 MAX）。
   *
   * 旧记录存的 `high` 在只到 high 的模型上也收成 MAX —— 用户选的意图是
   * "最高"，不是某一路枚举值；planRequired 也按这个选择判定。
   */
  const activeEffort: EffortChoice = normalizeEffortChoice(
    setting?.effort ?? "auto",
    provider?.efforts ?? [],
  );
  const defaultEffort = effortChoices.find((choice) => choice.value === activeEffort)?.label ?? "";

  const budgets = provider ? contextOptions(provider.budgets) : [];
  const budget = setting?.budget ? matchBudget(setting.budget, budgets) : null;
  const usage = contextUsage && contextUsage.budget > 0 ? contextUsage : null;
  // 支持滚动压缩的任务按当前请求占用显示。旧快照保留其原始口径。
  const compaction = usage?.compaction;
  const taskTokens = usage ? usage.report.beforeTokens : 0;
  const sentTokens = usage ? usage.report.afterTokens : 0;
  const trimmed = Boolean(
    usage &&
      (sentTokens < taskTokens ||
        usage.report.slimmed > 0 ||
        usage.report.folded > 0 ||
        usage.report.droppedUnits > 0),
  );
  const usagePercent = usage ? ((compaction ? sentTokens : taskTokens) / usage.budget) * 100 : 0;
  const usageTone = !usage
    ? undefined
    : usagePercent >= 92
      ? "rgb(var(--danger))"
      : usagePercent >= 75 || (trimmed && !compaction)
        ? "rgb(var(--warning))"
        : undefined;
  const breakdownTotal = usage
    ? Math.max(1, usage.breakdown.system + usage.breakdown.history + usage.breakdown.tools)
    : 1;
  const systemShare = usage ? Math.round((usage.breakdown.system / breakdownTotal) * 100) : 0;
  const historyShare = usage ? Math.round((usage.breakdown.history / breakdownTotal) * 100) : 0;
  const toolsShare = usage ? Math.max(0, 100 - systemShare - historyShare) : 0;
  const usageSummary = usage
    ? compaction
      ? t("当前上下文约 {{used}} / {{budget}} Token（{{percent}}%）", {
          used: sentTokens.toLocaleString(), budget: usage.budget.toLocaleString(), percent: usagePercent.toFixed(1),
        })
      : trimmed
      ? t("任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）；本轮实际发送 {{sent}}", {
          used: taskTokens.toLocaleString(),
          budget: usage.budget.toLocaleString(),
          percent: usagePercent.toFixed(1),
          sent: sentTokens.toLocaleString(),
        })
      : t("任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）", {
          used: taskTokens.toLocaleString(),
          budget: usage.budget.toLocaleString(),
          percent: usagePercent.toFixed(1),
        })
    : t(running ? "正在计算上下文用量…" : "暂无上下文用量");

  const sources = useMemo<PromptBarSource[]>(
    () => databasePermissions ? extraSources ?? [] : [
      {
        key: "attachments",
        name: t("附件"),
        description: t("在右栏「附件」里勾选文件"),
        icon: Attachment01Icon,
        attach: true,
      },
      ...(extraSources ?? []),
    ],
    [t, databasePermissions, extraSources],
  );

  const commands = useMemo<PromptBarCommand[]>(
    () => [
      ...(extraCommands ?? []),
      ...(databasePermissions ? [] : [
      { key: "inspect", name: t("巡检这台服务器，给出结论"), description: t("CPU、内存、磁盘与关键服务") },
      { key: "logs", name: t("排查最近的错误日志"), description: t("定位报错并说明原因") },
      { key: "deploy", name: t("生成更新部署计划"), description: t("只生成计划，不执行") },
      ]),
      ...(onOpenChangesPane
        ? [
            {
              key: "diff",
              name: t("查看文件变更"),
              description: t("打开右侧文件变更与 Diff 面板"),
              action: onOpenChangesPane,
            },
          ]
        : []),
      ...(onManagePermissions
        ? [
            {
              key: "permissions",
              name: t("管理权限"),
              description: t("调整只读 / 确认 / 完全访问与备份策略"),
              action: onManagePermissions,
            },
          ]
        : []),
      ...(onManageMcp
        ? [
            {
              key: "mcp",
              name: t("管理 MCP 连接"),
              description: t("配置技能与外部工具"),
              action: onManageMcp,
            },
          ]
        : []),
      ...(onClearContext && hasContext && !busy
        ? [
            {
              key: "clear",
              name: t("清空对话"),
              description: t("清空当前会话消息，重新开始上下文"),
              action: onClearContext,
            },
          ]
        : []),
      ...(onNewWorkspace && !busy
        ? [
            {
              key: "new",
              name: t("新建任务"),
              description: t("开启一条全新上下文的对话"),
              action: onNewWorkspace,
            },
          ]
        : []),
    ],
    [t, databasePermissions, extraCommands, onOpenChangesPane, onManagePermissions, onManageMcp, onClearContext, onNewWorkspace, hasContext, busy],
  );

  /**
   * 发送：**只把当前受控值锁成快照**，不再把组件内部状态写回 store。
   *
   * 模型 / 强度 / 预算在菜单里选中时已经写进当前 workspace 的设置；点击发送
   * 后页面拿这份快照发请求，之后等终端输出、附件或切对话都不会改它。
   */
  const buildSelection = (): ModelSelection => ({
    providerId: provider?.id ?? providerId,
    model: provider?.model ?? providerModel ?? "",
    effort: activeEffort,
    contextBudget: budget,
  });

  const waitingForUpload = attachmentSendState?.phase === "uploading";
  const hasAdditionalContent = textCards.length > 0 || picked.length > 0 || selectedAttachments.length > 0;
  const handleSend = (text: string) => {
    // 未连接时不受理（按钮已禁用，这里是回车等路径的最后防线）。
    if (!connected || waitingForUpload) return;
    onSend(text, buildSelection(), attachmentsForceQueue ? "queue" : undefined);
  };

  const handleAltSend = (text: string, _detail: PromptBarSendDetail) => {
    if (!connected || waitingForUpload) return;
    if (attachmentsForceQueue) {
      onSend(text, buildSelection(), "queue");
      return;
    }
    const alt: "steer" | "queue" = sendWhileRunning === "steer" ? "queue" : "steer";
    onSend(text, buildSelection(), alt);
  };

  const emptyPickedWarning =
    contextMode === "picked" && picked.length === 0 && selectedAttachments.length === 0;
  const hasSendableContent =
    draft.trim().length > 0 || textCards.length > 0 || picked.length > 0 || selectedAttachments.length > 0;

  return (
    <div className="extreme-core-composer-wrap shrink-0">
      {setup && <ConnectPreset item={setup} onConnected={onProviderChange} onClose={() => setSetup(null)} />}
      {/* `data-extreme-composer`：编辑 / 引用后页面靠它把光标送回输入框末尾。 */}
      {/* 与正文同一把尺子：不封顶，随容器铺满（两侧留白由 `extreme-core-composer` 的内边距控制）。 */}
      <div data-extreme-composer className="extreme-core-composer mx-auto w-full">
        {/* 材料在任何范围下都会发出去，所以在任何范围下都要显示（发送前能看到）。 */}
        {(focusLabel || picked.length > 0) && (
          <div className="extreme-context-cards">
            {focusLabel && (
              <ComposerContextCard label={t("正在讨论")} text={focusLabel} removeLabel={t("取消关注")} onRemove={onClearFocus} />
            )}
            {picked.map((item) => (
              <ComposerContextCard
                key={item.id}
                kind={item.kind}
                label={`${t(PICKED_KIND_LABEL[item.kind])} · ${item.label}`}
                text={item.detail}
                removeLabel={t("移除 {{name}}", { name: item.label })}
                onRemove={() => onRemovePicked(item.id)}
              />
            ))}
          </div>
        )}

        {attachmentSendState && onDismissAttachmentSend && (
          <AttachmentSendStatus
            state={attachmentSendState}
            onOpenAttachments={onOpenAttachments}
            onRetry={attachmentSendState.phase === "failed" && connected && (draft.trim() || hasAdditionalContent)
              ? () => handleSend(draft)
              : undefined}
            onRemove={onRemoveFailedAttachment}
            onDismiss={onDismissAttachmentSend}
          />
        )}
        {!connected && !hasServer && hasSendableContent && (
          <div
            role="status"
            aria-live="polite"
            data-testid="composer-no-server-notice"
            className="flex items-center justify-between gap-2 rounded-lg border border-warning/35 bg-warning/10 px-3 py-1.5 text-11 text-warning"
          >
            <span className="flex min-w-0 flex-1 items-center gap-1.5">
              <Unplug size={12} className="shrink-0" aria-hidden="true" />
              <span className="truncate">
                {t("未连接服务器，请先选择或添加一台服务器后再发送")}
              </span>
            </span>
            {onNewWorkspace && (
              <button
                type="button"
                className="shrink-0 rounded px-2 py-0.5 font-medium text-warning transition-colors hover:bg-warning/15"
                onClick={onNewWorkspace}
              >
                {t("选择服务器")}
              </button>
            )}
          </div>
        )}
        {reconnectStatus && (
          <div className="mb-1 flex items-center gap-2 rounded-xl border border-accent/15 bg-accent/[0.06] px-3 py-2 text-12 text-accent">
            <Loader2 size={14} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true"/>
            <span role="status" className="min-w-0 flex-1 break-words">{reconnectStatus}</span>
            {busy && <button type="button" className="shrink-0 rounded-md px-2 py-1 text-11 text-fg-muted hover:bg-fg/5" onClick={onCancel}>{t("停止任务")}</button>}
            {onCancelReconnect && <button type="button" className="shrink-0 rounded-md border border-accent/20 px-2 py-1 text-11 hover:bg-accent/10" onClick={onCancelReconnect}>
              {t("取消重连")}
            </button>}
          </div>
        )}
        <fieldset disabled={Boolean(reconnectStatus)} inert={Boolean(reconnectStatus)}
          className="m-0 min-w-0 border-0 p-0 disabled:opacity-60">
        <PromptBar
          editorPrefix={textCards.length > 0 && (
            <div className="extreme-draft-text-list min-w-0 space-y-1">
              {textCards.map((card) => <DraftTextReference key={card.id} card={card} onRemove={() => onRemoveTextCard?.(card.id)} />)}
            </div>
          )}
          className="extreme-core-prompt-bar"
          value={draft}
          canSendWithoutText={hasAdditionalContent}
          onChange={reconnectStatus ? () => undefined : onDraftChange}
          attachments={selectedAttachments}
          /* 附件胶囊按扩展名给 vscode 图标：配置 / 日志 / 图片一眼分得清。 */
          renderAttachmentIcon={(file) => <FileKindIcon name={file} size={13} />}
          renderAttachmentPreview={(_, index) => {
            const raw = selectedAttachmentPreviews?.[index]?.trim();
            if (!raw) return undefined;
            const preview = raw.length > 1600 ? `${raw.slice(0, 1600)}…` : raw;
            return <span className="extreme-context-tooltip-text">{preview}</span>;
          }}
          onRemoveAttachmentAt={onRemoveAttachmentAt}
          onPasteText={onPasteText}
          onAttachmentsChange={(files) => {
            // 只同步「移除」：右栏勾选仍由页面负责。
            const removed = selectedAttachments.filter((name) => !files.includes(name));
            for (const name of removed) onRemoveAttachment(name);
          }}
          placeholder={databasePermissions ? t("描述数据库运维需求…") : reconnectStatus ? t("连接恢复后即可输入，草稿已保留") : t("描述要做什么，或把文件拖到这里")}
          sources={sources}
          commands={commands}
          onAttach={() => {
            onOpenAttachments();
            // 附件由右栏勾选后经 `attachments` 同步，这里不返回新文件。
            return undefined;
          }}
          models={models}
          defaultModel={providerId ?? provider?.id ?? ""}
          modelValue={providerId ?? provider?.id ?? ""}
          modelIcon={provider ? <AiBrand baseUrl={provider.baseUrl} model={provider.model} size={20} /> : undefined}
          modelBadge={provider && freeIds.includes(provider.model) ? <FreeBadge /> : null}
          renderModelMenu={(close) => (
            <ChatModelMenu providers={providers} active={provider} onSetup={(item) => {
              close();
              setSetup(item);
            }} onPick={(id, model) => {
              const chosen = providers.find((p) => p.id === id);
              onProviderChange(id, model === chosen?.configuredModel ? undefined : model);
              close();
            }} />
          )}
          efforts={effortChoices.map((choice) => choice.label)}
          effortHint={provider?.supportsReasoning
            ? t("该模型支持思考。服务商未提供可选强度，使用默认值。")
            : undefined}
          defaultEffort={defaultEffort}
          effortValue={defaultEffort}
          onEffortChange={(label) => {
            const effort = effortChoices.find((choice) => choice.label === label)?.value;
            if (effort && provider) onModelSettingChange(modelKey(provider.id, provider.model, provider.configuredModel), { effort });
          }}
          busy={busy}
          sendOnModEnter={sendShortcut === "mod-enter"}
          inputDisabled={Boolean(reconnectStatus)}
          sendDisabled={!connected || waitingForUpload || Boolean(reconnectStatus)}
          sendDisabledReason={
            waitingForUpload
              ? t("等待附件上传")
              : databasePermissions ? t("请先连接数据库") : hasServer
                ? t("服务器未连接，重新连接后才能发送")
                : t("未连接服务器，请先选择或添加一台服务器后再发送")
          }
          onSendBlocked={onSendBlocked}
          busySendLabel={busySendHint}
          onSend={handleSend}
          onAltSend={handleAltSend}
          onStop={onCancel}
          feedback={suspended ? null : <OperationFeedback />}
          trailing={
            <>
              {running && (
                <Tooltip
                  label={busySendHint}
                  side="top"
                >
                  <button
                    ref={sendModeAnchorRef}
                    type="button"
                    aria-label={t("执行中发送方式")}
                    aria-expanded={sendModeOpen}
                    aria-haspopup="menu"
                    onClick={() => setSendModeOpen((value) => !value)}
                    className={cn(
                      "inline-flex h-6 shrink-0 items-center gap-1 rounded-full border px-2 text-11 font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent",
                      effectiveSendWhileRunning === "steer"
                        ? "border-accent/40 bg-accent/10 text-accent hover:bg-accent/15"
                        : "border-line/70 bg-surface-2/80 text-fg-muted hover:bg-surface-hover hover:text-fg",
                    )}
                  >
                    <CornerDownLeft size={11} />
                    <span>{effectiveSendWhileRunning === "steer" ? t("补充") : t("排队")}</span>
                  </button>
                </Tooltip>
              )}
            <Tooltip label={usageOpen ? t("本任务上下文与用量") : usageSummary} side="top">
              <button
                ref={usageAnchorRef}
                type="button"
                aria-label={t("上下文用量")}
                aria-expanded={usageOpen}
                aria-haspopup="menu"
                onClick={() => setUsageOpen((value) => !value)}
                className="inline-flex h-6 shrink-0 items-center gap-1 rounded-full px-1.5 text-11 tabular-nums text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
                /* 接近或超过预算 / 已发生裁剪时给清晰视觉提醒。 */
                style={usageTone ? { color: usageTone } : undefined}
              >
                <span
                  aria-hidden="true"
                  className="grid size-3.5 shrink-0 place-items-center rounded-full"
                  style={{
                    background: `conic-gradient(currentColor ${Math.min(100, Math.max(0, usagePercent))}%, rgb(var(--line-strong)) 0)`,
                  }}
                >
                  <span className="size-2.5 rounded-full bg-surface-1" />
                </span>
                {usage && (
                  <span className="text-10 font-medium leading-none">
                    {Math.round(usagePercent)}%
                  </span>
                )}
              </button>
            </Tooltip>
            </>
          }
          background="rgb(var(--surface-1))"
          color="rgb(var(--fg))"
          menuBackground="rgb(var(--surface-2))"
          sparkColor="rgb(var(--ai))"
          width={1200}
          radius={16}
          minRows={minRows}
          maxRows={maxRows}
          suspended={suspended || Boolean(reconnectStatus)}
        />
        </fieldset>

        <div className="extreme-core-composer-meta flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 px-1 pt-1">
          <ContextSelects
            contextWindow={provider?.contextWindow ?? 0}
            contextMode={contextMode}
            onContextModeChange={onContextModeChange}
            budget={budget}
            budgets={budgets}
            onBudgetChange={(next) => {
              if (provider) onModelSettingChange(modelKey(provider.id, provider.model, provider.configuredModel), { budget: next });
            }}
            running={running}
          />
          <ComposerMenu
            open={usageOpen}
            onClose={() => setUsageOpen(false)}
            anchor={usageAnchorRef.current}
            label={t("本任务上下文与用量")}
            opaque
          >
            <div className="px-2 pb-1 pt-1.5">
              <div className="flex items-center justify-between gap-2">
                <p className="text-11 text-fg-muted">{usageSummary}</p>
                {(trimmed || !!compaction?.count) && (
                  <span className="shrink-0 rounded-full bg-fg/[.06] px-1.5 py-0.5 text-10 font-medium text-fg-muted">
                    {t("已压缩")}
                  </span>
                )}
              </div>
              {usage && (
                <div
                  className="mt-1.5 flex h-1.5 w-full overflow-hidden rounded-full bg-surface-3"
                  aria-hidden="true"
                >
                  <span
                    className="h-full bg-fg-subtle/60"
                    style={{ width: `${Math.min(100, (usage.breakdown.system / usage.budget) * 100)}%` }}
                  />
                  <span
                    className="h-full bg-accent/80"
                    style={{ width: `${Math.min(100, (usage.breakdown.history / usage.budget) * 100)}%` }}
                  />
                  <span
                    className="h-full bg-warning/80"
                    style={{ width: `${Math.min(100, (usage.breakdown.tools / usage.budget) * 100)}%` }}
                  />
                </div>
              )}
            </div>
            {contextUsage && (
              <div className="space-y-2 px-2 py-1.5 text-11">
                <div>
                  <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                    {t("用户目标")}
                  </p>
                  <p className="mt-0.5 line-clamp-2 text-12 text-fg">
                    {contextUsage.goal || t("未记录")}
                  </p>
                </div>

                <div className="border-t border-line/60 pt-1.5">
                  <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                    {t("本次材料")}
                  </p>
                  <ul className="mt-1 space-y-0.5 text-fg-muted">
                    <li className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5">
                        <span className="size-1.5 rounded-full bg-fg-subtle/60" aria-hidden="true" />
                        {t("系统提示 {{tokens}}", { tokens: formatTokens(contextUsage.breakdown.system) })}
                      </span>
                      <span className="text-10 tabular-nums text-fg-subtle">{systemShare}%</span>
                    </li>
                    <li className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5">
                        <span className="size-1.5 rounded-full bg-accent/80" aria-hidden="true" />
                        {t("会话历史 {{tokens}}", { tokens: formatTokens(contextUsage.breakdown.history) })}
                      </span>
                      <span className="text-10 tabular-nums text-fg-subtle">{historyShare}%</span>
                    </li>
                    <li className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5">
                        <span className="size-1.5 rounded-full bg-warning/80" aria-hidden="true" />
                        {t("工具调用与结果 {{tokens}}", { tokens: formatTokens(contextUsage.breakdown.tools) })}
                      </span>
                      <span className="text-10 tabular-nums text-fg-subtle">{toolsShare}%</span>
                    </li>
                    <li>
                      {t("附件 {{n}} 个（内容已计入历史）", { n: attachmentNames.length })}
                      {attachmentNames.length > 0 && (
                        <span className="block truncate text-10 text-fg-subtle">
                          {attachmentNames.join("、")}
                        </span>
                      )}
                    </li>
                    <li>{t("计划步骤 {{n}} 步", { n: planSteps })}</li>
                    <li>{t("工具调用 {{n}} 次", { n: contextUsage.toolCalls })}</li>
                  </ul>
                </div>

                <div className="border-t border-line/60 pt-1.5">
                  <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                    {compaction ? t("自动压缩") : t("上下文裁剪")}
                  </p>
                  {compaction ? (
                    <div className="mt-1 space-y-1 text-fg-muted">
                      {compaction.count > 0 && (
                        <p>{t("已压缩 {{n}} 次，最近一次约 {{before}} → {{after}} Token", {
                          n: compaction.count,
                          before: compaction.lastBefore.toLocaleString(),
                          after: compaction.lastAfter.toLocaleString(),
                        })}</p>
                      )}
                      <p>{t("下次达到约 {{tokens}} Token 时检查是否需要压缩。", {
                        tokens: compaction.trigger.toLocaleString(),
                      })}</p>
                      <p className="text-10 text-fg-subtle">{t("仅整理发给模型的历史和工具结果，原始对话保留。")}</p>
                      {contextUsage.report.droppedUnits > 0 && <p className="text-warning">
                        {t("本轮受输入预算限制，另有 {{n}} 组历史未发送。", { n: contextUsage.report.droppedUnits })}
                      </p>}
                    </div>
                  ) : <><p className="mt-1 text-fg-muted">
                    {t("L1 瘦身 {{slimmed}} 条 · L2 折叠 {{folded}} 单元 · L3 丢弃 {{dropped}} 单元", {
                      slimmed: contextUsage.report.slimmed,
                      folded: contextUsage.report.folded,
                      dropped: contextUsage.report.droppedUnits,
                    })}
                  </p>
                  <p className="mt-0.5 text-fg-subtle">
                    {t("任务对话 {{before}} → 本轮实际发送 {{after}}", {
                      before: formatTokens(contextUsage.report.beforeTokens),
                      after: formatTokens(contextUsage.report.afterTokens),
                    })}
                  </p></>}
                </div>

                <div className="border-t border-line/60 pt-1.5">
                  <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                    {t("本任务累计")} · <UsageSource usage={contextUsage.cumulative} />
                  </p>
                  <p className="mt-1 text-fg-muted">
                    {t("{{requests}} 次请求 · 输入 {{input}} · 输出 {{output}}", {
                      requests: contextUsage.cumulative.requests,
                      input: formatTokens(contextUsage.cumulative.inputTokens),
                      output: formatTokens(contextUsage.cumulative.outputTokens),
                    })}
                  </p>
                  <p className="mt-1 text-10 leading-4 text-fg-subtle">
                    {t("同一段历史会在多次请求里重复计入，所以累计与「当前上下文」不是一回事。")}
                  </p>
                </div>
              </div>
            )}
            <div className="flex flex-wrap items-center gap-1.5 border-t border-line/60 px-2 pb-1.5 pt-2">
              <button
                type="button"
                onClick={() => {
                  onContextModeChange(contextMode === "only" ? "session" : "only");
                  setUsageOpen(false);
                }}
                className="rounded-md bg-surface-2 px-2 py-1 text-11 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
              >
                {contextMode === "only" ? t("恢复当前会话上下文") : t("仅带本条发送")}
              </button>
              {onNewWorkspace && !busy && (
                <button
                  type="button"
                  onClick={() => {
                    setUsageOpen(false);
                    onNewWorkspace();
                  }}
                  className="rounded-md bg-surface-2 px-2 py-1 text-11 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
                >
                  {t("新开干净上下文")}
                </button>
              )}
              {onClearContext && hasContext && !busy && (
                <button
                  type="button"
                  onClick={() => {
                    setUsageOpen(false);
                    onClearContext();
                  }}
                  className="rounded-md bg-surface-2 px-2 py-1 text-11 text-fg-muted transition-colors hover:bg-surface-hover hover:text-danger"
                >
                  {t("清空对话")}
                </button>
              )}
            </div>
          </ComposerMenu>
          <ComposerMenu
            open={sendModeOpen}
            onClose={() => setSendModeOpen(false)}
            anchor={sendModeAnchorRef.current}
            label={t("执行中发送方式")}
            opaque
          >
            <p className="px-2 pb-1 pt-1.5 text-10 text-fg-subtle">
              {attachmentsForceQueue
                ? t("有附件，将在本轮完成后发送")
                : t("任务执行中，新消息怎么处理")}
            </p>
            {(["steer", "queue"] as const).map((mode) => (
              <button
                key={mode}
                type="button"
                aria-pressed={sendWhileRunning === mode}
                onClick={() => {
                  onSendWhileRunningChange(mode);
                  setSendModeOpen(false);
                }}
                className={cn(
                  "flex w-full items-start gap-2 rounded-md px-2 py-1.5 text-left text-11 transition-colors hover:bg-surface-hover",
                  sendWhileRunning === mode ? "text-accent" : "text-fg-muted",
                )}
              >
                <span
                  aria-hidden="true"
                  className={cn(
                    "mt-1 size-1.5 shrink-0 rounded-full",
                    sendWhileRunning === mode ? "bg-accent" : "bg-line-strong",
                  )}
                />
                <span className="min-w-0 flex-1">
                  <span className="block">
                    {mode === "steer" ? t("补充给当前任务") : t("完成后发送")}
                  </span>
                  <span className="block text-10 text-fg-subtle">
                    {mode === "steer"
                      ? t("下一步开始前生效")
                      : t("当前任务结束后按顺序发送")}
                  </span>
                </span>
              </button>
            ))}
          </ComposerMenu>
          {databasePermissions ?? <PermissionSelect
            permission={permission}
            onChange={onPermissionChange}
            onManage={() => onManagePermissions?.()}
          />}
          {mcp && (
            <ComposerMcpMenu
              state={mcp}
              onOpenMarket={() => onOpenMcpMarket?.()}
              onManage={() => onManageMcp?.()}
            />
          )}
          {taskTools}
          {attachmentsForceQueue && (
            <span
              role="status"
              data-testid="extreme-attachments-queue-hint"
              className="min-w-0 text-10 leading-4 text-fg-muted"
            >
              {t("有附件，将在本轮完成后发送")}
            </span>
          )}
          {emptyPickedWarning && (
            <span role="status" className="min-w-0 text-10 leading-4 text-warning">
              {t("自选模式未勾选材料：本次仅发送输入的文字")}
            </span>
          )}
          {/*
           * 这里不再重复显示「正在停止…」：进度由上方状态行统一说明，
           * 停止键本身就在右下角（`busy`），同一个状态不必说两遍。
           */}
        </div>
      </div>
    </div>
  );
}
