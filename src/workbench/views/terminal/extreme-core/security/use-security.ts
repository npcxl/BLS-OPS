import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { securityApi, type Incident, type SecuritySnapshot, type Watch } from "@/api/security-center";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWatchReconnect } from "./use-watch-reconnect";
import type { SecurityScope } from "./SecurityTypes";
import { isService } from "./WatchTargets";
import { useSessionStore } from "@/stores/session-store";

export type SecurityTab = "events" | "watch" | "mail" | "audit";
const labels: Record<string, string> = {
  firewall: "内核与防火墙",
  audit: "Linux 账号审计",
  nginx: "Nginx / OpenResty",
  docker: "Docker 容器",
  kubernetes: "Kubernetes Pod",
  nodes: "Kubernetes 节点",
  systemd: "系统服务",
  http_flood: "疑似 HTTP DoS 流量",
  distributed_flood: "疑似分布式 HTTP 洪峰",
  syn_flood: "内核提示 SYN 队列压力",
  port_scan: "疑似多端口探测",
  account_change: "账号或用户组变更",
  ssh_after_failures: "SSH 多次失败后登录成功",
  waf_rce: "WAF 提示疑似命令执行",
  waf_file: "WAF 提示疑似文件包含",
  waf_xss: "WAF 提示疑似跨站脚本",
  waf_ssrf: "WAF 提示疑似服务端请求伪造",
  nginx_inactive: "网关服务未运行",
  systemd_inactive: "系统服务未运行",
  container_unstable: "容器重启中或已失效",
  container_unhealthy: "容器健康检查失败",
  container_stopped: "指定容器已停止",
  container_exit: "容器异常退出",
  node_not_ready: "集群节点未就绪",
  pod_crashloop: "Pod 反复崩溃",
  pod_image_pull: "Pod 镜像拉取失败",
  pod_failed: "Pod 运行异常",
  waf: "ModSecurity 审计日志", waf_suspected: "WAF 发现可疑访问",
  sqli_suspected: "WAF 提示疑似 SQL 注入", sqli_blocked: "WAF 已拦截疑似 SQL 注入",
  waf_blocked: "WAF 拦截请求", authentication_required: "接口要求身份验证",
  access_denied: "接口拒绝访问", rate_limit_rejected: "网关限流拒绝",
  too_many_requests: "请求过多", server_error: "服务端错误", service_failure: "服务异常日志",
  database: "数据库值守", database_watch: "保存数据库值守", database_threshold: "数据库指标超限", database_collection: "数据库采集失败",
  ssh_failure: "SSH 认证失败", collection_gap: "日志存在缺口", collection_disconnected: "OPS 日志采集中断",
  collection_pressure: "采集内存紧张", collection_sampled: "采集超出预算", collection_error: "采集器异常",
  open: "待处理", ack: "已认领", false_positive: "误报", closed: "已关闭", recovered: "已恢复",
  queued: "排队中", accepted: "已受理", failed: "投递失败", merged: "已合并提醒",
  sending: "发送中", unknown: "投递状态未知", cancelled: "已取消", running: "正在研判",
  direct: "直连", unverified: "来源未经核实", trusted_proxy: "可信代理配置",
  lua: "Lua 安全事件", access: "网关访问日志", auth: "SSH 认证日志", service: "服务错误日志",
  log_access: "日志访问授权", install: "安装采集器", uninstall: "撤回采集器", inspect: "立即巡检", watch: "保存值守", retry: "重试采集",
  ai: "AI 研判", analyze: "请求研判", pause: "暂停", remove: "移除", mute: "静默", unmute: "恢复提醒",
  mail: "邮件配置",
};
export const label = (key: string) => labels[key] ? i18n.t(labels[key]) : key;
const validTimestamp = (time: number) => Number.isSafeInteger(time) && time > 0 && time <= 8.64e15;
export const dateText = (time: number) => validTimestamp(time) ? new Date(time).toLocaleString(i18n.language, {
  month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
}) : "—";
export const unresolved = (item: Incident) => item.status === "open" || item.status === "ack";
export function recentWatchSample(time: number) {
  const age = Date.now() - time;
  return validTimestamp(time) && age >= 0 && age <= 90_000;
}

