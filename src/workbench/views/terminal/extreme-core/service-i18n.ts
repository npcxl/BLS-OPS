/**
 * 服务列表 / 服务详情里的**后端固定文案**翻译。
 *
 * `service-list.v1` 与 `service-detail.v1` 的标题、字段名、空状态原因由 Rust
 * 侧生成（中文常量）。它们不是用户数据，必须跟着界面语言走；但同一个字段里
 * 的容器名、镜像、路径、端口是真实数据，**绝不能**因为长得像固定词就改写。
 *
 * 因此这里只翻译"白名单里的固定值"，并且字段值还要结合字段名判断（例如
 * 「重启策略：无」→ None，而名称叫「无」的容器保持原样）。
 */
import type { ServiceListItem, ServiceStatus } from "@/api/types/agent";

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** 固定标题 / 字段名。 */
const LABEL_KEYS = new Set([
  // 分组标题
  "概览",
  "运行状态",
  "端口",
  "挂载",
  "配置",
  "日志",
  "依赖",
  // 字段名
  "资源类型",
  "命名空间",
  "资源名称",
  "集群上下文",
  "阶段",
  "副本状态",
  "创建时间",
  "镜像",
  "容器名称",
  "容器 ID",
  "工作目录",
  "重启策略",
  "健康检查",
  "来源",
  "Compose 配置",
  "Compose 项目",
  "服务名",
  "项目目录",
  "Unit",
  "说明",
  "开机自启",
  "主进程 PID",
  "Unit 定义文件",
  "Drop-in 覆写",
  "主配置",
  "站点名称",
  "域名",
  "托管方式",
  "站点状态",
  "nginx -t",
  "监听端口",
  "标识",
  "无头服务",
  "调度周期",
  "暂停状态",
  "最近调度",
  "任务统计",
  "服务类型",
  "运行模式",
  "应用版本",
  "修订版本",
  "运行级别",
  "触发服务",
  "运行方式",
  "验证来源",
  "已核验配置",
  "已记录路径",
]);

/** 固定原因 / 提示句。 */
const REASON_KEYS = new Set([
  "未声明容器端口",
  "无卷挂载",
  "环境变量与 Secret 已按安全策略隐藏，未读取额外配置",
  "未暴露宿主机端口",
  "无卷或绑定挂载",
  "安全摘要已隐藏环境变量与启动命令；可查看挂载路径中的配置文件",
  "无现成服务适配能力，仅提供只读概览",
  "该服务类型暂无结构化配置读取适配器",
  "尚未确认配置文件路径，可点击「检查」继续调查",
  "未声明",
]);

/** 只有"这个字段的取值"才翻译的固定值；避免误伤同名用户数据。 */
const VALUE_KEYS_BY_LABEL: Record<string, string[]> = {
  重启策略: ["无"],
  运行状态: ["未运行", "未知"],
  站点状态: ["已启用", "未启用"],
  "nginx -t": ["语法正常", "存在语法错误"],
  托管方式: ["容器内部", "未声明"],
  运行方式: ["待确认", "进程 · 待确认", "二进制 · 待确认", "脚本 · 待确认", "未确认"],
  说明: ["通过通用工具发现的服务，可在核实管理方式后执行操作"],
};

/** 端口展示值：没有宿主映射时的固定说明。 */
const STANDALONE_VALUE_KEYS = new Set(["仅容器内部暴露"]);

const STATUS_KEYS: Record<ServiceStatus, string> = {
  running: "运行中",
  stopped: "已停止",
  failed: "失败",
  restarting: "重启中",
  degraded: "降级",
  enabled: "已启用",
  disabled: "未启用",
  unknown: "未知",
};

/**
 * 后端标题 / 字段名 → 当前语言。
 *
 * 复合字段名（`镜像 (nginx)`、`站点配置 (shop.conf)`）拆出名称再插值，
 * 名称本身是真实数据，原样保留。
 */
export function serviceLabel(label: string | null | undefined, t: Translate): string {
  const text = (label ?? "").trim();
  if (!text) return "";
  const compound = text.match(/^(镜像|站点配置) \((.+)\)$/);
  if (compound) {
    return t(`${compound[1]} ({{name}})`, { name: compound[2] });
  }
  return LABEL_KEYS.has(text) ? t(text) : text;
}

/** 后端字段值 → 当前语言；只翻译白名单里的固定值。 */
export function serviceFieldValue(
  label: string | null | undefined,
  value: string | null | undefined,
  t: Translate,
): string {
  const text = (value ?? "").trim();
  if (!text) return "";
  if (STANDALONE_VALUE_KEYS.has(text)) return t(text);
  const allowed = VALUE_KEYS_BY_LABEL[(label ?? "").trim()];
  return allowed?.includes(text) ? t(text) : (value ?? "");
}

/** 后端 section.reason → 当前语言。 */
export function serviceReason(reason: string | null | undefined, t: Translate): string {
  const text = (reason ?? "").trim();
  if (!text) return "";
  const k8s = text.match(/^解析 Kubernetes 资源详情失败：(.*)$/s);
  if (k8s) return t("解析 Kubernetes 资源详情失败：{{error}}", { error: k8s[1] });
  return REASON_KEYS.has(text) ? t(text) : text;
}

/**
 * 状态胶囊文案。
 *
 * `statusText` 常带服务器真实数据（`Up 4 months`、`active (running)`、
 * `1/1 Ready`），保持原样；只有"和枚举同义的裸状态"以及 nginx 的中文启用
 * 状态才翻译。`managed by docker` 是后端固定句式，按插值翻译。
 */
export function serviceStatusLabel(
  status: ServiceStatus,
  statusText: string | null | undefined,
  t: Translate,
): string {
  const text = (statusText ?? "").trim();
  const managed = text.match(/^managed by (.+)$/i);
  if (managed) return t("由 {{manager}} 管理", { manager: managed[1] });
  if (!text || text.toLowerCase() === status) {
    return t(STATUS_KEYS[status] ?? "未知");
  }
  // 裸「待确认」放在状态胶囊里会被读成"整个服务不可用"：说明清楚待确认的是什么。
  if (text === "待确认" || text === "未确认") return t("运行状态待确认");
  if (text === "已启用" || text === "未启用") return t(text);
  return text;
}

/** 服务列表摘要：nginx 实例的数量句是后端固定句式，其余是数据。 */
export function serviceSummaryText(item: ServiceListItem, t: Translate): string {
  const summary = item.summary ?? "";
  const nginx = summary.match(/^(\d+) 个站点配置 · (.*)$/);
  if (nginx) {
    return t("{{n}} 个站点配置 · {{path}}", { n: nginx[1], path: nginx[2] });
  }
  return summary;
}
