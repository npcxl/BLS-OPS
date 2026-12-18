import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { securityApi, type Incident, type SecuritySnapshot, type Watch } from "@/api/security-center";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";

export type SecurityTab = "events" | "watch" | "mail" | "audit";
const labels: Record<string, string> = {
  waf: "ModSecurity 审计日志", waf_suspected: "WAF 发现可疑访问",
  sqli_suspected: "WAF 提示疑似 SQL 注入", sqli_blocked: "WAF 已拦截疑似 SQL 注入",
  waf_blocked: "WAF 拦截请求", authentication_required: "接口要求身份验证",
  access_denied: "接口拒绝访问", rate_limit_rejected: "网关限流拒绝",
  too_many_requests: "请求过多", server_error: "服务端错误", service_failure: "服务异常日志",
  ssh_failure: "SSH 认证失败", collection_gap: "日志存在缺口", collection_disconnected: "采集连接中断",
  collection_pressure: "采集内存紧张", collection_sampled: "采集超出预算", collection_error: "采集器异常",
  open: "待处理", ack: "已认领", false_positive: "误报", closed: "已关闭", recovered: "采集已恢复",
  queued: "排队中", accepted: "已受理", failed: "投递失败", merged: "已合并提醒",
  sending: "发送中", unknown: "投递状态未知", cancelled: "已取消", running: "正在研判",
  direct: "直连", unverified: "来源未经核实", trusted_proxy: "可信代理配置",
  lua: "Lua 安全事件", access: "网关访问日志", auth: "SSH 认证日志", service: "服务错误日志",
  install: "安装采集器", uninstall: "撤回采集器", inspect: "立即巡检", watch: "保存值守",
  ai: "AI 研判", analyze: "请求研判", pause: "暂停", remove: "移除", mute: "静默", unmute: "恢复提醒",
  mail: "邮件配置",
};
export const label = (key: string) => labels[key] ? i18n.t(labels[key]) : key;
export const dateText = (time: number) => time ? new Date(time).toLocaleString(i18n.language, {
  month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
}) : "—";
export const unresolved = (item: Incident) => item.status === "open" || item.status === "ack";
export const needsReview = (watch: Watch) =>
  !!watch.enabled && (!!watch.issue || !watch.lastRead || Date.now() - watch.lastRead > 90_000);
export function useWatchConnection(server: string) {
  const work = useExtremeStore((s) => !!s.connections[server]?.sessionId || (s.serverId === server && !!s.sessionId));
  const session = useSessionStore((s) => Object.values(s.sessions).some((v) => v.serverId === server && v.status === "connected"));
  return work || session;
}
export function wantsWatch(text: string) {
  return !/^(取消|停止|删除|暂停|不要|如何|怎么)|[?？]$/.test(text.trim()) &&
    /(监听|值守|持续监[控测]|持续关注|开启安全|安全中心|持续观察|持续检查|security watch)/i.test(text) &&
    /(安全|攻击|告警|异常|注入|登录|可疑|入侵|防护|security)/i.test(text);
}

export function useSecurityCenter(visible: boolean) {
  const [data, setData] = useState<SecuritySnapshot>({ watches: [], incidents: [], history: [], mail: null, model: null });
  const [error, setError] = useState("");
  const [ready, setReady] = useState(false);
  const [server, setServer] = useState("");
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
      if (token === seq.current) { setData(rows); setReady(true); setError(""); }
    } catch (cause) {
      if (token === seq.current) setError(String(cause));
    }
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
    setServer(intent ? id : "");
    setTab("watch");
    select(null);
    edit(intent ? "new" : null);
    setRequest(intent);
    void refresh();
  }
  function saved(id: string) {
    if (request) acceptRequest.current?.();
    acceptRequest.current = undefined;
    setRequest("");
    edit(null);
    select(id);
    setTab("watch");
  }
  return { data, ready, refresh, error, server, setServer, tab, setTab, request, setRequest, show, saved,
    selected, select, editing, edit };
}
export type SecurityCenterState = ReturnType<typeof useSecurityCenter>;