// Stored wall-clock samples can be ahead of the local clock after a rollback.
// Zero is the database sentinel for a missing read or event.
export function watchTimeIssue(watch: Watch) {
  const now = Date.now();
  for (const time of [watch.lastRead, watch.lastEvent, watch.lastLogAt ?? 0]) {
    if (time === 0) continue;
    if (!validTimestamp(time)) return "采集时间无效";
    if (time > now) return "采集时间晚于当前时间";
  }
  return "";
}

export const needsReview = (watch: Watch) =>
  !!watch.enabled && (!!watch.issue || !recentWatchSample(watch.lastRead) || !!watchTimeIssue(watch) ||
    (isService(watch.source) && !(watch.faults && watch.faults > 0) && (!watch.checked || watch.faults == null)));
export const watchStates = {
  active: "值守中", abnormal: "观测异常", waiting: "等待 SSH", pending: "等待审计数据", review: "需检查", paused: "已暂停",
} as const;

function waitingForSsh(watch: Watch) {
  // Include messages saved before the first poll after upgrading.
  return watch.source !== "database" && ["ops_ssh_waiting", "请先连接目标服务器", "SSH 连接已断开"].includes(watch.issue);
}

function sshInterrupted(watch: Watch) {
  return watch.issue === "SSH 执行中断，结果未确认" || watch.issue === "OPS 未收到 SSH 执行结果，服务器状态未确认";
}

// An interrupted command warrants a connection check, but is not evidence
// that the session is gone. Keep the review state until a real poll succeeds.
export function canReconnectWatch(watch: Watch) {
  return !!watch.enabled && watch.source !== "database" && !watch.serverId.startsWith("db:") &&
    (waitingForSsh(watch) || sshInterrupted(watch));
}

export function watchState(watch: Watch): keyof typeof watchStates {
  if (!watch.enabled) return "paused";
  if (waitingForSsh(watch)) return "waiting";
  // A clock problem invalidates freshness, not an already observed fault.
  if (!watch.issue && (watch.faults ?? 0) > 0 && watchTimeIssue(watch)) return "abnormal";
  if (needsReview(watch)) return "review";
  if (watch.source === "waf" && !watch.wafReady) return "pending";
  return (watch.faults ?? 0) > 0 ? "abnormal" : "active";
}

export function databaseIssue(cause: unknown) {
  const text = cause instanceof Error ? cause.message : String(cause);
  const suffix = "（已尝试 3 次）";
  return text.endsWith(suffix) ? i18n.t(text.slice(0, -suffix.length)) + i18n.t(suffix) : i18n.t(text);
}

export function watchIssue(watch: Watch) {
  if (waitingForSsh(watch)) {
    return i18n.t("OPS 当前没有可用的 SSH 会话。服务器是否在线尚未确认，重新连接后将自动继续采集。");
  }
  if (sshInterrupted(watch)) {
    return i18n.t("OPS 未收到 SSH 执行结果，服务器状态未确认");
  }
  const timeIssue = watchTimeIssue(watch);
  if (timeIssue && !watch.issue) return i18n.t(timeIssue);
  if (watch.source === "database") return databaseIssue(watch.issue || "数据库采样已过期，请检查连接。");
  return watch.issue || i18n.t("OPS 最近未读到日志，服务器状态未确认。请检查 SSH 连接和日志权限。");
}

function sessionFor(server: string, work: ReturnType<typeof useExtremeStore.getState>,
  sessions: ReturnType<typeof useSessionStore.getState>["sessions"]) {
  return (work.serverId === server && work.sessionId) || work.connections[server]?.sessionId ||
    Object.values(sessions).find(v => v.serverId === server && v.status === "connected")?.sessionId || "";
}

