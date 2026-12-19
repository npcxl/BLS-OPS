import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type Incident, type ScanResult, type Watch } from "@/api/security-center";
import { ChevronRight, Clock, Copy, Pause, Pencil, Play, Trash2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { SearchField } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { cn } from "@/lib/cn";
import { dateText, label, needsReview, recentWatchSample, unresolved, useWatchConnection, watchIssue, watchState, watchStates, watchTimeIssue, type SecurityCenterState } from "./use-security";
import { useDomainStore } from "@/stores/domain-store";
import { enterExtremeForServer } from "../enter-extreme";
import { SecurityIcon } from "./SecurityIcon";
import { describeTarget, isService, presets } from "./WatchTargets";
import { ReconnectStatus, WatchRecovery } from "./WatchRecovery";
import { EventDetail } from "./EventDetail";

// A successful poll can read zero lines. The snapshot reports matching events,
// not line counts, so a quiet log has unknown activity, not a proven outage.
function coverageGap(watch: Watch, state: keyof typeof watchStates) {
  if (state === "paused") return "";
  if (state === "waiting" || state === "pending") return watchStates[state];
  const timeIssue = watchTimeIssue(watch);
  if (timeIssue) return timeIssue;
  if (state === "review") {
    if (!watch.lastRead) return "尚无采集记录";
    if (!recentWatchSample(watch.lastRead)) return "采集已过期";
    if (isService(watch.source) && watch.checked === 0 && !watch.issue) return "未检查到对象";
    return "采集未确认";
  }
  if (state === "active" && !isService(watch.source) &&
      (!recentWatchSample(watch.lastEvent) || watch.lastEvent > watch.lastRead)) return "新日志未确认";
  return "";
}

type GapReason = ReturnType<typeof coverageGap>;
const filters = { all: "全部", ...watchStates };
export type WatchFilter = keyof typeof filters | { gap: GapReason };
type WatchRow = { watch: Watch; state: keyof typeof watchStates; gap: GapReason };

function Status({ watch, state = watchState(watch), gap = coverageGap(watch, state) }: { watch: Watch } & Partial<WatchRow>) {
  const { t } = useTranslation();
  const warning = state === "review" || state === "abnormal";
  return <span className={cn("inline-flex items-center gap-1.5 whitespace-nowrap text-12", warning ? "text-warning" : "text-fg-muted")}>
    {warning ? <SecurityIcon kind="service" size={16} /> : gap ? <Clock size={14} aria-hidden="true" /> :
      state === "paused" ? <Pause size={13} aria-hidden="true" /> : <span className="size-1.5 rounded-full bg-success" />}
    {t(watchStates[state])}
    {gap && gap !== watchStates[state] && <> · {t(gap)}</>}
  </span>;
}

type Props = { center: SecurityCenterState; name: (id: string) => string };

export function WatchList({ center, watches, name, hasServers, create, query, setQuery, filter, setFilter }: Props & {
  watches: Watch[]; hasServers: boolean; create: () => void;
  query: string; setQuery: (v: string) => void; filter: WatchFilter; setFilter: (v: WatchFilter) => void;
}) {
  const { t } = useTranslation();
  // Keep the untranslated reason across polls, searches and language changes.
  const gapReason = typeof filter === "object" ? filter.gap : null;
  const gapCounts = new Map<GapReason, number>([["", 0]]);
  const needle = query.trim().toLowerCase();
  const matching = watches.filter(w => [name(w.serverId), label(w.source), w.path].join(" ").toLowerCase().includes(needle));
  const totals = new Map<string, number>([["all", matching.length]]);
  const items: WatchRow[] = [];
  let gaps = 0;
  let confirmed = 0;
  let overlap = false;
  for (const watch of matching) {
    const state = watchState(watch);
    totals.set(state, (totals.get(state) ?? 0) + 1);
    const gap = coverageGap(watch, state);
    if (gap) {
      gaps++;
      if (state === "abnormal") overlap = true;
      gapCounts.set(gap, (gapCounts.get(gap) ?? 0) + 1);
    } else if (state === "active") confirmed++;
    if (filter === "all" || state === filter || (gapReason !== null && gap && (!gapReason || gap === gapReason)))
      items.push({ watch, state, gap });
  }
  gapCounts.set("", gaps);
  if (gapReason && !gapCounts.has(gapReason)) gapCounts.set(gapReason, 0);
  const paused = totals.get("paused") ?? 0;
  const abnormal = totals.get("abnormal") ?? 0;
  // 只取当前覆盖栏的计数和固定原因文案。点击时不重新判定时效，也不读取任务详情。
  function copyHandoff() {
    if (center.lastRefreshAt === null) return;
    const lines = [
      t("值守交接摘要 · 仅限当前服务器和搜索范围"),
      ...(center.error ? [t("刷新失败，此摘要使用旧数据。")] : []),
      t("生成时间 (UTC)") + " · " + new Date().toISOString(),
      t("本地视图上次成功刷新时间 (UTC)") + " · " + new Date(center.lastRefreshAt).toISOString(),
      [
        t("值守任务 {{n}}", { n: matching.length }),
        t("有效采集 {{n}}", { n: confirmed }),
        t("观测异常 {{n}}", { n: abnormal }),
        t("覆盖不足 {{n}}", { n: gaps }),
        t("已暂停 {{n}}", { n: paused }),
      ].join(" · "),
    ];
    if (!matching.length) lines.push(t("没有匹配的任务"));
    if (gaps) {
      const reasons = Array.from(gapCounts)
        .filter(([reason, count]) => reason && count > 0)
        .map(([reason, count]) => t(reason) + " " + count);
      lines.push([t("缺口原因"), ...reasons].join(" · "));
    }
    if (overlap) lines.push(t("观测异常和覆盖不足有重叠，计数不可相加。"));
    void copyTextWithFeedback(lines.join("\n"));
  }
  const copyButton = <Button type="button" size="xs" variant="ghost" disabled={!center.ready} onClick={copyHandoff}>
    <Copy size={13} aria-hidden="true" />{t("复制交接摘要")}
  </Button>;
  function clearFilters() {
    setFilter("all");
    setQuery("");
    if (!watches.length && center.server) center.setServer("");
  }
  const counts = new Map<string, number>();
  for (const i of center.data.incidents) if (unresolved(i)) counts.set(i.watchId, (counts.get(i.watchId) ?? 0) + 1);
  if (!center.data.watches.length && gapReason === null) return <div className="mx-auto flex max-w-md flex-col items-center gap-3 py-16 text-center">
    <SecurityIcon kind="watch" size={38} />
    <h2 className="text-[17px] font-semibold">{t("尚未创建值守任务")}</h2>
    <p className="mb-2 text-13 leading-6 text-fg-muted">{hasServers ?
      t("选择日志或服务开始值守，异常记录将显示在安全事件中。") :
      t("先添加服务器，再选择要检查的服务或日志。")}</p>
    {!hasServers && <Button variant="contrast" onClick={create}>{t("新建服务器")}</Button>}
    {copyButton}
  </div>;
  return <>
    <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap gap-1" role="group" aria-label={t("任务状态")}>
        {(Object.keys(filters) as (keyof typeof filters)[]).map(key => {
          const count = totals.get(key) ?? 0;
          return (count || key === "all" || key === filter) ? <Button key={key} size="sm" aria-pressed={key === filter}
            className="aria-pressed:bg-fg/[0.07] aria-pressed:text-fg" onClick={() => setFilter(key)}>
            {t(filters[key])}<span className="text-11 tabular-nums opacity-65">{count}</span>
          </Button> : null;
        })}
      </div>
      <SearchField value={query} onChange={setQuery} containerClassName="min-w-0 flex-1 basis-48 max-w-72"
        aria-label={t("搜索服务器、服务或日志")} placeholder={t("搜索服务器、服务或日志")} />
    </div>
    <div role="group" aria-label={t("采集覆盖")}
      className="mb-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-12 tabular-nums text-fg-muted">
      <Tooltip label={t("最近 90 秒内有被检对象或匹配的日志事件才计入有效采集。仅读取文件无法确认有新日志。已暂停的任务单独统计。采集时间异常时，已有故障会同时计入观测异常和覆盖不足。")}>
        <span tabIndex={0} className="cursor-help underline decoration-dotted underline-offset-4">
          {t("有效采集 {{n}}", { n: confirmed })}
        </span>
      </Tooltip>
      {abnormal > 0 && <span className="text-warning">{t("观测异常 {{n}}", { n: abnormal })}</span>}
      <Button size="xs" aria-pressed={gapReason !== null} disabled={!gaps && gapReason === null}
        className="aria-pressed:bg-fg/[0.07] aria-pressed:text-fg"
        onClick={() => setFilter(gapReason === null ? { gap: "" } : "all")}>
        {t("覆盖不足 {{n}}", { n: gaps })}<ChevronRight size={12} className={gapReason !== null ? "rotate-90" : ""} aria-hidden="true" />
      </Button>
      {paused > 0 && <span>{t("已暂停 {{n}}", { n: paused })}</span>}
      <div className="ml-auto">{copyButton}</div>
    </div>
    {gapReason !== null && <div role="group" aria-label={t("缺口原因")} className="mb-3 flex flex-wrap gap-1">
      {Array.from(gapCounts, ([reason, count]) => (
        <Button key={reason || "all"} size="xs" aria-pressed={gapReason === reason}
          variant={gapReason === reason ? "secondary" : "ghost"} onClick={() => setFilter({ gap: reason })}>
          {t(reason || "全部缺口")} <span className="tabular-nums opacity-65">{count}</span>
        </Button>
      ))}
    </div>}
    <WatchRecovery center={center} watches={matching} name={name} showConnect={filter === "all" || filter === "waiting"} />
    {!items.length && <div className="flex flex-col items-center gap-2 py-10 text-fg-muted">
      <p role="status">{gapReason ? t("当前范围内暂无「{{reason}}」缺口", { reason: t(gapReason) }) : t("没有匹配的任务")}</p>
      <Button onClick={clearFilters}>{t("清除筛选")}</Button>
    </div>}
    <ul className="divide-y divide-fg/[0.06]">
      {items.map(({ watch: w, state, gap }) => <li key={w.id}>
        <button type="button" onClick={() => center.select(w.id)}
          className="group flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-4 text-left transition-colors hover:bg-fg/[0.04]">
          <SecurityIcon kind={w.source} />
          <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-5 gap-y-1.5">
            <span className="min-w-0 flex-1 basis-52">
              <span className="block truncate text-14 font-medium">{label(w.source)}</span>
              <span className="mt-1 block truncate text-12 text-fg-muted">{name(w.serverId)} · {describeTarget(w.source, w.path)}
                  {isService(w.source) && w.checked != null && !needsReview(w) && !!w.enabled && <> · {t("检查 {{n}} 个对象", { n: w.checked })} · {t("异常 {{n}}", { n: w.faults ?? 0 })}</>}
                </span>
            </span>
            {counts.has(w.id) && <span className="text-12 text-danger">{t("未解决")} {counts.get(w.id)}</span>}
            <span className="text-12 tabular-nums text-fg-muted">{t("最近读取")} {dateText(w.lastRead)}</span>
            {state === "waiting" && center.recovery.attempts.has(w.serverId)
              ? <ReconnectStatus center={center} serverId={w.serverId} /> : <Status watch={w} state={state} gap={gap} />}
          </span>
          <ChevronRight size={14} className="shrink-0 text-fg-subtle transition-transform motion-safe:group-hover:translate-x-0.5" />
        </button>
      </li>)}
    </ul>
    <p className="mt-5 text-12 leading-5 text-fg-muted">{t("约每 15 秒通过 SSH 读取日志，需 Linux 和 Python 3.8+。OPS 退出或休眠时无法实时告警。SSH 断开和重连仅更新本地状态。事件保留 30 天。")}</p>
  </>;
}

export function InspectionResult({ result }: { result: ScanResult }) {
  const { t } = useTranslation();
  return (
    <section className="my-3 max-h-64 overflow-auto py-2" role="status">
      <h3 className="font-medium">{result.checked === 0 || result.gap || result.invalid ? t("结果不完整") : result.checked == null ? t("最近 256 KiB 巡检结果") + " · " + result.events.length : t("检查 {{n}} 个对象", { n: result.checked }) + " · " + t("异常 {{n}}", { n: result.events.length })}</h3>
      {(result.gap || result.invalid > 0) && <p className="text-danger">{t("结果不完整")} · {result.gap} · {result.invalid}</p>}
      {result.events.map(([signal, ip, basis, site, route, , slot, count], i) =>
        <p key={i} className="break-all border-b border-fg/10 py-2 text-12">{dateText(slot * 1000)} · {label(signal)} · {ip && <>{ip} · {label(basis)} · </>}{site} {route}{result.checked == null && <> · ≥ {count}</>}</p>)}
      <p className="mt-2 text-12 text-fg-muted">{t("巡检不改变监听游标，不发邮件。没有匹配记录不能证明没有风险。")}</p>
    </section>
  );
}

export function WatchDetail({ center, watch: w, name, onChat, event, showEvent }: Props & {
  event?: Incident; showEvent: (id: string) => void;
  watch: Watch; onChat: (item: Incident) => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [remove, setRemove] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<ScanResult>();
  const connected = useWatchConnection(w.serverId);
  const host = useDomainStore((s) => s.servers.find((v) => v.id === w.serverId));
  const waiting = watchState(w) === "waiting";
  const attempt = waiting ? center.recovery.attempts.get(w.serverId) : undefined;
  const incidents = center.data.incidents.filter((i) => i.watchId === w.id && i.serverId === w.serverId);
  const run = async (action: "pause" | "remove" | "inspect" | "connect") => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      if (action === "connect" && waiting) {
        await center.recovery.reconnect([w.serverId]);
        return;
      } else if (action === "connect") {
        if (!host || !await enterExtremeForServer(host)) throw new Error(t("请先连接目标服务器"));
      } else if (action === "inspect") {
        setResult(undefined);
        setResult(await securityApi.inspect({ serverId: w.serverId, path: w.path, source: w.source,
          threshold: w.threshold, ai: false, mail: 0 }));
      } else await securityApi.action(w.id, action);
      await center.refresh();
      if (action === "remove") center.select(null);
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
    finally { setBusy(false); }
  };
  if (event) return <EventDetail key={event.id} item={event} serverName={name(w.serverId)} center={center} onChat={onChat} />;
  return <div className="pt-6 motion-safe:animate-[ops-fade_140ms_ease-out]">
    <div className="flex flex-wrap items-center gap-2">
      <SecurityIcon kind={w.source} /><h1 className="mr-auto text-[23px] font-semibold tracking-tight">{label(w.source)}</h1>
      <Tooltip label={t("移除值守")}><Button aria-label={t("移除值守")} className="w-[30px] p-0 hover:text-danger"
        disabled={busy} onClick={() => { setError(""); setRemove(true); }}><Trash2 size={15} /></Button></Tooltip>
      {!!w.enabled && <Button disabled={busy} onClick={() => void run("pause")}><Pause size={14} />{t("暂停")}</Button>}
      <Button variant={w.enabled ? "secondary" : "contrast"} disabled={busy} onClick={() => center.edit(w)}>
        {w.enabled ? <Pencil size={14} /> : <Play size={14} />}{w.enabled ? t("编辑") : t("重新启用")}
      </Button>
    </div>
    <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-13 text-fg-muted">
      {attempt ? <ReconnectStatus center={center} serverId={w.serverId} /> : <Status watch={w} />}
      <span className="flex min-w-0 items-center gap-1.5 break-all"><SecurityIcon kind="server" size={17} />{name(w.serverId)}</span>
      <span className="select-text break-all">{describeTarget(w.source, w.path)}</span>
    </div>
    {w.source !== "lua" && w.source !== "service" && presets[w.source] &&
      <p className="mt-3 text-13 leading-6 text-fg-muted">{t(presets[w.source].description)}</p>}
    {!!w.enabled && isService(w.source) && !needsReview(w) && w.checked != null &&
      <p className="mt-3 text-13 text-fg-muted">{t("最近一次检查")} · {t("检查 {{n}} 个对象", { n: w.checked })} · {t("异常 {{n}}", { n: w.faults ?? 0 })}</p>}
    {watchState(w) === "pending" && <p className="mt-3 text-12 text-fg-muted">{t("日志可读，正在等待新的 ModSecurity JSON 审计记录。请确认 SecAuditLog 路径、格式和写入权限。")}</p>}
    {attempt?.reason ? <p role="alert" className="mt-3 break-words text-warning">{attempt.reason}</p> :
      needsReview(w) && !attempt && <p role="status" className="mt-3 break-words text-warning">{watchIssue(w)}</p>}
    {!w.enabled && <p className="mt-3 text-fg-muted">{t("监控已暂停，仍可手动检查一次。")}</p>}
    <div className="my-6 flex flex-wrap items-center gap-x-12 gap-y-4 border-y border-fg/10 py-5">
      {[[t("最近读取"), dateText(w.lastRead)], [t("最近事件"), dateText(w.lastEvent)], [t("未解决"), incidents.filter(unresolved).length]]
        .map(([key, value]) => <div key={key}><div className="text-12 text-fg-muted">{key}</div>
          <div className="mt-1 text-[18px] font-medium tabular-nums">{value}</div></div>)}
      <Button className="ml-auto" variant="secondary" disabled={busy || (!connected && !host) || (waiting && (center.recovery.busy || (!!attempt && attempt.phase !== "failed")))}
        onClick={() => void run(connected && !waiting ? "inspect" : "connect")}>
        <Clock size={14} />{busy ? t("处理中") : connected && !waiting ? t("检查一次") : t("连接服务器")}
      </Button>
    </div>
    {error && !remove && <p className="mb-3 break-words text-danger" role="alert">{error}</p>}
    {result && <InspectionResult result={result} />}
    <h2 className="mb-2 text-14 font-semibold">{t("值守设置")}</h2>
    <p className="leading-6">{isService(w.source) ? t("连续两次确认同一异常才产生 P2 事件。") : t("同一事件累计 {{n}} 次时升级为 P2", { n: w.threshold })}</p>
    <p className="leading-6">{t("通知条件")} · {[t("不通知"), t("仅 P1 紧急"), t("P1 和 P2"), t("所有级别")][w.mail]}</p>
    {w.mail > 0 && <p className="break-all leading-6">{t("通知渠道")} · {center.data.channels ?
      w.channels?.map((id) => center.data.channels?.find((c) => c.id === id && c.enabled)?.name ?? t("需检查")).join(", ") || t("需检查")
      : center.data.mail?.recipient || t("需检查")}</p>}
    <p className="leading-6">{w.ai ? t("允许 AI 研判") : t("此来源未授权 AI")}</p>
    <h2 className="mb-2 mt-6 text-14 font-semibold">{t("关联事件")}</h2>
    {!incidents.length && <p className="text-fg-muted">{t("当前记录中没有关联事件")}</p>}
    {incidents.map((i) => <button key={i.id} onClick={() => showEvent(i.id)} type="button"
      className="flex w-full cursor-pointer flex-wrap items-center gap-3 rounded-lg px-2 py-3 text-left hover:bg-fg/[0.045]">
      <SecurityIcon kind={i.signal} small /><span className={unresolved(i) && i.severity <= 2 ? "text-danger" : "text-fg-muted"}>P{i.severity}</span>
      <span className="mr-auto">{label(i.signal)}</span><span>{label(i.status)}</span>
      <span className="text-12 text-fg-muted">{dateText(i.lastSeen)}</span><ChevronRight size={14} />
    </button>)}
    <ConfirmDialog open={remove} title={t("移除值守")} description={name(w.serverId) + " · " + describeTarget(w.source, w.path) + " · " + t("保留历史事件和远端采集器。")}
      pending={busy} danger error={error || undefined} onCancel={() => { setRemove(false); setError(""); }} onConfirm={() => void run("remove")} />
  </div>;
}
