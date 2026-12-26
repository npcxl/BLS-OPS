import { MacSegmentGroup } from "@/components/ui/mac-controls";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Automation } from "@/api/work-automation";
import { ChevronRight, Plus, RefreshCw, Workflow } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { SearchField } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { useExtremeStore } from "@/stores/extreme-store";
import { AutomationDetail } from "./AutomationDetail";
import { AutomationKindIcon, AutomationStatus, isHistory, scheduleTime } from "./AutomationStatus";
import { frequencyNames, frequencyOf } from "./schedule";
import { useLocalMinute } from "./AutomationTimePicker";
import { emptySpec } from "./request";
import type { AutomationController } from "./use-automations";

export { AutomationEditor } from "./AutomationEditor";

type Filter = "all" | "running" | "scheduled" | "draft" | "paused" | "history";
function category(job: Automation) {
  return isHistory(job) ? "history" : job.status;
}

export function AutomationPage({ controller, onChat, onNew }: {
  controller: AutomationController; onChat: (id: string) => void; onNew: () => void;
}) {
  const { t, i18n } = useTranslation();
  const { jobs, edit, refresh, select } = controller;
  const workspaces = useExtremeStore((s) => s.workspaces);
  const [deleting, setDeleting] = useState<Automation | null>(null);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const selected = jobs.find((job) => job.id === controller.selected);
  const now = useLocalMinute(selected?.status === "scheduled" ? selected.dueAt : undefined);
  const list = useRef<HTMLDivElement>(null);
  const listPosition = useRef(0);
  useEffect(() => {
    if (!selected && list.current) list.current.scrollTop = listPosition.current;
    setError("");
  }, [selected?.id]);

  const keyword = query.trim().toLowerCase();
  const serverFor = (spec: Automation["spec"]) => workspaces.find(
    (w) => w.id === spec.workspaceId && w.serverId === spec.serverId);
  const matching = jobs.filter((job) => {
    if (!keyword) return true;
    const { spec } = job;
    const workspace = serverFor(spec);
    return [spec.title, spec.repo, spec.target, spec.fileName, workspace?.server, workspace?.host]
      .some((text) => text?.toLowerCase().includes(keyword));
  });
  const filters = ([
    ["all", t("全部")], ["running", t("执行中")], ["scheduled", t("待执行")],
    ["draft", t("待确认")], ["paused", t("已暂停")], ["history", t("历史记录")],
  ] as const).map(([key, label]) => ({
    key, label, count: key === "all" ? matching.length : matching.filter((job) => category(job) === key).length,
  }));
  const visible = selected ? [] : matching.filter(job => filter === "all" || category(job) === filter).sort((a, b) => {
    const rank = (job: Automation) => filters.findIndex((f) => f.key === category(job));
    return rank(a) - rank(b) || (isHistory(a) ? b.updatedAt - a.updatedAt :
      (a.dueAt || Infinity) - (b.dueAt || Infinity) || a.updatedAt - b.updatedAt);
  });

  const change = async (job: Automation, action: "pause" | "delete") => {
    setPending(true);
    setError("");
    try {
      await controller.change(job, action);
      setDeleting(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      void refresh();
    } finally {
      setPending(false);
    }
  };
  const create = () => {
    const store = useExtremeStore.getState();
    const id = store.workspaceId ?? store.ensureWorkspace();
    const target = useExtremeStore.getState().workspaces.find((item) => item.id === id && item.serverId);
    if (!target && !workspaces.some((w) => w.serverId)) return onNew();
    edit({ spec: emptySpec(target?.id ?? "", target?.serverId ?? "", i18n.language), dueAt: 0 });
  };
  const reload = async () => {
    setRefreshing(true);
    setError("");
    try { await refresh(); } finally { setRefreshing(false); }
  };
  const width = "mx-auto w-full max-w-[940px] px-7 max-[620px]:px-4";
  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-tl-panel border-l border-t border-hairline bg-content text-fg">
      <header className={cn(width, "flex shrink-0 flex-wrap items-center gap-2 pb-4 pt-5")}>
        {selected ? (
          <nav className="mr-auto flex min-w-0 items-center gap-1 text-13 text-fg-muted">
            <Button className="-ml-2 px-2" aria-label={t("查看全部自动化任务")} onClick={() => select(null)}>
              <Workflow size={16} aria-hidden="true" />{t("自动化任务")}
            </Button>
            <ChevronRight size={13} />
            <span className="ml-1">{t("任务详情")}</span>
          </nav>
        ) : <h1 className="mr-auto flex items-center gap-2 text-[19px] font-semibold">
          <Workflow size={20} aria-hidden="true" />{t("自动化任务")}
        </h1>}
        <Tooltip label={t("刷新")}>
          <Button className="w-[30px] p-0" onClick={() => void reload()} disabled={refreshing}
            aria-busy={refreshing} aria-label={t("刷新")}>
            <RefreshCw size={15} className={refreshing ? "motion-safe:animate-spin" : ""} />
          </Button>
        </Tooltip>
        {!selected && <Button variant="contrast" onClick={create}><Plus size={14} />{t("新建自动化任务")}</Button>}
      </header>
      {(controller.error || (error && !deleting)) &&
        <p className={cn(width, "mb-2 break-words text-12 text-danger")} role="alert">{controller.error || error}</p>}
      {selected ? (
        <div key={selected.id} className="min-h-0 flex-1 overflow-y-auto">
          <div className={cn(width, "pt-2 motion-safe:animate-[ops-fade_140ms_ease-out]")}>
            <AutomationDetail job={selected} now={now} pending={pending} edit={edit} onChat={onChat}
              onDelete={() => { setError(""); setDeleting(selected); }}
              onPause={() => void change(selected, "pause")} />
          </div>
        </div>
      ) : (
        <div ref={list} className="-mt-1 min-h-0 flex-1 scroll-pt-1 overflow-y-auto pt-1"
          onScroll={(e) => { listPosition.current = e.currentTarget.scrollTop; }}>
          <div className={cn(width, "pb-8")}>
            {!jobs.length && filter === "all" && !query ? <div className="flex flex-col items-center gap-3 py-16 text-center">
              <Workflow size={28} aria-hidden="true" className="text-fg-muted" />
              <h2 className="text-14 font-medium">{t("安排一次巡检或发布")}</h2>
              <p className="max-w-md text-13 leading-6 text-fg-muted">{t("也可以在对话里附上 ZIP 或 Git 地址，说「明天下午五点更新到 /opt/my-app/dist，检查通过再替换」。")}</p>
              {!workspaces.some((w) => w.serverId) && <Button variant="secondary" onClick={onNew}>{t("先连接服务器")}</Button>}
            </div> : <>
              <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap gap-1" role="group" aria-label={t("任务状态")}>
                  <MacSegmentGroup value={filter}>
                    {filters.filter((f) => f.count || f.key === filter || f.key === "all").map(({ key, label, count }) => (
                      <Button key={key} size="sm" aria-pressed={filter === key} onClick={() => setFilter(key)}
                        className="gap-1.5 aria-pressed:bg-fg/[0.07] aria-pressed:text-fg">
                        {label}<span className="text-11 tabular-nums opacity-65">{count}</span>
                      </Button>
                    ))}
                  </MacSegmentGroup>
                </div>
                <SearchField containerClassName="min-w-0 flex-1 basis-48 max-w-72" value={query}
                  onChange={setQuery} aria-label={t("搜索任务、服务器或发布目录")} placeholder={t("搜索任务、服务器或发布目录")} />
              </div>
              {!visible.length && <div className="space-y-2 py-10 text-center text-13 text-fg-muted">
                <p role="status">{t("没有匹配的任务")}</p>
                <Button variant="secondary" size="sm" onClick={() => { setFilter("all"); setQuery(""); }}>
                  {t("清除筛选")}
                </Button>
              </div>}
              <ul className="@container divide-y divide-line/50">
                {visible.map((job) => {
                  const { spec, dueAt } = job;
                  const deploy = spec.kind === "deploy";
                  const server = serverFor(spec)?.server || t("原对话不可用");
                  const frequency = frequencyOf(spec.schedule);
                  const subtitle = [server, deploy ? t("静态站点发布") : t("只读巡检"),
                    frequency !== "once" && t(frequencyNames[frequency]), deploy && spec.target].filter(Boolean).join(" · ");
                  return (
                    <li key={job.id}>
                      <button type="button" onClick={() => select(job.id)}
                        className="group flex w-full cursor-pointer items-center gap-3 rounded-lg px-2 py-3.5 text-left transition-colors hover:bg-fg/[0.04] focus-visible:bg-fg/[0.04] focus-visible:outline-2 focus-visible:outline-accent">
                        <span className="grid size-6 shrink-0 place-items-center text-fg-muted transition-colors group-hover:text-fg group-focus-visible:text-fg">
                          <AutomationKindIcon spec={spec} />
                        </span>
                        <span className="grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_fit-content(43%)] items-center gap-x-4 gap-y-1 @[600px]:grid-cols-[minmax(0,1fr)_auto_8rem]">
                          <span className="min-w-0">
                            <span className="block truncate text-14 font-medium" title={spec.title}>{spec.title || t("未命名任务")}</span>
                            <span className="mt-1 block truncate text-12 text-fg-muted" title={subtitle}>{subtitle}</span>
                          </span>
                          <span className="order-last col-span-2 text-12 tabular-nums text-fg-muted @[600px]:order-none @[600px]:col-span-1">
                            {dueAt ? scheduleTime(dueAt, i18n.language) : t("待设置时间")}
                          </span>
                          <span className="inline-flex min-w-0 justify-end"><AutomationStatus job={job} now={now} /></span>
                        </span>
                        <ChevronRight size={14} className="hidden shrink-0 text-fg-subtle transition-transform @[480px]:inline motion-safe:group-hover:translate-x-0.5" />
                      </button>
                    </li>
                  );
                })}
              </ul>
              <p className="mt-5 text-12 text-fg-muted">{t("以本地电脑时间为准")} · {t("请保持应用运行和 SSH 在线，超时 5 分钟不补跑。")}</p>
            </>}
          </div>
        </div>
      )}
      <ConfirmDialog open={!!deleting} title={t("删除自动化任务")} description={deleting?.spec.title}
        danger pending={pending} error={error || undefined} onCancel={() => { setDeleting(null); setError(""); }}
        onConfirm={() => { if (deleting) void change(deleting, "delete"); }} />
    </section>
  );
}
