import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type Incident, type ScanResult, type Watch } from "@/api/security-center";
import { ChevronRight, Clock, Pause, Pencil, Play, Server, ShieldCheck, Trash2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { SearchField } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { dateText, label, needsReview, unresolved, useWatchConnection, type SecurityCenterState } from "./use-security";
import { useDomainStore } from "@/stores/domain-store";
import { enterExtremeForServer } from "../enter-extreme";
import { EventDetail } from "./EventDetail";

const stateOf = (w: Watch) => !w.enabled ? "paused" : needsReview(w) ? "review" : "active";

function Status({ watch }: { watch: Watch }) {
  const { t } = useTranslation();
  const state = stateOf(watch);
  return <span className={cn("inline-flex items-center gap-1.5 text-12", state === "review" ? "text-warning" : "text-fg-muted")}>
    <span className={cn("size-1.5 rounded-full bg-current", state === "active" && "bg-success", state === "paused" && "opacity-50")} />
    {state === "active" ? t("值守中") : state === "review" ? t("需检查") : t("已暂停")}
  </span>;
}

type Props = { center: SecurityCenterState; name: (id: string) => string };

export function WatchList({ center, watches, name, hasServers, create, query, setQuery, filter, setFilter }: Props & {
  watches: Watch[]; hasServers: boolean; create: () => void;
  query: string; setQuery: (v: string) => void; filter: string; setFilter: (v: string) => void;
}) {
  const { t } = useTranslation();
  const filters = [["all", t("全部")], ["active", t("值守中")], ["review", t("需检查")], ["paused", t("已暂停")]];
  const items = watches.filter((w) => (filter === "all" || stateOf(w) === filter)
    && [name(w.serverId), label(w.source), w.path].join(" ").toLowerCase().includes(query.trim().toLowerCase()));
  const counts = new Map<string, number>();
  for (const i of center.data.incidents) if (unresolved(i)) counts.set(i.watchId, (counts.get(i.watchId) ?? 0) + 1);
  if (!watches.length) return <div className="mx-auto flex max-w-md flex-col items-center gap-3 py-16 text-center">
    <ShieldCheck size={28} className="text-fg-muted" />
    <h2 className="text-[17px] font-semibold">{t("尚未创建值守任务")}</h2>
    <p className="mb-2 text-13 leading-6 text-fg-muted">{hasServers ?
      t("每条值守任务持续检查一台服务器上的一份日志。异常记录会出现在安全事件中。") :
      t("先添加服务器，再选择要监控的日志。")}</p>
    {!hasServers && <Button variant="contrast" onClick={create}>{t("新建服务器")}</Button>}
  </div>;
  return <>
    <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap gap-1" role="group" aria-label={t("任务状态")}>
        {filters.map(([key, text]) => {
          const count = key === "all" ? watches.length : watches.filter((w) => stateOf(w) === key).length;
          return (count || key === filter) ? <Button key={key} size="sm" aria-pressed={key === filter}
            className="aria-pressed:bg-fg/[0.07] aria-pressed:text-fg" onClick={() => setFilter(key)}>
            {text}<span className="text-11 tabular-nums opacity-65">{count}</span>
          </Button> : null;
        })}
      </div>
      <SearchField value={query} onChange={setQuery} containerClassName="min-w-0 flex-1 basis-48 max-w-72"
        aria-label={t("搜索服务器、日志类型或路径")} placeholder={t("搜索服务器、日志类型或路径")} />
    </div>
    {!items.length && <div className="py-10 text-center text-fg-muted">{t("没有匹配的任务")}
      <Button onClick={() => { setFilter("all"); setQuery(""); }}>{t("清除筛选")}</Button></div>}
    <ul className="divide-y divide-fg/[0.06]">
      {items.map((w) => <li key={w.id}>
        <button type="button" onClick={() => center.select(w.id)}
          className="group flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-4 text-left transition-colors hover:bg-fg/[0.04]">
          <ShieldCheck size={17} className="shrink-0 text-fg-muted" />
          <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-5 gap-y-1.5">
            <span className="min-w-0 flex-1 basis-52">
              <span className="block truncate text-14 font-medium">{label(w.source)}</span>
              <span className="mt-1 block truncate text-12 text-fg-muted">{name(w.serverId)} · {w.path}</span>
            </span>
            {counts.has(w.id) && <span className="text-12 text-danger">{t("未解决")} {counts.get(w.id)}</span>}
            <span className="text-12 tabular-nums text-fg-muted">{t("最近读取")} {dateText(w.lastRead)}</span>
            <Status watch={w} />
          </span>
          <ChevronRight size={14} className="shrink-0 text-fg-subtle transition-transform motion-safe:group-hover:translate-x-0.5" />
        </button>
      </li>)}
    </ul>
    <p className="mt-5 text-12 leading-5 text-fg-muted">{t("依赖 Linux、Python 3.8+ 和在线 SSH。约每 15 秒读取，退出或休眠期间无法实时告警。事件保留 30 天。")}</p>
  </>;
}

export function InspectionResult({ result }: { result: ScanResult }) {
  const { t } = useTranslation();
  return (
    <section className="my-3 max-h-64 overflow-auto py-2" role="status">
      <h3 className="font-medium">{t("最近 256 KiB 巡检结果")} · {result.events.length}</h3>
      {(result.gap || result.invalid > 0) && <p className="text-danger">{t("结果不完整")} · {result.gap} · {result.invalid}</p>}
      {result.events.map(([signal, ip, basis, site, route, , slot, count], i) =>
        <p key={i} className="break-all border-b border-fg/10 py-2 text-12">{dateText(slot * 1000)} · {label(signal)} · {ip || "—"} · {label(basis)} · {site} {route} · ≥ {count}</p>)}
      <p className="mt-2 text-12 text-fg-muted">{t("巡检不改变监听游标，不发邮件。没有匹配记录不能证明没有风险。")}</p>
    </section>
  );
}

export function WatchDetail({ center, watch: w, name, onChat }: Props & {
  watch: Watch; onChat: (item: Incident) => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [remove, setRemove] = useState(false);
  const [error, setError] = useState("");
  const [result, setResult] = useState<ScanResult>();
  const [selected, setSelected] = useState("");
  const connected = useWatchConnection(w.serverId);
  const host = useDomainStore((s) => s.servers.find((v) => v.id === w.serverId));
  const incidents = center.data.incidents.filter((i) => i.watchId === w.id && i.serverId === w.serverId);
  const current = incidents.find((i) => i.id === selected);
  const run = async (action: "pause" | "remove" | "inspect" | "connect") => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      if (action === "connect") {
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
  if (current) return <>
    <Button size="sm" className="mb-4" onClick={() => setSelected("")}>{t("返回值守详情")}</Button>
    <EventDetail key={current.id} item={current} serverName={name(w.serverId)} center={center} onChat={onChat} />
  </>;
  return <div className="pt-6 motion-safe:animate-[ops-fade_140ms_ease-out]">
    <div className="flex flex-wrap items-center gap-2">
      <h1 className="mr-auto text-[23px] font-semibold tracking-tight">{label(w.source)}</h1>
      <Tooltip label={t("移除值守")}><Button aria-label={t("移除值守")} className="w-[30px] p-0 hover:text-danger"
        disabled={busy} onClick={() => { setError(""); setRemove(true); }}><Trash2 size={15} /></Button></Tooltip>
      {!!w.enabled && <Button disabled={busy} onClick={() => void run("pause")}><Pause size={14} />{t("暂停")}</Button>}
      <Button variant={w.enabled ? "secondary" : "contrast"} disabled={busy} onClick={() => center.edit(w)}>
        {w.enabled ? <Pencil size={14} /> : <Play size={14} />}{w.enabled ? t("编辑") : t("重新启用")}
      </Button>
    </div>
    <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-13 text-fg-muted">
      <Status watch={w} />
      <span className="flex min-w-0 items-center gap-1.5 break-all"><Server size={14} />{name(w.serverId)}</span>
      <span className="select-text break-all">{w.path}</span>
    </div>
    {needsReview(w) && <p role="status" className="mt-3 break-words text-warning">{w.issue || t("最近未读到日志，请检查 SSH 连接和文件权限。")}</p>}
    {!w.enabled && <p className="mt-3 text-fg-muted">{t("监控已暂停，仍可手动检查一次。")}</p>}
    <div className="my-6 flex flex-wrap items-center gap-x-12 gap-y-4 border-y border-fg/10 py-5">
      {[[t("最近读取"), dateText(w.lastRead)], [t("最近事件"), dateText(w.lastEvent)], [t("未解决"), incidents.filter(unresolved).length]]
        .map(([key, value]) => <div key={key}><div className="text-12 text-fg-muted">{key}</div>
          <div className="mt-1 text-[18px] font-medium tabular-nums">{value}</div></div>)}
      <Button className="ml-auto" variant="secondary" disabled={busy || (!connected && !host)}
        onClick={() => void run(connected ? "inspect" : "connect")}>
        <Clock size={14} />{busy ? t("处理中") : connected ? t("检查一次") : t("连接服务器")}
      </Button>
    </div>
    {error && !remove && <p className="mb-3 break-words text-danger" role="alert">{error}</p>}
    {result && <InspectionResult result={result} />}
    <h2 className="mb-2 text-14 font-semibold">{t("值守设置")}</h2>
    <p className="leading-6">{t("同一事件累计 {{n}} 次时升级为 P2", { n: w.threshold })}</p>
    <p className="leading-6">{t("通知条件")} · {[t("不通知"), t("仅 P1 紧急"), t("P1 和 P2"), t("所有级别")][w.mail]}</p>
    {w.mail > 0 && <p className="break-all leading-6">{t("通知渠道")} · {center.data.channels ?
      w.channels?.map((id) => center.data.channels?.find((c) => c.id === id && c.enabled)?.name ?? t("需检查")).join(", ") || t("需检查")
      : center.data.mail?.recipient || t("需检查")}</p>}
    <p className="leading-6">{w.ai ? t("允许 AI 研判") : t("此来源未授权 AI")}</p>
    <h2 className="mb-2 mt-6 text-14 font-semibold">{t("关联事件")}</h2>
    {!incidents.length && <p className="text-fg-muted">{t("当前记录中没有关联事件")}</p>}
    {incidents.map((i) => <button key={i.id} onClick={() => setSelected(i.id)} type="button"
      className="flex w-full cursor-pointer flex-wrap items-center gap-3 rounded-lg px-2 py-3 text-left hover:bg-fg/[0.045]">
      <span className={unresolved(i) && i.severity <= 2 ? "text-danger" : "text-fg-muted"}>P{i.severity}</span>
      <span className="mr-auto">{label(i.signal)}</span><span>{label(i.status)}</span>
      <span className="text-12 text-fg-muted">{dateText(i.lastSeen)}</span><ChevronRight size={14} />
    </button>)}
    <ConfirmDialog open={remove} title={t("移除值守")} description={name(w.serverId) + " · " + w.path + " · " + t("保留历史事件和远端采集器。")}
      pending={busy} danger error={error || undefined} onCancel={() => { setRemove(false); setError(""); }} onConfirm={() => void run("remove")} />
  </div>;
}
