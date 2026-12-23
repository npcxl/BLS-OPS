import { MacSegmentGroup } from "@/components/ui/mac-controls";
import { useLayoutEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Incident, Watch } from "@/api/security-center";
import { ChevronRight } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { SearchField } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { dateText, label, needsReview, unresolved, type SecurityCenterState } from "./use-security";
import { targetType } from "./SecurityTypes";
import { WatchRecovery } from "./WatchRecovery";
import { SecurityIcon } from "./SecurityIcon";
import { incomplete } from "./DatabaseReadings";
import { EventDetail } from "./EventDetail";

export function EventsPanel({ center, incidents, watches, name, onChat, onManage, onAddServer, hasServers, databaseOnly, event, showEvent }: {
  event?: Incident; showEvent: (id: string) => void;
  center: SecurityCenterState; incidents: Incident[]; watches: Watch[]; name: (id: string) => string;
  onChat: (entry: Incident) => void; onManage: () => void; onAddServer: () => void; hasServers: boolean; databaseOnly: boolean;
}) {
  const { t } = useTranslation();
  const [keyword, setKeyword] = useState("");
  const [archive, setArchive] = useState(false);
  const [priority, setPriority] = useState("");
  const [kind, setKind] = useState("");
  const enabled = watches.filter((w) => w.enabled).length;
  const issues = watches.filter(w => needsReview(w) || (w.enabled && w.database && incomplete(w.database))).length;
  useLayoutEffect(() => { if (event) setArchive(!unresolved(event)); }, [event]);
  const matches = incidents.filter((i) => archive !== unresolved(i) && (!priority || String(i.severity) === priority)
    && (!kind || i.signal === kind) && [name(i.serverId), i.ip, i.site, i.site && targetType(i) === "database" ? t(i.site) : "", i.route, i.id, label(i.signal)]
      .join(" ").toLowerCase().includes(keyword.trim().toLowerCase()));
  const showTypes = matches.some(i => targetType(i) === "database") && matches.some(i => targetType(i) === "server");
  const filtered = !!(priority || kind || keyword.trim());
  const includesDatabase = watches.some(w => w.source === "database") || databaseOnly;
  const monitor = (databaseOnly || hasServers) ? onManage : onAddServer;
  const action = databaseOnly ? t("管理数据库值守") : !hasServers ? t("新建服务器") : !watches.length ? t("设置日志监控") :
    issues ? t("检查监控来源") : t("管理监控");
  const state = !watches.length ? t("尚未接入值守来源") : !enabled ? t("所有监控均已暂停") :
    issues ? t("{{n}} 个来源需检查", { n: issues }) : t("已启用 {{n}} 个来源", { n: enabled });
  if (event) return <EventDetail key={event.id} item={event} center={center} onChat={onChat} serverName={name(event.serverId)} />;
  if (!incidents.length && !enabled) return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-3 py-16 text-center">
      <SecurityIcon kind="watch" size={38} />
      <h2 className="text-[17px] font-semibold">{state}</h2>
      <p className="mb-2 text-13 leading-6 text-fg-muted">
        {databaseOnly && !watches.length ? t("开启数据库值守后，指标超限和采集失败会显示在这里。") :
          !hasServers && !databaseOnly ? t("先添加服务器，再选择要检查的服务或日志。") : watches.length ?
          t("恢复监控后，新的异常会出现在这里。") : t("选择服务器和日志，开启监控后可在这里查看异常登录、访问和服务错误。")}
      </p>
      <Button variant="contrast" onClick={monitor}>{action}<ChevronRight size={14} /></Button>
    </div>
  );
  return <>
    <div className="mb-4 flex flex-wrap items-center gap-2 border-y border-fg/[0.07] py-3">
      <SecurityIcon kind={!enabled || issues ? "service" : "success"} small />
      <span className="mr-auto text-13">{state}</span>
      {!archive && <WatchRecovery center={center} connectionsOnly name={name}
        watches={filtered ? watches.filter(w => matches.some(i => i.watchId === w.id && i.serverId === w.serverId)) : watches} />}
      <Button size="sm" variant="secondary" onClick={monitor}>{action}<ChevronRight size={13} /></Button>
    </div>
    {!!incidents.length && <div className="mb-3 flex flex-wrap items-center gap-2">
      <div className="mr-auto flex gap-1">
        <MacSegmentGroup value={String(archive)}>
          <Button size="sm" aria-pressed={!archive} variant={!archive ? "secondary" : "ghost"} onClick={() => setArchive(false)}>{t("未解决")}</Button>
          <Button size="sm" aria-pressed={archive} variant={archive ? "secondary" : "ghost"} onClick={() => setArchive(true)}>{t("历史记录")}</Button>
        </MacSegmentGroup>
      </div>
      <Select className="w-[110px]" size="sm" ariaLabel={t("优先级")} value={priority} onChange={setPriority}
        options={["", "1", "2", "3"].map((v) => ({ value: v, label: v ? "P" + v : t("全部级别") }))} />
      <Select className="w-[165px]" size="sm" ariaLabel={t("事件类型")} value={kind} onChange={setKind}
        options={["", ...new Set(incidents.map((v) => v.signal))].map((v) => ({ value: v, label: v ? label(v) : t("全部事件类型") }))} />
      <SearchField containerClassName="min-w-[145px] flex-1 max-w-72" value={keyword} onChange={setKeyword}
        aria-label={t(databaseOnly ? "搜索数据库、指标或事件编号" : "搜索 IP、站点或事件编号")} placeholder={t(databaseOnly ? "搜索数据库、指标或事件编号" : "搜索 IP、站点或事件编号")} />
    </div>}
    {!matches.length && <div className="flex flex-col items-center gap-3 px-4 py-12 text-center">
      <h2 className="text-14 font-medium">{filtered ? t("当前范围没有匹配的事件") :
        archive ? t("暂无历史事件") : t("暂无未解决事件")}</h2>
      {filtered ? <Button size="sm" variant="secondary" onClick={() => { setPriority(""); setKind(""); setKeyword(""); }}>
        {t("清除筛选")}
      </Button> : !archive && <p className="max-w-md text-12 leading-5 text-fg-muted">
        {!enabled || issues ? t("未接入或采集中断的来源无法判断。先确认覆盖范围，再查看异常。") : t(includesDatabase ? "仅显示当前值守范围内发现的异常。" : "仅显示已值守的日志和服务中发现的异常。")}
      </p>}
    </div>}
    <ul className="divide-y divide-fg/[0.06]">
      {matches.map((item) => (
        <li key={item.id}>
          <button type="button" onClick={() => showEvent(item.id)}
            className="group flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-2 py-2.5 text-left transition-colors hover:bg-fg/[0.045]">
            <SecurityIcon kind={item.signal} size={18} /><span className={unresolved(item) ? item.severity === 1 ? "font-semibold text-danger" : item.severity === 2 ? "font-medium text-warning" : "text-sky-600" : "text-fg-muted"}>P{item.severity}</span>
            <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-5 gap-y-1">
              <span className="min-w-0 flex-1 basis-56">
                <span className="block truncate text-13 font-medium">{label(item.signal)}</span>
                <span className="block truncate text-12 text-fg-muted">
                  {[name(item.serverId), item.ip, targetType(item) === "database" && item.site ? t(item.site) : item.site, item.route === "other" ? "" : item.route, t("至少 {{n}} 次", { n: item.count })].filter(Boolean).join(" · ")}
                </span>
              </span>
              {showTypes && <span className="rounded-md bg-fg/[0.045] px-2 py-1 text-11 text-fg-muted">{t(targetType(item) === "database" ? "数据库" : "服务器")}</span>}
              <span className="text-12">{label(item.status)}{item.mutedUntil > Date.now() && " · " + t("静默")}</span>
              <span className="text-12 tabular-nums text-fg-muted">{dateText(item.lastSeen)}</span>
            </span>
            <ChevronRight size={14} className="text-fg-subtle transition-transform motion-safe:group-hover:translate-x-0.5" />
          </button>
        </li>
      ))}
    </ul>
    {center.data.incidents.length >= 500 && <p className="mt-2 text-12 text-fg-muted">{t("当前加载优先级最高的 500 条事件")}</p>}
  </>;
}
