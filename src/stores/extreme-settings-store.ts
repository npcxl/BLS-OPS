/**
 * 超能模式设置（不含模型/权限/MCP 数据）：
 * 默认对话偏好、计划卡、工具详情、通知、跟随与动效。
 *
 * 这些值只影响**超能模式**，并且都是“下一轮请求 / 下一次渲染”生效；
 * 模型、密钥仍在 `ai_provider_*`，权限在 `extreme-permissions-store`。
 */
import { create } from "zustand";
import type { ContextMode, OutputStyle } from "@/workbench/views/terminal/extreme-core/chat-context";
import type { EffortChoice } from "@/workbench/views/terminal/extreme-core/model-choice";

export type ReplyLanguage = "auto" | "zh" | "en";
export type PlanCardMode = "expand" | "collapsed";
export type ToolDetailMode = "collapsed" | "expanded";
export type SoundMode = "all" | "important" | "off";
export type MotionMode = "system" | "normal" | "reduced";
export type ExtremeAppearance = "default" | "eye-comfort" | "gradient";
export type NewTaskPane = "open" | "closed";
export type SendShortcut = "enter" | "mod-enter";
export type SendWhileRunningMode = "steer" | "queue";

export const MAX_ROUNDS_OPTIONS = [0, 15, 25, 40, 60] as const;
export const COMMAND_TIMEOUT_OPTIONS = [120, 300, 600, 1200] as const;
export const APPROVAL_TIMEOUT_OPTIONS = [300, 900, 1800, 0] as const;

export interface NotificationSettings {
  enabled: boolean;
  approval: boolean;
  success: boolean;
  failed: boolean;
}

export interface ExtremeSettings {
  version: 2;
  defaultContext: ContextMode;
  defaultOutput: OutputStyle;
  replyLanguage: ReplyLanguage;
  /** 发送快捷键：`enter` = Enter 发送；`mod-enter` = Ctrl/Cmd+Enter 发送。 */
  sendShortcut: SendShortcut;
  /** 运行中发消息默认方式：`queue` = 排队等待完成；`steer` = 补充给当前任务。 */
  sendWhileRunning: SendWhileRunningMode;
  /** 默认上下文预算（tokens）；`null` = 自动。 */
  defaultBudget: number | null;
  /** 默认思考档（新任务继承；`auto` = 供应商默认）。 */
  defaultEffort: EffortChoice;
  /** 0 表示不按轮数停止。 */
  maxRounds: number;
  childProviderId: string;
  childModel: string;
  autoReconnect: boolean;
  /** 单条命令超时（秒）。 */
  commandTimeoutSeconds: number;
  databaseSlowSeconds: number;
  databaseTimeoutSeconds: number;
  databaseConfirmRead: boolean;
  /** 审批等待超时（秒）；0 = 不超时。 */
  approvalTimeoutSeconds: number;
  planCard: PlanCardMode;
  toolDetails: ToolDetailMode;
  notifications: NotificationSettings;
  soundMode: SoundMode;
  soundVolume: number;
  followLatest: boolean;
  newTaskPane: NewTaskPane;
  appearance: ExtremeAppearance;
  motion: MotionMode;
  memoryEnabled: boolean;
  recoveryMemoryEnabled: boolean;
}

export const DEFAULT_EXTREME_SETTINGS: ExtremeSettings = {
  version: 2,
  defaultContext: "session",
  defaultOutput: "auto",
  replyLanguage: "auto",
  sendShortcut: "enter",
  sendWhileRunning: "queue",
  defaultBudget: null,
  defaultEffort: "auto",
  maxRounds: 0,
  childProviderId: "",
  childModel: "",
  autoReconnect: true,
  commandTimeoutSeconds: 600,
  databaseSlowSeconds: 5,
  databaseTimeoutSeconds: 30,
  databaseConfirmRead: true,
  approvalTimeoutSeconds: 300,
  planCard: "collapsed",
  toolDetails: "collapsed",
  notifications: { enabled: true, approval: true, success: true, failed: true },
  soundMode: "all",
  soundVolume: 30,
  followLatest: true,
  /*
   * 新任务默认**收起右栏**：空白对话没有可看的内容，右侧工作区一旦默认
   * 打开就会把正文挤窄，也容易让人以为"这次任务带了什么"。
   * 需要时用户自己展开（设置里仍可改成默认打开）。
   */
  newTaskPane: "closed",
  appearance: "default",
  motion: "system",
  memoryEnabled: true,
  recoveryMemoryEnabled: true,
};

const STORAGE_KEY = "bls-ops.extreme-settings.v1";

const CONTEXTS: ContextMode[] = ["session", "only", "picked"];
const OUTPUTS: OutputStyle[] = ["auto", "brief", "detailed", "structured"];
const EFFORTS: EffortChoice[] = ["auto", "low", "medium", "high", "max"];

