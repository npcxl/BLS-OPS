import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { Incident, Watch } from "@/api/security-center";
import { ChevronRight, LoaderCircle, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Modal } from "@/components/ui/modal";
import { canReconnectWatch, dateText, label, unresolved, watchIssue, watchState, type SecurityCenterState } from "./use-security";
import { describeTarget } from "./WatchTargets";
import { SecurityIcon } from "./SecurityIcon";

const phases = {
  queued: "排队中", connecting: "重连中", challenge: "等待确认主机指纹",
  verifying: "等待采集", failed: "重连需检查",
};

export function AutoReconnect({ center, watches }: { center: SecurityCenterState; watches: Watch[] }) {
  const { t } = useTranslation();
  const { auto } = center.recovery;
  const ids = [...new Set(watches.filter(w => w.enabled && w.source !== "database" && auto.targets.has(w.serverId)).map(w => w.serverId))];
  if (!ids.length) return null;
  const available = ids.filter(id => !auto.manual?.[id]);
  const enabled = ids.filter(id => auto.approved.has(id)).length;
  const all = enabled > 0 && enabled === ids.length;
  const help = available.length ? t("对当前范围内的 {{n}} 台服务器生效。SSH 断开后最多尝试 3 次，认证失败或主动断开后停止。", { n: available.length })
    : t("已主动断开，请先手动连接服务器。");
  return <Button size="xs" aria-label={t("自动重连")} aria-pressed={all ? true : enabled ? "mixed" : false}
    disabled={!available.length || (!all && !!center.error)} title={help}
    className="gap-1.5 aria-pressed:bg-fg/[0.07] aria-pressed:text-fg"
    onClick={() => auto.toggle(available, enabled < available.length)}>
    <span aria-hidden className={"flex h-3.5 w-6 shrink-0 items-center rounded-full p-0.5 " + (all ? "bg-fg" : "bg-fg/25")}>
      <span className={"size-2.5 rounded-full bg-surface-1 transition-transform " + (all ? "translate-x-2.5" : enabled ? "translate-x-1" : "")} />
    </span>
    {t("自动重连")}{ids.length > 1 && <span className="tabular-nums opacity-70">{enabled}/{ids.length}</span>}
  </Button>;
}

export function ReconnectStatus({ center, serverId }: { center: SecurityCenterState; serverId: string }) {
  const { t } = useTranslation();
  const item = center.recovery.attempts.get(serverId);
  if (!item) return null;
  return <span className={"inline-flex items-center gap-1.5 text-12 " +
    (item.phase === "failed" ? "text-warning" : "text-fg-muted")}>
    {item.phase === "failed" ? <SecurityIcon kind="service" size={16} /> : <LoaderCircle size={14} className="motion-safe:animate-spin" />}
    {item.retryAt && center.recovery.auto.approved.has(serverId) ? t("等待自动重连") : t(phases[item.phase])}
    {item.automatic && item.phase !== "verifying" && <span>{item.automatic}/3</span>}
  </span>;
}

