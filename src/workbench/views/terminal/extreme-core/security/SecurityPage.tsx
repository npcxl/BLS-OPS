import { useId, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Incident } from "@/api/security-center";
import { useDomainStore } from "@/stores/domain-store";
import { PageTabs, type PageTab } from "@/workbench/page-layout";
import { ChevronRight, LoaderCircle, Plus, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { SecurityTypes, targetType, type SecurityScope } from "./SecurityTypes";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { dateText, label, unresolved, type SecurityCenterState, type SecurityTab } from "./use-security";
import { SecurityIcon } from "./SecurityIcon";
import { MailPanel } from "./MailPanel";
import { NotificationPanel } from "./NotificationPanel";
import { WatchList, WatchDetail, type WatchFilter } from "./WatchTasks";
import { WatchPanel } from "./WatchPanel";
import { EventsPanel } from "./EventsPanel";

export function SecurityPage({ center, onChat, onAddServer }: {
  center: SecurityCenterState; onChat: (entry: Incident) => void; onAddServer: () => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  const { data, ready, tab, setTab, scope, setScope, server, setServer, refresh, error } = center;
  const [refreshing, setRefreshing] = useState(false);
  const selected = data.watches.find((w) => w.id === center.selected);
  const [eventId, openEvent] = useState("");
  const matches = (row: Parameters<typeof targetType>[0]) =>
    (scope === "all" || targetType(row) === scope) && (!server || row.serverId === server);
  const event = data.incidents.find(i => i.id === eventId && (selected
    ? i.serverId === selected.serverId && i.watchId === selected.id
    : tab === "events" && matches(i)));
  const [filter, setFilter] = useState<WatchFilter>("all");
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<string[]>([]);
  const scroll = useRef<HTMLDivElement>(null);
  const position = useRef(0);
  const beforeEvent = useRef(0);
  const fromEvent = useRef(false);
  const showEvent = (id: string) => {
    beforeEvent.current = scroll.current?.scrollTop ?? 0;
    openEvent(id);
  };
  useLayoutEffect(() => {
    if (eventId && !event) openEvent("");
    if (scroll.current) {
      scroll.current.scrollTop = event ? 0 : fromEvent.current && (selected || tab === "events")
        ? beforeEvent.current : !selected && tab === "watch" ? position.current : 0;
    }
    fromEvent.current = !!event;
  }, [selected?.id, tab, scope, server, event?.id, eventId]);
  const databases = data.watches.flatMap(w => w.database ? [{ value: w.serverId, label: w.database.name + " · " + w.database.engine }] : []);
  const name = (id: string) => servers.find((item) => item.id === id)?.name ??
    data.watches.find(w => w.serverId === id)?.database?.name ?? id;
  const watches = data.watches.filter(matches);
  const incidents = data.incidents.filter(matches);
  const audit = data.history.filter(matches);
  const databaseOnly = scope === "database" || server.startsWith("db:");
  const panelId = useId();
  const unresolvedCount = incidents.filter(unresolved).length;
  const tabs: PageTab<SecurityTab>[] = [
    { id: "watch", label: t("值守任务"), icon: <SecurityIcon kind="watch" size={17} /> },
    { id: "events", icon: <SecurityIcon kind="events" size={17} />, label: <>
      {t("安全事件")}
      {unresolvedCount > 0 && <span className="text-11 tabular-nums text-warning">{unresolvedCount}</span>}
    </> },
    { id: "mail", label: data.channels ? t("通知渠道") : t("邮件通知"), icon: <SecurityIcon kind="notifications" size={17} /> },
    { id: "audit", label: t("操作记录"), icon: <SecurityIcon kind="history" size={17} /> },
  ];
  const create = () => {
    center.setRequest("");
    center.edit("new");
  };
  const changeScope = (next: SecurityScope, id = "") => {
    if (scope === next && server === id) return;
    setScope(next);
    position.current = 0;
    setQuery("");
    setFilter("all");
    setServer(id);
  };
  const reload = async () => {
    setRefreshing(true);
    try { await refresh(); } finally { setRefreshing(false); }
  };
  const width = "mx-auto w-full max-w-[940px] px-7 max-[680px]:px-4";
  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-tl-panel border-l border-t border-hairline bg-content text-13 text-fg">
      <header className={cn(width, "shrink-0 pt-5")}>
        <div className="flex flex-wrap items-center gap-2">
          {selected || event ? <nav className="mr-auto flex min-w-0 flex-wrap items-center gap-1 text-13 text-fg-muted">
            <Button className="-ml-2 px-2" aria-label={t("查看全部值守任务")} onClick={() => {
              openEvent(""); center.select(null); setTab("watch");
            }}>{t("安全中心")}</Button>
            <ChevronRight size={13} />
            {event ? <>
              <Button className="px-2" aria-label={selected ? t("返回值守详情") : t("返回事件列表")}
                onClick={() => openEvent("")}>{selected ? t("值守详情") : t("安全事件")}</Button>
              <ChevronRight size={13} /><span aria-current="page" className="ml-1 font-medium text-fg">{t("事件详情")}</span>
            </> : <span aria-current="page" className="ml-1 text-fg">{t("值守详情")}</span>}
          </nav> : <h1 className="mr-auto text-[19px] font-semibold">{t("安全中心")}</h1>}
          <Tooltip label={t("刷新")}>
            <Button aria-label={t("刷新")} className="w-[30px] p-0" disabled={refreshing} onClick={() => void reload()}>
              <RefreshCw size={15} className={refreshing ? "motion-safe:animate-spin" : ""} />
            </Button>
          </Tooltip>
          {!selected && ready && tab === "watch" && <Button variant="contrast" onClick={create}><Plus size={14} />{t("新建值守")}</Button>}
        </div>
        {!event && !selected && <PageTabs
          className="page-tabs--category mb-2 mt-1"
          label={t("安全中心")}
          panelId={panelId}
          items={tabs}
          value={tab}
          onChange={setTab}
        />}
        {ready && !event && !selected && tab !== "mail" && <SecurityTypes scope={scope} target={server}
          entries={tab === "events" ? data.incidents : tab === "audit" ? data.history : data.watches}
          servers={servers.map(s => ({ value: s.id, label: s.name + " · " + s.host }))} databases={databases}
          onScope={next => { if (next !== scope) changeScope(next); }} onTarget={id => changeScope(scope, id)} />}
        {error && <div className="mb-3 flex flex-wrap items-center gap-2 text-12 text-danger" role="alert">
          <span className="min-w-0 break-words">{ready && t("刷新失败，仍显示上次数据。")} {error}</span>
          <Button size="xs" variant="secondary" disabled={refreshing} onClick={() => void reload()}>{t("重试")}</Button>
        </div>}
      </header>
      {!ready ? !error && <div role="status" className="flex items-center justify-center gap-2 py-16 text-fg-muted">
        <LoaderCircle size={16} className="motion-safe:animate-spin" />{t("正在读取监控状态")}
      </div> : <div className="-mt-1 min-h-0 flex-1 scroll-pt-1 overflow-y-auto pt-1" ref={scroll}
        id={panelId} role={selected || event ? undefined : "tabpanel"}
        aria-label={selected || event ? undefined : t("安全中心")}
        onScroll={(event) => { if (!selected && tab === "watch") position.current = event.currentTarget.scrollTop; }}>
        <div className={cn(width, "pb-8")}>
          {selected ? <WatchDetail event={event} showEvent={showEvent} key={selected.id} watch={selected} center={center} name={name} onChat={onChat} /> : <>
          {tab === "watch" && <WatchList watches={watches} collapsed={collapsed} setCollapsed={setCollapsed} center={center} name={name} create={onAddServer}
            filter={filter} setFilter={setFilter} query={query} setQuery={setQuery} hasServers={!!servers.length} />}
          {tab === "events" && <EventsPanel event={event} showEvent={showEvent} key={scope + ":" + server} center={center} name={name} incidents={incidents}
            watches={watches} onChat={onChat} onManage={() => setTab("watch")} onAddServer={onAddServer}
            hasServers={!!servers.length || !!databases.length} databaseOnly={databaseOnly} />}
          {tab === "mail" && (data.channels ? <NotificationPanel center={center} /> : <MailPanel center={center} />)}
          {tab === "audit" && <div className="text-13">
            {!audit.length && <p className="py-12 text-center text-fg-muted">{t("暂无操作记录")}</p>}
            {audit.map((row, index) =>
              <div key={index} className="flex flex-wrap items-baseline gap-x-4 gap-y-1 border-b border-fg/[0.07] py-3">
                <span className="text-12 tabular-nums text-fg-muted">{dateText(row.time)}</span>
                {scope === "all" && <span className="rounded-md bg-fg/[0.045] px-2 py-1 text-11 text-fg-muted">
                  {t(targetType(row) === "database" ? "数据库" : row.serverId ? "服务器" : "全局")}
                </span>}
                <strong className="break-all font-medium">{label(row.action)}</strong>
                <span className="break-all">{name(row.serverId)}</span>
                <span className="min-w-0 flex-1 basis-48 break-all text-12 text-fg-muted">{row.detail}</span>
              </div>)}
          </div>}
          </>}
        </div>
      </div>}
      {ready && center.editing && <WatchPanel center={center} key={center.editing === "new" ? "new" : center.editing.id}
        editing={center.editing} onAddServer={onAddServer} />}
    </section>
  );
}