function normalize(raw: unknown): ExtremeSettings {
  const value = (raw ?? {}) as Partial<ExtremeSettings>;
  const notifications = (value.notifications ?? {}) as Partial<NotificationSettings>;
  return {
    version: 2,
    defaultContext: CONTEXTS.includes(value.defaultContext as ContextMode)
      ? (value.defaultContext as ContextMode)
      : DEFAULT_EXTREME_SETTINGS.defaultContext,
    defaultOutput: OUTPUTS.includes(value.defaultOutput as OutputStyle)
      ? (value.defaultOutput as OutputStyle)
      : DEFAULT_EXTREME_SETTINGS.defaultOutput,
    replyLanguage:
      value.replyLanguage === "zh" || value.replyLanguage === "en"
        ? value.replyLanguage
        : "auto",
    sendShortcut: value.sendShortcut === "mod-enter" ? "mod-enter" : "enter",
    sendWhileRunning: value.sendWhileRunning === "steer" ? "steer" : "queue",
    defaultBudget:
      typeof value.defaultBudget === "number" &&
      Number.isFinite(value.defaultBudget) &&
      value.defaultBudget >= 16 * 1024
        ? Math.round(value.defaultBudget)
        : null,
    defaultEffort: EFFORTS.includes(value.defaultEffort as EffortChoice)
      ? (value.defaultEffort as EffortChoice)
      : "auto",
    // v1 的默认档和最高档随新默认值升级。v2 用户主动选择的相同档位仍然有效。
    maxRounds: value.version !== 2 && (value.maxRounds === 40 || value.maxRounds === 60)
      ? 0
      : typeof value.maxRounds === "number" && Number.isInteger(value.maxRounds) &&
        value.maxRounds > 0 && value.maxRounds <= 0xffff_ffff
        ? value.maxRounds : DEFAULT_EXTREME_SETTINGS.maxRounds,
    commandTimeoutSeconds:
      typeof value.commandTimeoutSeconds === "number" && Number.isFinite(value.commandTimeoutSeconds)
        ? Math.max(30, Math.min(3600, Math.round(value.commandTimeoutSeconds)))
        : DEFAULT_EXTREME_SETTINGS.commandTimeoutSeconds,
    databaseSlowSeconds: typeof value.databaseSlowSeconds === "number" && [2, 5, 10, 15, 30].includes(value.databaseSlowSeconds)
      ? value.databaseSlowSeconds : DEFAULT_EXTREME_SETTINGS.databaseSlowSeconds,
    databaseTimeoutSeconds: typeof value.databaseTimeoutSeconds === "number" && [10, 15, 30, 60, 120, 300].includes(value.databaseTimeoutSeconds)
      ? value.databaseTimeoutSeconds : DEFAULT_EXTREME_SETTINGS.databaseTimeoutSeconds,
    databaseConfirmRead: value.databaseConfirmRead !== false,
    approvalTimeoutSeconds:
      typeof value.approvalTimeoutSeconds === "number" && Number.isFinite(value.approvalTimeoutSeconds)
        ? value.approvalTimeoutSeconds <= 0
          ? 0
          : Math.max(60, Math.min(24 * 3600, Math.round(value.approvalTimeoutSeconds)))
        : DEFAULT_EXTREME_SETTINGS.approvalTimeoutSeconds,
    planCard: value.planCard === "expand" ? "expand" : "collapsed",
    toolDetails: value.toolDetails === "expanded" ? "expanded" : "collapsed",
    notifications: {
      // 缺字段按开启：升级前的用户没关过通知。
      enabled: notifications.enabled !== false,
      approval: notifications.approval !== false,
      success: notifications.success !== false,
      failed: notifications.failed !== false,
    },
    followLatest: value.followLatest !== false,
    // 缺字段（旧版本存下来的设置）按收起处理：默认不替用户打开右栏。
    newTaskPane: value.newTaskPane === "open" ? "open" : "closed",
    appearance: value.appearance === "eye-comfort" || value.appearance === "gradient"
      ? value.appearance
      : DEFAULT_EXTREME_SETTINGS.appearance,
    motion: value.motion === "reduced" || value.motion === "normal" ? value.motion : "system",
    soundMode: value.soundMode === "important" || value.soundMode === "off" || value.soundMode === "all"
      ? value.soundMode
      : notifications.enabled === false ? "off" : DEFAULT_EXTREME_SETTINGS.soundMode,
    soundVolume: typeof value.soundVolume === "number" && Number.isFinite(value.soundVolume)
      ? Math.min(100, Math.max(0, Math.round(value.soundVolume)))
      : DEFAULT_EXTREME_SETTINGS.soundVolume,
    childModel: typeof value.childModel === "string" ? value.childModel : "",
    childProviderId: typeof value.childProviderId === "string" ? value.childProviderId : "",
    autoReconnect: value.autoReconnect !== false,
    memoryEnabled: value.memoryEnabled !== false,
    recoveryMemoryEnabled: value.recoveryMemoryEnabled !== false,
  };
}

function readStored(): ExtremeSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? normalize(JSON.parse(raw)) : DEFAULT_EXTREME_SETTINGS;
  } catch {
    return DEFAULT_EXTREME_SETTINGS;
  }
}

function writeStored(settings: ExtremeSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // 存不了就只在内存里生效。
  }
}

interface ExtremeSettingsState extends ExtremeSettings {
  update: (patch: Partial<Omit<ExtremeSettings, "version">>) => void;
  setNotification: (patch: Partial<NotificationSettings>) => void;
  reset: () => void;
}

const initial = readStored();

export const useExtremeSettingsStore = create<ExtremeSettingsState>()((set, get) => ({
  ...initial,
  update: (patch) => {
    const next: ExtremeSettings = normalize({ ...get(), ...patch, version: 2 });
    writeStored(next);
    set(next);
  },
  setNotification: (patch) => {
    const next: ExtremeSettings = normalize({
      ...get(),
      notifications: { ...get().notifications, ...patch },
      version: 2,
    });
    writeStored(next);
    set(next);
  },
  reset: () => {
    writeStored(DEFAULT_EXTREME_SETTINGS);
    set({ ...DEFAULT_EXTREME_SETTINGS });
  },
}));

/** 通知是否允许发送某一类。 */
export function notificationAllowed(kind: "approval" | "success" | "failed"): boolean {
  const state = useExtremeSettingsStore.getState();
  if (!state.notifications.enabled) return false;
  return state.notifications[kind];
}
