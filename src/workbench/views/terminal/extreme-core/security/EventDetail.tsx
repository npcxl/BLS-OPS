import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type Incident } from "@/api/security-center";
import { Check, ChevronRight, Clock, Copy, MessageSquare, MoreHorizontal } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { cn } from "@/lib/cn";
import { useExtremeStore } from "@/stores/extreme-store";
import { SecurityIcon } from "./SecurityIcon";
import { EventLocation } from "./EventLocation";
import { Assessment, EventStatistics, incidentSeries } from "./EventStatistics";
import { MailPreview } from "./MailPreview";
import { dateText, label, unresolved, type SecurityCenterState } from "./use-security";
import { describeTarget, isService } from "./WatchTargets";

function Value({ text, action }: { text: string; action: string }) {
  return <span className="inline-flex max-w-full items-center gap-1">
    <span className="min-w-0 select-text break-all">{text}</span>
    <Tooltip label={action}>
      <Button size="xs" className="w-6 p-0 text-fg-muted" aria-label={action}
        onClick={() => void copyTextWithFeedback(text)}><Copy size={13} /></Button>
    </Tooltip>
  </span>;
}

function Evidence({ item }: { item: Incident }) {
  const { t } = useTranslation();
  return <details className="group/evidence border-t border-fg/[0.08]">
    <summary className="flex cursor-pointer list-none items-center gap-2 py-4 font-medium [&::-webkit-details-marker]:hidden">
      <SecurityIcon kind="evidence" small />{t("证据时间线")}
      <span className="text-12 font-normal tabular-nums text-fg-muted">{t("{{n}} 条记录", { n: item.evidence.length })}</span>
      <ChevronRight size={14} className="ml-auto mr-2 text-fg-muted transition-transform group-open/evidence:rotate-90" />
    </summary>
    <div className="pb-4 pl-7 text-12 leading-6">
      <div className="flex flex-wrap items-center gap-x-3 text-fg-muted">
        {t("事件编号")}<Value text={item.id} action={t("复制事件编号")} />
      </div>
      <ol className="max-h-64 overflow-auto">
        {item.evidence.slice().reverse().map((point, index) => <li key={index}
          className="mt-2 flex flex-wrap items-baseline gap-x-4 border-l-2 border-fg/15 pl-3">
          <span className="tabular-nums">{t("采集于 {{time}}", { time: dateText(point.at) })}</span>
          <span>{t("至少 {{n}} 次", { n: point.total })}</span>
          {point.slot > 0 && dateText(point.slot * 1000) !== dateText(point.at) &&
            <span className="text-fg-muted">{t("统计时间")} · {dateText(point.slot * 1000)}</span>}
          {point.reference && <span className="select-text break-all font-mono text-fg-muted">{point.reference}</span>}
        </li>)}
      </ol>
    </div>
  </details>;
}