export function WatchRecovery({ center, watches, name, connectionsOnly = false }: {
  center: SecurityCenterState; watches: Watch[]; name: (id: string) => string; connectionsOnly?: boolean;
}) {
  const { t } = useTranslation();
  const [report, setReport] = useState(false);
  const { busy, attempts, reconnect } = center.recovery;
  const waiting = watches.filter(canReconnectWatch);
  const servers = [...new Set(waiting.map(w => w.serverId))];
  const failed = servers.filter(id => attempts.get(id)?.phase === "failed");
  const ready = servers.filter(id => !attempts.has(id) || attempts.get(id)?.phase === "failed");
  const verifying = servers.filter(id => attempts.get(id)?.phase === "verifying").length;
  const reviewing = watches.filter(w => watchState(w) === "review" && !(canReconnectWatch(w) && failed.includes(w.serverId)));
  const abnormal = watches.filter(w => watchState(w) === "abnormal");
  const scoped = new Map(watches.filter(w => w.enabled).map(w => [w.id, w]));
  const events = new Map<string, Incident[]>();
  for (const incident of center.data.incidents) {
    if (incident.signal === "collection_disconnected" || !unresolved(incident) ||
        scoped.get(incident.watchId)?.serverId !== incident.serverId) continue;
    const list = events.get(incident.watchId) ?? [];
    list.push(incident);
    events.set(incident.watchId, list);
  }
  const incidentOnly = watches.filter(w => events.has(w.id) && !reviewing.includes(w) && !abnormal.includes(w));
  const count = failed.length + reviewing.length + abnormal.length + incidentOnly.length;
  const canConnect = servers.length > 0;
  if (!canConnect && (connectionsOnly || !count) && !report) return null;

  const reconnectButton = canConnect && (ready.length > 0 || busy) && (
    <Button variant="contrast" size="sm" disabled={busy}
      title={ready.map(name).join("、")} onClick={() => { setReport(false); void reconnect(ready); }}>
      <RefreshCw size={13} className={busy ? "motion-safe:animate-spin" : ""} />
      {busy ? t("重连中") : failed.length === ready.length ? t("重试失败项") : t("一键重连")}
    </Button>
  );

  function issues(title: string, rows: Watch[]) {
    if (!rows.length) return null;
    return <section className="space-y-1">
      <h3 className="text-13 font-semibold">{title} · {rows.length}</h3>
      {rows.map(w => <button type="button" key={w.id} onClick={() => { setReport(false); center.select(w.id); }}
        className="flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-2 text-left hover:bg-fg/[0.04]">
        <SecurityIcon kind={w.source} small />
        <span className="min-w-0 flex-1">
          <span className="block break-words text-13 font-medium">{name(w.serverId)} · {label(w.source)}</span>
          <span className="block break-all text-12 text-fg-muted">{describeTarget(w.source, w.path)}</span>
          {watchState(w) === "review" && <span className="block break-words text-12 leading-5 text-warning">{watchIssue(w)}</span>}
          {watchState(w) === "abnormal" && <span className="block text-12 text-warning">{t("异常 {{n}}", { n: w.faults ?? 0 })}</span>}
          {events.get(w.id)?.slice(0, 3).map(item => <span key={item.id} className="block break-words text-12 leading-5">
            <span className="text-warning">P{item.severity} · {label(item.signal)}</span>
            {item.site && " · " + item.site} · {dateText(item.lastSeen)}
          </span>)}
          {(events.get(w.id)?.length ?? 0) > 3 && <span className="text-12 text-fg-muted">{t("未解决")} · {events.get(w.id)?.length}</span>}
        </span>
        <ChevronRight size={14} className="text-fg-muted" />
      </button>)}
    </section>;
  }
  return <>
    <div className="flex min-w-0 flex-wrap items-center gap-2">
      {canConnect && <div className="flex min-w-0 flex-wrap items-center gap-2 text-12 text-fg-muted" role="status">
        <SecurityIcon kind="server" size={18} />
        <span>{t("{{n}} 台服务器 · {{tasks}} 项值守等待采集", { n: servers.length, tasks: waiting.length })}</span>
        {verifying > 0 && <span>{t("SSH 已连接 {{n}} 台", { n: verifying })}</span>}
      </div>}
      {count > 0 && (!connectionsOnly || failed.length > 0) && <Button size="xs" className="text-warning" aria-label={t("异常报告")} onClick={() => setReport(true)}>
        <SecurityIcon kind="service" size={16} />{t("异常报告")} · {count}
      </Button>}
      {reconnectButton}
    </div>
    {report && <Modal open width={560} title={t("异常报告")} onClose={() => setReport(false)}>
      <div className="flex flex-col gap-4 pb-2 text-13">
        {reconnectButton && <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-12 text-fg-muted">{t("{{n}} 台服务器 · {{tasks}} 项值守等待采集", { n: servers.length, tasks: waiting.length })}</span>
          {reconnectButton}
        </div>}
        {!count && <p role="status">{busy ? t("重连中") : t("暂无待处理异常")}</p>}
        {!!failed.length && <section>
          <h3 className="mb-1 font-semibold">{t("连接异常")} · {failed.length}</h3>
          <p className="mb-2 text-12 leading-5 text-fg-muted">{t("仅反映 OPS 连接状态，服务器是否在线尚未确认。")}</p>
          {failed.map(id => <div key={id} className="flex items-center gap-3 border-t border-fg/[0.07] py-2">
            <div className="min-w-0 flex-1">
              <p className="break-words font-medium">{name(id)} · {t("{{n}} 项值守", { n: waiting.filter(w => w.serverId === id).length })}</p>
              <p className="break-words text-12 leading-5 text-warning">{attempts.get(id)?.reason}</p>
            </div>
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => { setReport(false); void reconnect([id]); }}>{t("重试")}</Button>
          </div>)}
        </section>}
        {issues(t("采集异常"), reviewing)}
        {issues(t("服务异常"), abnormal)}
        {issues(t("未解决安全事件"), incidentOnly)}
      </div>
    </Modal>}
  </>;
}