export const currentSession = (server: string) =>
  sessionFor(server, useExtremeStore.getState(), useSessionStore.getState().sessions);

export function useWatchSession(server: string) {
  const sessions = useSessionStore(s => s.sessions);
  return useExtremeStore(s => sessionFor(server, s, sessions));
}
export function useWatchConnection(server: string) {
  return !!useWatchSession(server);
}

// This shortcut opens a form only. Saving still requires separate confirmation.
export function wantsWatch(text: string) {
  return /^(?:(?:请)?(?:帮我)?(?:开启|启用|新建|启动)(?:服务器)?安全值守|(?:please )?(?:start|enable) security watch)[。！!]?$/i.test(text.trim());
}

export function useSecurityCenter(visible: boolean, chatReconnecting: string | null = null) {
  // 本地视图获取成功的时间与数据一起更新，远端采集时间仍以每条值守的记录为准。
  const [{ data, lastRefreshAt, error }, setSnapshot] = useState<{
    data: SecuritySnapshot; lastRefreshAt: number | null; error: string;
  }>({
    data: { watches: [], incidents: [], history: [], mail: null, model: null },
    lastRefreshAt: null, error: "",
  });
  const ready = lastRefreshAt !== null;
  const [server, setServer] = useState("");
  const [scope, setScope] = useState<SecurityScope>("all");
  const [tab, setTab] = useState<SecurityTab>("watch");
  const [selected, select] = useState<string | null>(null);
  const [editing, edit] = useState<Watch | "new" | null>(null);
  const [request, setRequest] = useState("");
  const acceptRequest = useRef<(() => void) | undefined>(undefined);
  const seq = useRef(0);
  const refresh = useCallback(async () => {
    const token = ++seq.current;
    try {
      const rows = await securityApi.snapshot();
      if (!Array.isArray(rows?.watches) || !Array.isArray(rows.incidents) || !Array.isArray(rows.history)) {
        throw new Error(i18n.t("无法读取安全中心数据"));
      }
      if (token === seq.current) {
        setSnapshot({ data: rows, lastRefreshAt: Date.now(), error: "" });
        return true;
      }
    } catch (cause) {
      if (token === seq.current) {
        const message = String(cause).trim() || i18n.t("无法读取安全中心数据");
        setSnapshot(previous => ({ ...previous, error: message }));
      }
    }
    return false;
  }, []);
  useEffect(() => {
    let alive = true;
    void refresh();
    const timer = window.setInterval(refresh, visible ? 7000 : 60000);
    const sub = listen<string>("security-changed", () => {
      if (!alive) return;
      void refresh();
    }).catch(() => null);
    return () => { alive = false; window.clearInterval(timer); void sub.then((unlisten) => unlisten?.()); };
  }, [refresh, visible]);
  function show(intent = "", onSaved?: () => void) {
    const id = useExtremeStore.getState().serverId ?? "";
    acceptRequest.current = onSaved;
    setScope(intent ? "server" : "all");
    setServer(intent ? id : "");
    setTab("watch");
    select(null);
    edit(intent ? "new" : null);
    setRequest(intent);
    void refresh();
  }
  function saved(id: string, type: "database" | "server" = "server") {
    setScope(old => old === "all" ? old : type);
    if (type === "server" && server.startsWith("db:")) setServer(old => old.startsWith("db:") ? "" : old);
    if (request) acceptRequest.current?.();
    acceptRequest.current = undefined;
    setRequest("");
    edit(null);
    select(id);
    setTab("watch");
  }
  const reconnectable = useMemo(() => data.watches.filter(canReconnectWatch), [data.watches]);
  const recovery = useWatchReconnect(reconnectable, refresh, data.watches, ready && !error, chatReconnecting);
  return { data, ready, lastRefreshAt, refresh, recovery, error, scope, setScope, server, setServer, tab, setTab, request, setRequest, show, saved,
    selected, select, editing, edit };
}
export type SecurityCenterState = ReturnType<typeof useSecurityCenter>;
