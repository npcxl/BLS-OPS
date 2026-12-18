import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Incident } from "@/api/security-center";
import { useDomainStore } from "@/stores/domain-store";
import { ChevronRight, LoaderCircle, Plus, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { dateText, label, unresolved, type SecurityCenterState, type SecurityTab } from "./use-security";
import { MailPanel } from "./MailPanel";
import { NotificationPanel } from "./NotificationPanel";
import { WatchList, WatchDetail } from "./WatchTasks";
import { WatchPanel } from "./WatchPanel";
import { EventsPanel } from "./EventsPanel";

export function SecurityPage({ center, onChat, onAddServer }: {
  center: SecurityCenterState; onChat: (entry: Incident) => void; onAddServer: () => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  const { data, ready, tab, setTab, server, setServer, refresh, error } = center;
  const [refreshing, setRefreshing] = useState(false);
  const selected = data.watches.find((w) => w.id === center.selected);
  const [filter, setFilter] = useState("all");
  const [query, setQuery] = useState("");
  const scroll = useRef<HTMLDivElement>(null);
  const position = useRef(0);
  useLayoutEffect(() => {
    if (scroll.current) scroll.current.scrollTop = !selected && tab === "watch" ? position.current : 0;
  }, [selected?.id, tab, server]);
  const name = (id: string) => servers.find((item) => item.id === id)?.name ?? id;
  const watches = data.watches.filter((w) => !server || server === w.serverId);
  const incidents = data.incidents.filter((i) => !server || i.serverId === server);
  const audit = data.history.filter((row) => !server || !row.serverId || server === row.serverId);
  const tabs: [SecurityTab, string, number?][] = [
    ["watch", t("值守任务")],
    ["events", t("安全事件"), incidents.filter(unresolved).length],
    ["mail", data.channels ? t("通知渠道") : t("邮件通知")], ["audit", t("操作记录")],
  ];
  const create = () => {
    if (!servers.length) return onAddServer();
    center.setRequest("");
    center.edit("new");
  };
  const switchServer = (id: string) => {
    if (server === id) return;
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
    <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden text-13 text-fg">
      <header className={cn(width, "shrink-0 pt-5")}>
        <div className="flex flex-wrap items-center gap-2">
          {selected ? <nav className="mr-auto flex items-center gap-1 text-13 text-fg-muted">
            <Button className="-ml-2 px-2" aria-label={t("查看全部值守任务")} onClick={() => center.select(null)}>{t("安全中心")}</Button>
            <ChevronRight size={13} /><span className="ml-1">{t("值守详情")}</span>
          </nav> : <h1 className="mr-auto text-[19px] font-semibold">{t("安全中心")}</h1>}
          {!selected && tab !== "mail" && servers.length > 0 && (
            <Select ariaLabel={t("选择服务器")} className="w-[226px] max-w-full" value={server}
              options={[{ value: "", label: t("全部服务器") }, ...servers.map((s) => ({ value: s.id, label: s.name + " · " + s.host }))]}
              onChange={switchServer} />
          )}
          <Tooltip label={t("刷新")}>
            <Button aria-label={t("刷新")} className="w-[30px] p-0" disabled={refreshing} onClick={() => void reload()}>
              <RefreshCw size={15} className={refreshing ? "motion-safe:animate-spin" : ""} />
            </Button>
          </Tooltip>
          {!selected && ready && tab === "watch" && !!servers.length && <Button variant="contrast" onClick={create}><Plus size={14} />{t("新建值守")}</Button>}
        </div>
        {!selected && <nav className="mb-4 mt-3 flex flex-wrap items-center gap-x-5 border-b border-fg/[0.08]">
          {tabs.map(([id, text, count]) => (
            <Button key={id} size="sm" aria-current={id === tab ? "page" : undefined}
              className="h-9 rounded-none border-b-2 border-transparent px-0 text-13 hover:bg-transparent aria-[current=page]:border-fg aria-[current=page]:text-fg"
              onClick={() => { if (tab !== id) setTab(id); }}>
              {text}
              {!!count && <span className="text-11 tabular-nums text-warning">{count}</span>}
            </Button>
          ))}
        </nav>}
        {error && <div className="mb-3 flex flex-wrap items-center gap-2 text-12 text-danger" role="alert">
          <span className="min-w-0 break-words">{ready && t("刷新失败，仍显示上次数据。")} {error}</span>
          <Button size="xs" variant="secondary" disabled={refreshing} onClick={() => void reload()}>{t("重试")}</Button>
        </div>}
      </header>
      {!ready ? !error && <div role="status" className="flex items-center justify-center gap-2 py-16 text-fg-muted">
        <LoaderCircle size={16} className="motion-safe:animate-spin" />{t("正在读取监控状态")}
      </div> : <div className="min-h-0 flex-1 overflow-y-auto" ref={scroll}
        onScroll={(event) => { if (!selected && tab === "watch") position.current = event.currentTarget.scrollTop; }}>
        <div className={cn(width, "pb-8")}>
          {selected ? <WatchDetail key={selected.id} watch={selected} center={center} name={name} onChat={onChat} /> : <>
          {tab === "watch" && <WatchList watches={watches} center={center} name={name} create={create}
            filter={filter} setFilter={setFilter} query={query} setQuery={setQuery} hasServers={!!servers.length} />}
          {tab === "events" && <EventsPanel key={server} center={center} name={name} incidents={incidents}
            watches={watches} onChat={onChat} onManage={() => setTab("watch")} onAddServer={onAddServer}
            hasServers={!!servers.length} />}
          {tab === "mail" && (data.channels ? <NotificationPanel center={center} /> : <MailPanel center={center} />)}
          {tab === "audit" && <div className="text-13">
            {!audit.length && <p className="py-12 text-center text-fg-muted">{t("暂无操作记录")}</p>}
            {audit.map((row, index) =>
              <div key={index} className="flex flex-wrap items-baseline gap-x-4 gap-y-1 border-b border-fg/[0.07] py-3">
                <span className="text-12 tabular-nums text-fg-muted">{dateText(row.time)}</span>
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
