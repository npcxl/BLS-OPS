import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { Incident, Watch } from "@/api/security-center";
import { AlertTriangle, CheckCircle2, ChevronLeft, ChevronRight, ShieldCheck } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { SearchField } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { dateText, label, needsReview, unresolved, type SecurityCenterState } from "./use-security";
import { EventDetail } from "./EventDetail";

export function EventsPanel({ center, incidents, watches, name, onChat, onManage, onAddServer, hasServers }: {
  center: SecurityCenterState; incidents: Incident[]; watches: Watch[]; name: (id: string) => string;
  onChat: (entry: Incident) => void; onManage: () => void; onAddServer: () => void; hasServers: boolean;
}) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState("");
  const [keyword, setKeyword] = useState("");
  const [archive, setArchive] = useState(false);
  const [priority, setPriority] = useState("");
  const [kind, setKind] = useState("");
  const enabled = watches.filter((w) => w.enabled).length;
  const issues = watches.filter(needsReview).length;
  const current = incidents.find((i) => i.id === selected);
  const matches = incidents.filter((i) => archive !== unresolved(i) && (!priority || String(i.severity) === priority)
    && (!kind || i.signal === kind) && [name(i.serverId), i.ip, i.site, i.route, i.id, label(i.signal)]
      .join(" ").toLowerCase().includes(keyword.trim().toLowerCase()));
  const filtered = !!(priority || kind || keyword.trim());
  const monitor = hasServers ? onManage : onAddServer;
  const action = !hasServers ? t("新建服务器") : !watches.length ? t("设置日志监控") :
    issues ? t("检查监控来源") : t("管理监控");
  const state = !watches.length ? t("尚未接入日志") : !enabled ? t("所有监控均已暂停") :
    issues ? t("{{n}} 个来源需检查", { n: issues }) : t("已启用 {{n}} 个来源", { n: enabled });
  if (current) return <>
    <Button size="sm" className="mb-4 -ml-2" onClick={() => { setArchive(!unresolved(current)); setSelected(""); }}>
      <ChevronLeft size={14} />{t("返回事件列表")}
    </Button>
    <EventDetail key={current.id} item={current} center={center} onChat={onChat} serverName={name(current.serverId)} />
  </>;
  if (!incidents.length && !enabled) return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-3 py-16 text-center">
      <ShieldCheck size={31} className="text-fg-muted" />
      <h2 className="text-[17px] font-semibold">{state}</h2>
      <p className="mb-2 text-13 leading-6 text-fg-muted">
        {!hasServers ? t("先添加服务器，再选择要监控的日志。") : watches.length ?
          t("恢复监控后，新的异常会出现在这里。") : t("选择服务器和日志，开启监控后可在这里查看异常登录、访问和服务错误。")}
      </p>
      <Button variant="contrast" onClick={monitor}>{action}<ChevronRight size={14} /></Button>
    </div>
  );
  return <>
    <div className="mb-4 flex flex-wrap items-center gap-2 border-y border-fg/[0.07] py-3">
      {!enabled || issues ? <AlertTriangle size={16} className="text-warning" /> : <CheckCircle2 size={16} className="text-success" />}
      <span className="mr-auto text-13">{state}</span>
      <Button size="sm" variant="secondary" onClick={monitor}>{action}<ChevronRight size={13} /></Button>
    </div>
    {!!incidents.length && <div className="mb-3 flex flex-wrap items-center gap-2">
      <div className="mr-auto flex gap-1">
        <Button size="sm" aria-pressed={!archive} variant={!archive ? "secondary" : "ghost"} onClick={() => setArchive(false)}>{t("未解决")}</Button>
        <Button size="sm" aria-pressed={archive} variant={archive ? "secondary" : "ghost"} onClick={() => setArchive(true)}>{t("历史记录")}</Button>
      </div>
      <Select className="w-[110px]" size="sm" ariaLabel={t("优先级")} value={priority} onChange={setPriority}
        options={["", "1", "2", "3"].map((v) => ({ value: v, label: v ? "P" + v : t("全部级别") }))} />
      <Select className="w-[165px]" size="sm" ariaLabel={t("事件类型")} value={kind} onChange={setKind}
        options={["", ...new Set(incidents.map((v) => v.signal))].map((v) => ({ value: v, label: v ? label(v) : t("全部类型") }))} />
      <SearchField containerClassName="min-w-[145px] flex-1 max-w-72" value={keyword} onChange={setKeyword}
        aria-label={t("搜索 IP、站点或事件编号")} placeholder={t("搜索 IP、站点或事件编号")} />
    </div>}
    {!matches.length && <div className="flex flex-col items-center gap-3 px-4 py-12 text-center">
      <h2 className="text-14 font-medium">{filtered ? t("当前范围没有匹配的事件") :
        archive ? t("暂无历史事件") : t("暂无未解决事件")}</h2>
      {filtered ? <Button size="sm" variant="secondary" onClick={() => { setPriority(""); setKind(""); setKeyword(""); }}>
        {t("清除筛选")}
      </Button> : !archive && <p className="max-w-md text-12 leading-5 text-fg-muted">
        {!enabled || issues ? t("未接入或采集中断的来源无法判断。先确认覆盖范围，再查看异常。") : t("仅显示已监控日志中识别到的异常。")}
      </p>}
    </div>}
    <ul className="divide-y divide-fg/[0.06]">
      {matches.map((item) => (
        <li key={item.id}>
          <button type="button" onClick={() => setSelected(item.id)}
            className="group flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-3.5 text-left transition-colors hover:bg-fg/[0.045]">
            <span className={item.severity <= 2 && unresolved(item) ? "font-medium text-danger" : "text-fg-muted"}>P{item.severity}</span>
            <span className="flex min-w-0 flex-1 flex-wrap items-center gap-x-5 gap-y-1">
              <span className="min-w-0 flex-1 basis-56">
                <span className="block truncate text-14 font-medium">{label(item.signal)}</span>
                <span className="mt-1 block truncate text-12 text-fg-muted">
                  {[name(item.serverId), item.ip, item.site, item.route, "≥ " + item.count].filter(Boolean).join(" · ")}
                </span>
              </span>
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
