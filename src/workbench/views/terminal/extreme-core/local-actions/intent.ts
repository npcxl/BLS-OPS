import type { ExtremeSettingsCategory } from "@/workbench/settings-navigation";
import type { WorkspaceTool } from "@/stores/extreme-store";
import type { SecurityTab } from "../security/use-security";
import type { Field } from "./settings";

export type Surface =
  | { page: "settings"; category: ExtremeSettingsCategory; form?: "model" | "export" | "import"; provider?: string }
  | { page: "new-task"; form?: "server" | "create" | "list" }
  | { page: "memory"; create?: string }
  | { page: "mcp"; tab: "connections" | "market"; form?: "add" | "import" }
  | { page: "permissions"; tab?: "execution" | "external" | "backup" | "scope" }
  | { page: "automations" }
  | { page: "security"; tab: SecurityTab }
  | { page: "history" | "search" | "clear" | "delete" | "pin" | "unpin" }
  | { page: "pane"; tool: WorkspaceTool };

const paneNames: [RegExp, WorkspaceTool][] = [
  [/远程文件|文件管理|remote files/i, "files"],
  [/服务监控|服务器监控|monitor/i, "monitor"],
  [/服务详情|服务列表|services/i, "services"],
  [/命令输出|终端|terminal/i, "terminal"],
  [/docker/i, "docker"],
  [/浏览器|browser/i, "browser"],
  [/附件|attachments/i, "attachments"],
  [/文件变更|变更文件|changes/i, "changes"],
  [/实时日志|logs/i, "logs"],
  [/计划面板|plan panel/i, "plan"],
  [/子对话|side chat/i, "sidechat"],
  [/sql 面板|sql panel/i, "sql"],
];
export const forbidden =
  /^(?:先|请|你|帮我|\s)*(?:不要|不用|别|取消修改|怎么|如何|为什么|能否解释|解释|分析|举例|how|why|explain|don't|do not)|\x60{3}|“[^”]*”|「[^」]*」/i;
const localVerb =
  /设置|切换|改成|改为|改到|调整|开启|启用|打开|关闭|关掉|禁用|停用|配置|设为|调到|设成|设到|修改|隐藏|显示|收起|展开|允许|禁止|添加|新增|移除|删除|重命名|改名|重置|换成|set\b|switch|enable|disable|turn (?:on|off)|rename|change|update\b/i;
const query = /查看|显示当前|查一下|是什么|多少|是否|开着|现在是|[?？]|show\b|what is/i;
const numeric = /(\d+(?:\.\d+)?)\s*(小时|分钟|分|秒|天|轮|%|[kKmM]\b|minutes?|seconds?|hours?|days?)?/i;
const removeRoundLimit = /(?:取消|去掉|移除|解除|关闭)\s*(?:(?:AI|Work)?\s*(?:对话|任务|执行)的?)?(?:最大)?(?:执行|任务)?(?:轮数|\d+\s*轮(?:限制|上限))|(?:轮数|\d+\s*轮)(?:的?限制|上限)?\s*(?:去掉|移除|取消|解除|关闭)|(?:remove|disable|turn off) (?:the )?(?:\d+[- ]?)?round limit/i;

export function memoryDraft(raw: string): Extract<Surface, { page: "memory" }> | undefined {
  const match = raw
    .trim()
    .match(
      /^(?:(?:请你?|帮我|给我|麻烦你?|please)\s*)*(?:添加|新增|创建|新建|add|create)\s*(?:一条|一个|个|a )?\s*(?:(?:Work|全局|长期|本地|global)\s*)?(?:记忆|memory)\s*(?:[：:，]\s*([\s\S]*))?$/i,
    );
  if (match) return { page: "memory", create: match[1]?.trim() ?? "" };
}

export function surfaceFor(raw: string): Surface | undefined {
  const draft = memoryDraft(raw);
  if (draft) return draft;
  const text = raw
    .trim()
    .replace(/^(?:(?:请你?|帮我|麻烦你?|给我|我想|我要|在\s*Work\s*(?:模式)?[里中]?|please\s+)\s*)+/i, "");
  if (forbidden.test(text)) return;
  if (/^(?:清空|清除|重置)(?:当前|本)?(?:会话|对话|聊天)?上下文[。！! ]*$|^clear context$/i.test(text))
    return { page: "clear" };
  if (/^(?:删除|移除)(?:这个|当前|本)(?:会话|对话|聊天)[。！! ]*$|^delete this chat$/i.test(text))
    return { page: "delete" };
  if (/^(?:取消置顶|置顶)(?:这个|当前|本)?(?:会话|对话|聊天|任务)[。！! ]*$/.test(text))
    return { page: text.startsWith("取消") ? "unpin" : "pin" };
  if (/^(?:导出|备份|export\b).{0,8}(?:聊天|会话|对话|chat)/i.test(text))
    return { page: "settings", category: "backup", form: "export" };
  if (/^(?:导入|恢复|import\b).{0,8}(?:聊天|会话|对话|chat)/i.test(text))
    return { page: "settings", category: "backup", form: "import" };
  const create = /^(?:新建|添加|新增|接入|创建|导入|add\b|create\b|new\b|import\b)/i.test(text);
  const open =
    /^(?:进入|打开|查看|管理|展开|显示|配置|设置|修改|编辑|更新|删除|移除|测试|切换|更换|列出|open\b|show\b|manage\b|configure\b|edit\b|remove\b)/i.test(
      text,
    );
  if (!create && !open && !/^(?:Work|应用|本机|客户端|settings\b)/i.test(text)) return;
  if (/^(?:打开|查看|进入|显示|open\b|show\b)/i.test(text)) {
    const pane = paneNames.find(
      ([pattern]) =>
        pattern.test(text) && text.length < 26 && !/设置|配置|内容|日志文件|权限|状态|[\/\\:]/.test(text),
    );
    if (
      pane &&
      !/所有|全部|哪些|运行|分析|检查|详情页以外/.test(text) &&
      /(?:面板|工作区|标签页|远程文件|服务监控|终端|浏览器|文件变更|附件|实时日志|terminal|browser|remote files|monitor)$/i.test(
        text,
      )
    )
      return { page: "pane", tool: pane[1] };
  }
  if (/任务历史|对话历史列表|task history/i.test(text)) return { page: "history" };
  if (/对话搜索|搜索对话|chat search/i.test(text)) return { page: "search" };
  if (
    /^(?:新建|新增|添加|创建|打开|管理|new |add |open )(?:一个|一台|个|新的)?\s*(?:(?:ssh|SSH)\s*)?(?:服务器(?:连接)?|任务|对话|会话|server|chat|task)[。！! ]*$/i.test(
      text,
    )
  ) {
    return { page: "new-task", form: create && /服务器|server/i.test(text) ? "server" : undefined };
  }
  if (
    /(?:数据库|redis|mysql|postgresql|database)\s*(?:连接|数据源|connection)/i.test(text) &&
    !/失败|异常|报错|是否|数量/.test(text)
  )
    return { page: "new-task", form: create ? "create" : "list" };
  if (/mcp\b/i.test(text))
    return {
      page: "mcp",
      tab: /市场|market/i.test(text) ? "market" : "connections",
      form: /导入|import/i.test(text) ? "import" : create ? "add" : undefined,
    };
  if (/(?:全局|长期|本地|Work)?记忆(?:管理|设置|列表|内容|项|条目)?(?:$|[：:， ])|memor(?:y|ies)\b/i.test(text))
    return { page: "memory", create: create ? text.replace(/^[^:：]*(?:[:：]|$)/, "").trim() : undefined };
  if (
    /安全中心|安全值守|安全事件|通知渠道|通知通道|邮件通知|钉钉通知|企业微信通知|短信通知|安全审计|security center|notification channel/i.test(
      text,
    )
  )
    return {
      page: "security",
      tab: /通知|邮件|channel/i.test(text)
        ? "mail"
        : /审计/.test(text)
          ? "audit"
          : /事件/.test(text)
            ? "events"
            : "watch",
    };
  if (/^(?:打开|进入|管理|open |manage )(?:Work\s*)?(?:自动化任务|automations)[。！! ]*$/i.test(text))
    return { page: "automations" };
  if (
    /权限设置|权限与备份|保护路径|受保护路径|备份策略|恢复备份|备份记录|^打开权限|permissions|protected path/i.test(
      text,
    )
  )
    return { page: "permissions", tab: /备份/.test(text) ? "backup" : /路径/.test(text) ? "scope" : "execution" };
  if (/git\s*(?:密钥|秘钥|授权|凭据|keys?|credentials?)|git.{0,5}令牌/i.test(text))
    return { page: "settings", category: "keys" };
  if (/模型|供应商|AI 服务商|API\s*Key|provider|model\b/i.test(text) && !/部署|下载|训练|运行环境|文件/.test(text))
    return {
      page: "settings",
      category: "models",
      form: create ? "model" : undefined,
      provider: create ? text.split(/[:：\n]|API\s*Key|令牌/i)[0].slice(0, 100) : undefined,
    };
  if (/通知设置|提示音设置|notifications/i.test(text)) return { page: "settings", category: "notifications" };
  if (/恢复与备份|对话备份|backup settings/i.test(text)) return { page: "settings", category: "backup" };
  if (/界面与动效|界面设置|外观设置|appearance/i.test(text)) return { page: "settings", category: "appearance" };
  if (/执行与计划|执行设置|execution settings/i.test(text)) return { page: "settings", category: "execution" };
  if (
    /对话设置|对话与上下文|上下文设置|^(?:打开|进入|查看|管理)?\s*(?:Work\s*(?:模式)?|应用|本机)?设置[。！! ]*$|open settings/i.test(
      text,
    )
  )
    return { page: "settings", category: "conversation" };
}

export interface Edit {
  id: string;
  from: Field["current"];
  next?: Field["current"];
}

// Only explicit changes from the user can run directly. Inferred model
// suggestions and actions affecting access or safeguards always use review.
export function routineEdits(text: string, edits: Edit[], fields: Field[]) {
  if (
    forbidden.test(text) ||
    !(localVerb.test(text) || removeRoundLimit.test(text)) ||
    /[?？\n\x60]|不要|不用|别|不想|确认|预览|示例|解释|分析|检查|查看|如果|假如|是否|能否|怎么|如何|为什么|暂不|先不|只读|建议|取消|待定|演示|之后|之前|[吗么呢]|(?:开启|关闭|启用|禁用)后|\b(?:if|would|could|why|how|not|don't|preview|confirm|before|after|example|explain)\b/i.test(
      text,
    )
  )
    return false;
  return (
    edits.length > 0 &&
    edits.every((edit) => {
      const field = fields.find((f) => f.id === edit.id);
      return field && !field.protected && edit.next !== undefined && field.match.test(text);
    })
  );
}
export function proposedValue(field: Field, raw: string): Field["current"] | undefined {
  const value = raw.replace(field.match, " ").toLowerCase().trim();
  if (field.id === "maxRounds" && (removeRoundLimit.test(raw) ||
      /(?:改为|改成|设为|设置为|设成|调到|to)\s*(?:不限|无限|不限制|不设上限|unlimited|no limit)/i.test(raw))) return 0;
  if (field.id === "replyLanguage" && /中文|英文/.test(raw))
    return /中文/.test(raw) && /英文/.test(raw) ? undefined : /中文/.test(raw) ? "zh" : "en";
  if (field.id === "provider") {
    const exact = field.choices.filter((c) => c.aliases && value.includes(c.aliases.split("|")[0].toLowerCase()));
    if (exact.length === 1) return exact[0].value;
    if (exact.length > 1) return;
  }
  if (field.input === "title")
    return (
      raw
        .replace(field.match, " ")
        .trim()
        .replace(/^(?:(?:请|帮我|将其|将|把|改为|改成|为|叫|设为|设置为|成|到|改名为|rename|to|[:：])\s*)+/i, "")
        .trim() || undefined
    );
  if (field.input === "path") return value.includes("/") ? raw.match(/\/[^\s，。]+/)?.[0] : undefined;
  if (field.id === "sendShortcut" && /ctrl|cmd|⌘|command/i.test(value)) return "mod-enter";
  if (field.choices.some((c) => typeof c.value === "number")) {
    const n = value.match(numeric);
    if (n) {
      const unit = n[2] ?? "";
      const amount =
        Number(n[1]) *
        (/分钟|分|min/i.test(unit)
          ? 60
          : /小时|hour/i.test(unit)
            ? 3600
            : /^k$/i.test(unit)
              ? 1024
              : /^m$/i.test(unit)
                ? 1048576
                : 1);
      return field.choices.find((c) => c.value === amount || c.label.toLowerCase() === n[0])?.value;
    }
  }
  const matched = field.choices.filter((c) =>
    [c.label, ...(c.aliases?.split("|") ?? [])].some((name) => {
      const word = name.toLowerCase().trim();
      if (!word) return false;
      return /^[a-z]+$/.test(word) ? new RegExp("\\b" + word + "(?:d)?\\b", "i").test(value) : value.includes(word);
    }),
  );
  return matched.length === 1 ? matched[0].value : undefined;
}

export function parseFields(text: string, fields: Field[]) {
  if (
    forbidden.test(text) ||
    /(?:^|[，,。；])\s*(?:不要|不用|先别|别再)|(?:服务器上|远端|操作系统|nginx|docker).{0,12}(?:设置|配置|修改)/i.test(
      text,
    )
  )
    return;
  const read = query.test(text) && !/修改|改成|设为|改为|设置为/.test(text);
  if (!read && !localVerb.test(text) && !removeRoundLimit.test(text)) return;
  const edits: Edit[] = [];
  for (const part of text.split(/[，,；;。\n]|(?:并且|同时|然后)/)) {
    for (const field of fields) {
      if (!field.match.test(part)) continue;
      const next = read ? undefined : proposedValue(field, part);
      const existing = edits.find((e) => e.id === field.id);
      if (existing) {
        if (existing.next !== next) existing.next = undefined;
      } else edits.push({ id: field.id, from: field.current, next });
    }
  }
  return edits.length ? { edits, read } : undefined;
}