export function EventDetail({ item, center, onChat, serverName }: {
  item: Incident; center: SecurityCenterState; onChat: (entry: Incident) => void; serverName: string;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const menu = useContextMenu();
  const canChat = useExtremeStore(s => s.serverId === item.serverId || s.workspaces.some(w => w.serverId === item.serverId));
  const source = center.data.watches.find(w => w.id === item.watchId && w.serverId === item.serverId);
  const active = unresolved(item);
  const disconnected = item.signal === "collection_disconnected";
  const series = incidentSeries(item.evidence);
  const showStats = !disconnected && (item.baseline > 0 || series.length >= 3);
  const muted = item.mutedUntil > Date.now();
  const [delivery, ...channel] = (item.delivery || "").trim().split(/\s+/);
  const change = async (action: string) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try { await securityApi.action(item.id, action); await center.refresh(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
    finally { setBusy(false); }
  };
  const canAnalyze = source?.enabled && source.ai && center.data.model;
  const analyzing = ["running", "queued"].includes(item.aiState);
  const target = [item.site, item.route === "other" ? "" : item.route].filter(Boolean).join(" ");
  const first = dateText(item.firstSeen);
  const last = dateText(item.lastSeen);
  const time = first !== "—" && first !== last ? first + " – " + last : last;
  const actions: ContextMenuItem[] = [
    { label: muted ? t("恢复提醒") : t("静默 1 小时"), icon: Clock, onSelect: () => void change(muted ? "unmute" : "mute") },
    { label: t("标记为误报"), onSelect: () => void change("false_positive") },
    { separator: true },
    { label: t("关闭事件"), icon: Check, onSelect: () => void change("closed") },
  ];
  const dbEvent = item.signal.startsWith("database_");
  const origin = source?.database?.engine ?? (source && describeTarget(source.source, source.path));
  return <article className="min-w-0 break-words pt-5 motion-safe:animate-[ops-fade_140ms_ease-out]">
    <header className="flex flex-wrap items-center gap-x-4 gap-y-3">
      <div className="mr-auto flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-2">
        <span className="text-teal-600 dark:text-teal-400"><SecurityIcon kind={item.signal} size={30} /></span>
        <h1 className="text-[21px] font-semibold leading-tight tracking-tight">{label(item.signal)}</h1>
        <span className={cn("rounded-md px-1.5 py-0.5 text-11 font-semibold tabular-nums",
          item.severity === 1 ? "bg-danger/10 text-danger" : item.severity === 2
            ? "bg-warning/10 text-warning" : "bg-sky-500/10 text-sky-700 dark:text-sky-300")}>P{item.severity}</span>
        <span role="status" className="inline-flex items-center gap-1.5 text-12 text-fg-muted">
          <span className={cn("size-1.5 rounded-full", active ? muted ? "bg-fg-muted" : "bg-warning" : "bg-success")} />
          {label(item.status)}{muted && " · " + t("静默至") + " " + dateText(item.mutedUntil)}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        {item.status === "open" && <Button disabled={busy} variant="secondary" onClick={() => void change("ack")}>{t("认领")}</Button>}
        {!active && <Button disabled={busy} variant="secondary" onClick={() => void change("open")}>{t("重新打开")}</Button>}
        {dbEvent ? null : canChat ? <Button variant="contrast" onClick={() => onChat(item)}>
          <MessageSquare size={14} />{t("加入对话")}</Button> :
          <span className="text-12 text-fg-muted">{t("此服务器暂无可用对话")}</span>}
        {active && <Tooltip label={t("更多操作")}><Button disabled={busy} aria-label={t("更多操作")} aria-haspopup="menu"
          className="w-[30px] p-0" onClick={e => {
            const rect = e.currentTarget.getBoundingClientRect();
            menu.openAt(Math.max(8, rect.right - 184), rect.bottom + 4, actions);
          }}><MoreHorizontal size={17} /></Button></Tooltip>}
      </div>
    </header>
    <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-13 text-fg-muted">
      <span className="inline-flex min-w-0 items-center gap-1.5 break-all font-medium text-fg">
        <SecurityIcon kind={dbEvent ? "database" : "server"} size={17} />{serverName}
      </span>
      <span className="text-fg-subtle">·</span><span className="tabular-nums">{time}</span>
      {!showStats && <>
        <span className="text-fg-subtle">·</span>{t("至少 {{n}} 次", { n: item.count })}
      </>}
    </div>
    {error && <p className="mt-3 text-12 text-danger" role="alert">{error}</p>}

    <dl className="mt-5 grid gap-x-6 gap-y-4 rounded-2xl bg-gradient-to-r from-teal-500/[0.07] to-sky-500/[0.045] px-5 py-4 leading-5 [grid-template-columns:repeat(auto-fit,minmax(min(100%,175px),1fr))]">
      {!!item.ip && <>
        <div className="min-w-0">
          <dt className="flex flex-wrap items-center gap-x-2 text-12 text-fg-muted">
            {t("来源 IP")}
            {item.basis && <span className="rounded bg-fg/[0.05] px-1.5 text-11">{label(item.basis)}</span>}
          </dt>
          <dd className="mt-1 font-mono text-14 font-medium leading-6">
            <Value text={item.ip} action={t("复制 IP")} />
          </dd>
        </div>
        <EventLocation ip={item.ip} />
      </>}
      {item.signal === "database_collection" && <div><dt className="text-12 text-fg-muted">{t("数据库采集失败")}</dt><dd>{t("采集连续失败，数据库状态未知，请检查连接和权限。")}</dd></div>}
      {item.signal === "database_threshold" && <div><dt className="text-12 text-fg-muted">{t("最近超限读数")}</dt>
        <dd className="mt-1 font-medium tabular-nums">{item.evidence[item.evidence.length - 1]?.reference ?? "—"}</dd></div>}
      {!!target && <div className="min-w-0">
        <dt className="text-12 text-fg-muted">{t(dbEvent ? "指标" : source && isService(source.source) ? "异常对象" : "访问目标")}</dt>
        <dd className="mt-1 select-text break-all leading-6">{dbEvent ? t(target) : target}</dd>
      </div>}
      <div className="min-w-0">
        <dt className="text-12 text-fg-muted">{t("采集来源")}</dt>
        <dd className="mt-1 font-mono text-13 leading-6">{origin ? <Value text={origin} action={t("复制采集来源")} /> : t("原订阅已移除")}</dd>
      </div>
    </dl>
    {showStats && <EventStatistics item={item} series={series} />}

    {disconnected ? <p className="py-5 text-13 leading-6 text-fg-muted">{t("历史记录仅表示 OPS 当时未能读取日志，无法据此判断服务器是否离线。此类中断和恢复不再发送通知。")}</p> :
      <section className="py-5">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-ai"><SecurityIcon kind="analysis" small /></span><h2 className="mr-auto text-14 font-semibold">{t("AI 研判")}</h2>
          {canAnalyze ? <Button size="sm" variant="secondary" disabled={busy || analyzing}
            onClick={() => void change("analyze")}>{analyzing ? label(item.aiState) : t("请求研判")}</Button> :
            source && <Button size="sm" variant="secondary" onClick={() => center.edit(source)}>{t("值守设置")}</Button>}
        </div>
        <div className="mt-2 text-13 leading-6">
          {item.assessment && <Assessment text={item.assessment} signal={item.signal} />}
          {item.aiState && item.aiState !== "done" && !analyzing && <p role="status" className="text-warning">{label(item.aiState)}</p>}
          {!canAnalyze && source && <p className="text-fg-muted">
            {!source.enabled ? t("此来源已暂停") : !source.ai ? t("此来源未授权 AI") : t("请先设置默认 AI 模型")}
          </p>}
          {item.assessment ? <p className="mt-4 text-12 text-fg-muted">{t("统计和模型判断不能单独证明入侵成功，请核对原始证据。")}</p> :
            canAnalyze && !analyzing && <p className="text-fg-muted">{t("请求后将使用 {{model}} 分析脱敏事件数据。", { model: center.data.model })}</p>}
        </div>
      </section>}
    <Evidence item={item} />
    {!disconnected && <div className="flex flex-wrap items-center gap-2 border-t border-fg/[0.08] py-3.5">
      <SecurityIcon kind="notifications" small /><span className="font-medium">{t("最近投递")}</span>
      <span className="mr-auto min-w-0 break-words text-12 text-fg-muted">
        {delivery ? [label(delivery), channel.join(" ")].filter(Boolean).join(" · ") : t("未触发")}
      </span>
      <MailPreview incidentId={item.id} />
    </div>}
    <ContextMenu {...menu.props} title={t("更多操作")} />
  </article>;
}
