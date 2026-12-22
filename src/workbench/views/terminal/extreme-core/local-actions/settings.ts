import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { notifyAiProvidersChanged } from "@/stores/ai-providers-sync";
import { cachedModels, catalogKey } from "@/stores/ai-model-catalog";
import { presetFor } from "@/workbench/ai-provider-presets";
import {
  useExtremeSettingsStore,
  type ExtremeSettings,
  type NotificationSettings,
  MAX_ROUNDS_OPTIONS,
  COMMAND_TIMEOUT_OPTIONS,
  APPROVAL_TIMEOUT_OPTIONS,
} from "@/stores/extreme-settings-store";
import { useExtremeStore, effectiveModelSetting } from "@/stores/extreme-store";
import { chosen, mcpSessionKey, useExtremeMcpSelection } from "@/stores/extreme-mcp-selection";
import { normalizeProtectedPath, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { BACKUP_RETENTION_OPTIONS, type PermissionMode } from "../permissions";
import { effectiveProvider, effortTiers, formatTokens, modelKey, type ProviderChoice } from "../model-choice";
import type { McpCapabilityState } from "../view/use-mcp-capabilities";

type Value = string | number | boolean | null;
export type Option = { value: Value; label: string; aliases?: string };
export type Field = {
  id: string;
  label: string;
  match: RegExp;
  current: Value;
  choices: Option[];
  apply: (value: Value) => void | Promise<void>;
  input?: "path" | "title";
  protected?: boolean;
};
const opt = (value: Value, label: string, aliases?: string): Option => ({ value, label: i18n.t(label), aliases });
const toggle = () => [
  opt(true, "开启", "打开|启用|开启|允许|需要|恢复|on|enable|turn on"),
  opt(false, "关闭", "停用|禁止|关闭|禁用|关掉|不用|不要|无需|不需要|取消|跳过|不备份|off|disable|turn off|skip"),
];
const inherit = () => opt(null, "跟随默认", "默认|继承|重置|inherit|reset");
const automatic = () => opt("auto", "自动", "自动|默认|auto");
const numbers = (values: readonly number[], unit: string) =>
  values.map((n) => ({ value: n, label: n === 0 ? i18n.t("不超时") : String(n) + unit }));
export const sameValue = (a: Value, b: Value) => a === b;
export const valueText = (entry: Field, value: Value) =>
  entry.choices.find((c) => sameValue(c.value, value))?.label ?? String(value ?? "—");

export function workFields(providers: ProviderChoice[], mcp?: McpCapabilityState): Field[] {
  const fields: Field[] = [];
  const settings = useExtremeSettingsStore.getState();
  const prefs = useExtremePermissionsStore.getState();
  const state = useExtremeStore.getState();
  const { workspaceId, serverId, chatPrefs } = state;
  const zh = i18n.language.startsWith("zh");
  const seconds = zh ? " 秒" : " s";
  function setting<K extends keyof Omit<ExtremeSettings, "version" | "notifications">>(
    id: K,
    label: string,
    match: RegExp,
    choices = toggle(),
    sensitive = false,
  ) {
    fields.push({
      id,
      label: i18n.t(label),
      match,
      current: settings[id],
      choices,
      protected: sensitive,
      apply(value) {
        settings.update({ [id]: value });
        if (id === "defaultContext" || id === "defaultOutput") state.applyDefaultChatPrefs();
      },
    });
  }
  setting("autoReconnect", "自动重连", /自动重连|自动重新连接|auto.?reconnect/i);
  setting(
    "replyLanguage",
    "默认回复语言",
    /(?:默认)?(?:回复语言|回答语言|语言偏好)|reply language|response language|(?:中文|英文)(?:回答|回复)/i,
    [automatic(), opt("zh", "中文", "中文|汉语|chinese"), opt("en", "英文", "英语|英文|english")],
  );
  setting("sendShortcut", "发送快捷键", /发送快捷键|发送键|回车发送|enter\s*(?:发送|to send)|send shortcut/i, [
    opt("enter", "Enter", "enter|回车"),
    opt("mod-enter", "Ctrl / ⌘ + Enter", "ctrl|cmd|command|⌘"),
  ]);
  setting("sendWhileRunning", "执行中发消息", /(?:执行|运行)中发消息|运行时发送|发送方式|while running/i, [
    opt("steer", "补充", "补充|插入|steer"),
    opt("queue", "排队", "排队|queue"),
  ]);
  setting(
    "maxRounds",
    "最大执行轮数",
    /最大(?:执行|任务)?轮数|执行轮数|轮数(?:上限|限制)|\d+\s*轮(?:上限|限制)|max(?:imum)? rounds|round limit/i,
    MAX_ROUNDS_OPTIONS.map(n => n === 0
      ? opt(0, "不限轮数", "不限|不限制|无限制|不设上限|无限轮|unlimited|no limit")
      : opt(n, n + (zh ? " 轮" : " rounds"))),
  );
  setting(
    "commandTimeoutSeconds",
    "单条命令超时",
    /命令(?:执行)?超时|command timeout/i,
    numbers(COMMAND_TIMEOUT_OPTIONS, seconds),
  );
  setting(
    "approvalTimeoutSeconds",
    "审批等待超时",
    /审批(?:等待)?超时|approval timeout/i,
    numbers(APPROVAL_TIMEOUT_OPTIONS, seconds),
  );
  setting(
    "databaseTimeoutSeconds",
    "数据库查询超时",
    /(?:数据库|SQL)(?:查询)?超时|database timeout/i,
    numbers([10, 15, 30, 60, 120, 300], seconds),
  );
  setting(
    "databaseSlowSeconds",
    "数据库慢查询提醒",
    /慢查询(?:提醒|阈值)?|slow query/i,
    numbers([2, 5, 10, 15, 30], seconds),
  );
  setting(
    "databaseConfirmRead",
    "模型发起只读 SQL 前确认",
    /只读\s*SQL.{0,5}(?:确认|审批)|SQL只读确认|confirm read.only sql/i,
    toggle(),
    true,
  );
  setting("planCard", "计划卡", /计划卡|plan card/i, [
    opt("expand", "展开", "展开|expand"),
    opt("collapsed", "折叠", "折叠|收起|collapse"),
  ]);
  setting("toolDetails", "工具详情", /工具详情|工具调用详情|tool details/i, [
    opt("expanded", "展开", "展开|expand"),
    opt("collapsed", "折叠", "折叠|收起|collapse"),
  ]);
  setting("followLatest", "跟随最新回复", /跟随最新|自动滚动|follow latest/i);
  setting("newTaskPane", "新任务右侧工作区", /新任务.{0,6}(?:右侧|右栏|工作区)|new task pane/i, [
    opt("open", "展开", "展开|打开|显示|open"),
    opt("closed", "收起", "收起|折叠|关闭|隐藏|close"),
  ]);
  setting("motion", "动效", /动效|动画效果|motion/i, [
    opt("system", "跟随系统", "系统|system"),
    opt("normal", "正常", "正常|开启|normal"),
    opt("reduced", "减少动效", "减少|关闭|reduced"),
  ]);
  setting("appearance", "界面与动效", /界面风格|外观|护眼(?:模式)?|渐变(?:模式)?|appearance/i, [
    opt("default", "默认", "默认|default"),
    opt("eye-comfort", "护眼", "护眼|eye.comfort"),
    opt("gradient", "渐变", "渐变|gradient"),
  ]);
  setting("soundMode", "操作提示音", /(?:操作|消息)?提示音(?!音量)|声音提醒|sound mode/i, [
    opt("all", "全部", "全部|开启|打开|all"),
    opt("important", "重要提醒", "重要|important"),
    opt("off", "关闭", "关闭|静音|关掉|off"),
  ]);
  setting(
    "soundVolume",
    "提示音音量",
    /(?:提示音|Work|应用)音量|sound volume/i,
    Array.from({ length: 101 }, (_, value) => ({ value, label: value + "%" })),
  );
  setting("memoryEnabled", "全局记忆", /全局记忆|长期记忆|记忆功能|global memory/i, toggle(), true);
  setting("recoveryMemoryEnabled", "自动纠错", /自动纠错|纠错记忆|恢复记忆|recovery memory/i, toggle(), true);
  const notify = (key: keyof NotificationSettings, label: string, match: RegExp) =>
    fields.push({
      id: "notifications." + key,
      label: i18n.t(label),
      match,
      current: settings.notifications[key],
      choices: toggle(),
      apply: (v: Value) => settings.setNotification({ [key]: v }),
    });
  notify("enabled", "后台通知", /后台通知|桌面通知|background notifications/i);
  notify("approval", "等待确认", /审批通知|等待确认通知|approval notifications/i);
  notify("success", "任务完成", /任务(?:完成|成功)通知|success notifications/i);
  notify("failed", "任务失败", /任务失败通知|failure notifications/i);

  const contexts = [
    opt("session", "当前会话", "当前会话|全部历史|session"),
    opt("only", "仅本条", "仅本条|仅当前消息|only"),
    opt("picked", "发送前自选", "自选|picked"),
  ];
  const outputs = [
    automatic(),
    opt("brief", "简洁结论", "简洁|简短|brief"),
    opt("detailed", "详细说明", "详细|detailed"),
    opt("structured", "结构化结果", "结构化|structured"),
  ];
  const active = effectiveProvider(providers, chatPrefs.providerId);
  const primary = effectiveProvider(providers, null);
  const tiers = (p?: ProviderChoice) => [
    automatic(),
    ...effortTiers(p?.efforts ?? []).map((t) => opt(t.value, t.label, t.value)),
  ];
  const budgets = (p?: ProviderChoice) => [
    opt(null, "自动", "自动|auto"),
    ...(p?.budgets ?? []).map((n) => ({ value: n, label: formatTokens(n) })),
  ];
  setting("defaultContext", "默认上下文范围", /默认上下文范围|default context scope/i, contexts);
  setting("defaultOutput", "默认回复详略", /默认(?:回复|回答)(?:详略|风格)|default output/i, outputs);
  setting(
    "defaultBudget",
    "默认上下文预算",
    /默认上下文(?:预算|长度|窗口)|default context budget/i,
    budgets(primary),
  );
  setting("defaultEffort", "默认思考强度", /默认思考(?:强度|档位)|default effort/i, tiers(primary));
  const providerOptions = providers.map((p) => ({
    value: p.id,
    label: p.name + " · " + (p.configuredModel ?? p.model),
    aliases: p.name + "|" + (p.configuredModel ?? p.model),
  }));
  if (providerOptions.length)
    fields.push({
      id: "defaultProvider",
      label: i18n.t("默认模型"),
      match: /默认模型|默认供应商|default model/i,
      current: providers.find((p) => p.isDefault)?.id ?? null,
      choices: providerOptions,
      protected: true,
      async apply(value) {
        await opsApi.aiProviderSetDefault(String(value));
        notifyAiProvidersChanged();
        const saved = await opsApi.aiProviderList();
        if (!saved.some((p) => p.id === value && p.is_default)) throw new Error("provider_changed");
      },
    });
  function modelOptions(p: ProviderChoice) {
    const saved = cachedModels(catalogKey(p.id, p.baseUrl ?? "", p.updatedAt), p.catalog);
    if (saved) return saved;
    const preset = presetFor(p.baseUrl);
    return Array.from(
      new Set([p.model, p.configuredModel, ...(preset?.models ?? [])].filter((s): s is string => !!s)),
    );
  }
  fields.push({
    id: "childProviderId",
    label: i18n.t("子代理模型"),
    match: /子代理(?:模型|供应商)|subagent model/i,
    current: settings.childProviderId,
    choices: [opt("", "跟随默认", "默认|inherit"), ...providerOptions],
    protected: true,
    apply: (v) => settings.update({ childProviderId: String(v), childModel: "" }),
  });
  if (settings.childProviderId) {
    const child = providers.find((p) => p.id === settings.childProviderId);
    if (child)
      fields.push({
        id: "childModel",
        label: i18n.t("子代理型号"),
        match: /子代理型号|subagent variant/i,
        current: settings.childModel || child.configuredModel || child.model,
        choices: modelOptions(child).map((value) => ({ value, label: value })),
        protected: true,
        apply: (v) => settings.update({ childModel: String(v) }),
      });
  }
  if (workspaceId) {
    const variants = providers.flatMap((p) =>
      modelOptions(p).map((name) => ({
        value: JSON.stringify([p.id, name]),
        label: p.name + " · " + name,
        aliases: name + (name === (p.configuredModel ?? p.model) ? "|" + p.name : ""),
      })),
    );
    fields.push({
      id: "provider",
      label: i18n.t("模型"),
      match:
        /(?:当前|本)(?:会话|对话|任务)(?:的)?模型|切换模型|(?<!子代理)(?<!默认)模型(?:切换到|换成|改成|改为|设为)|switch model|current model/i,
      current:
        chatPrefs.providerId && active
          ? JSON.stringify([chatPrefs.providerId, chatPrefs.providerModel || active.model])
          : null,
      choices: [inherit(), ...variants],
      protected: true,
      apply: (v) => {
        if (v === null) {
          state.setProviderId(null);
          return;
        }
        const [id, name] = JSON.parse(String(v)) as [string, string];
        state.setProviderId(id, name);
      },
    });
    fields.push({
      id: "context",
      label: i18n.t("上下文范围"),
      match: /(?<!默认)上下文范围|(?<!default )context scope/i,
      current: chatPrefs.contextCustom === false ? null : chatPrefs.context,
      choices: [inherit(), ...contexts],
      apply: (v) =>
        v === null ? state.resetChatPreference("context") : state.setContextMode(v as typeof chatPrefs.context),
    });
    fields.push({
      id: "output",
      label: i18n.t("回复详略"),
      match: /(?<!默认)(?:回复|回答)(?:详略|风格)|output style/i,
      current: chatPrefs.outputCustom === false ? null : chatPrefs.output,
      choices: [inherit(), ...outputs],
      apply: (v) =>
        v === null ? state.resetChatPreference("output") : state.setOutputStyle(v as typeof chatPrefs.output),
    });
    if (active) {
      const key = modelKey(active.id, active.model, active.configuredModel);
      const model = effectiveModelSetting(state, key);
      fields.push({
        id: "effort",
        label: i18n.t("思考强度"),
        match: /(?<!默认)思考(?:强度|档位)|current effort/i,
        current: model.effort,
        choices: tiers(active),
        apply: (v) => state.setModelSetting(key, { effort: v as typeof model.effort }),
      });
      fields.push({
        id: "budget",
        label: i18n.t("上下文预算"),
        match: /(?<!默认)上下文(?:预算|长度|窗口)|current context budget/i,
        current: model.budget,
        choices: budgets(active),
        apply: (v) => state.setModelSetting(key, { budget: v as number | null }),
      });
    }
    fields.push({
      id: "title",
      label: i18n.t("对话名称"),
      match: /(?:当前|这个|本)?(?:对话|会话|聊天)(?:标题|名称|改名|重命名|改成|改为)|rename (?:this )?chat/i,
      current: state.workspaces.find((w) => w.id === workspaceId)?.title ?? "",
      choices: [],
      input: "title",
      apply: (v) => state.renameWorkspace(workspaceId, String(v)),
    });
  }
  const modes = [
    opt("readonly", "只读", "只读|read.only"),
    opt("ask", "按需确认", "按需确认|询问|ask"),
    opt("full", "完全访问", "完全访问|full access"),
  ];
  fields.push({
    id: "defaultPermission",
    label: i18n.t("默认权限"),
    match: /默认权限|全局权限|default permission/i,
    current: prefs.defaultMode,
    choices: modes,
    protected: true,
    apply: (v) => prefs.setDefaultMode(v as PermissionMode),
  });
  if (serverId)
    fields.push({
      id: "serverPermission",
      label: i18n.t("服务器权限"),
      match: /(?:当前|本|这台)服务器(?:的)?权限|server permission/i,
      current: prefs.byServer[serverId] ?? null,
      choices: [inherit(), ...modes],
      protected: true,
      apply: (v) =>
        v === null ? prefs.resetServerMode(serverId) : prefs.setServerMode(serverId, v as PermissionMode),
    });
  if (workspaceId)
    fields.push({
      id: "permission",
      label: i18n.t("当前会话权限"),
      match: /(?:当前|本|这个)(?:会话|对话|任务)(?:的)?权限|session permission/i,
      current: prefs.byWorkspace[workspaceId] ?? null,
      choices: [inherit(), ...modes],
      protected: true,
      apply: (v) =>
        v === null ? prefs.resetWorkspaceMode(workspaceId) : prefs.setWorkspaceMode(workspaceId, v as PermissionMode),
    });
  fields.push({
    id: "sudo",
    label: "sudo",
    match: /(?:允许|自动|权限|提权|开启|关闭|启用|禁用)\s*sudo\b|sudo\s*(?:提权|权限)|allow sudo/i,
    current: prefs.allowSudo,
    choices: toggle(),
    protected: true,
    apply: (v) => prefs.setAllowSudo(Boolean(v)),
  });
  for (const key of ["beforeWrite", "beforeDelete"] as const)
    fields.push({
      id: key,
      label: i18n.t(key === "beforeWrite" ? "写入前备份" : "删除前备份"),
      match:
        key === "beforeWrite"
          ? /(?:修改|覆盖|写入|写文件)(?:前|后|时)?(?:自动|先)?备份|(?:修改|覆盖|写入)(?:不|无需|不用|不要)(?:再)?备份|backup (?:before|after) writ/i
          : /(?:删除|删文件|删目录)(?:前|后|时)?(?:自动|先)?备份|(?:删除|删文件|删目录)(?:前|后|时)?(?:不|无需|不用|不要)(?:再)?备份|backup (?:before|after) delet|no delete backup/i,
      current: prefs.backup[key],
      choices: toggle(),
      protected: true,
      apply: (v) => prefs.setBackup({ [key]: v }),
    });
  fields.push({
    id: "retention",
    label: i18n.t("备份保留期限"),
    match: /备份保留(?:期|期限|天数)?|backup retention/i,
    current: prefs.backup.retentionDays,
    protected: true,
    choices: BACKUP_RETENTION_OPTIONS.map((n) =>
      n ? { value: n, label: n + (zh ? " 天" : " days") } : opt(0, "永久", "永久|forever"),
    ),
    apply: (v) => prefs.setBackup({ retentionDays: Number(v) }),
  });
  fields.push({
    id: "protect",
    label: i18n.t("添加保护路径"),
    match: /(?:添加|新增|加入|加到)(?:到)?保护路径|add protected path/i,
    current: "",
    choices: [],
    input: "path",
    protected: true,
    apply: (v) => {
      const path = normalizeProtectedPath(String(v));
      if (!path || !prefs.addProtectedPath(path)) throw new Error(i18n.t("请检查保护路径"));
    },
  });
  if (prefs.protectedPaths.length)
    fields.push({
      id: "unprotect",
      label: i18n.t("移除保护路径"),
      match: /(?:移除|删除|取消)保护路径|remove protected path/i,
      current: "",
      choices: prefs.protectedPaths.map((value) => ({ value, label: value })),
      protected: true,
      apply: (v) => prefs.removeProtectedPath(String(v)),
    });
  for (const row of mcp?.rows ?? []) {
    if (!row.available) continue;
    const name = row.name.replace(/[.*+?^$()|[\]\\]/g, "\\$&");
    fields.push({
      id: row.id,
      label: (row.kind === "builtin" ? i18n.t("技能") : "MCP") + " · " + i18n.t(row.name),
      match: new RegExp("(?:技能|MCP|skill)\\s*" + name + "|" + name + "\\s*(?:技能|MCP|skill)", "i"),
      current: chosen(useExtremeMcpSelection.getState(), mcpSessionKey(workspaceId, serverId), row.id, row.enabled),
      choices: toggle(),
      protected: true,
      apply: (v) => mcp?.toggle(row.id, Boolean(v)),
    });
  }
  return fields;
}
