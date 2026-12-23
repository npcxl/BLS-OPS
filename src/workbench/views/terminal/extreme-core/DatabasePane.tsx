import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { onMac } from "@/platform/macos/bridge";
import { useContext, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Database, X, ShieldCheck, RefreshCw, Maximize2, ChevronsLeft, Activity, FileCode2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { useOpsLanguage } from "./view/ops-language";
import { DatabaseBrand } from "./DatabaseBrand";
import { DatabaseContext } from "./database-context";
import { PaneTabBar, type PaneTab } from "@/components/ui/pane-tab-bar";
import { ToolbarIcon } from "../ToolbarIcon";
import { WorkspaceOpenTabsButton } from "./WorkspaceOpenTabsButton";
import { DatabaseObjectsPane } from "./DatabaseObjectsPane";
import { QueryTools, DatabaseHistory } from "./DatabaseQueryTools";
import { DatabaseMonitor, ConnectionTools, QueryProgress } from "./DatabaseOperations";
import { databaseTabs } from "./database-tabs";
import { isPg, type DatabaseTab } from "./database-workspace";
import { SqlBlock } from "./ReplyCodeBlock";
import { AgentApprovalCard } from "./AgentApprovalCard";
import { Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import type { DatabaseGrant } from "@/api/types/database";
import { grantLabel } from "./database-actions";
import type { DatabaseConversation } from "./database-conversation";
import { useExtremeStore } from "@/stores/extreme-store";

const descriptions: Record<DatabaseGrant, string> = {
  read: "查看库表、索引和查询结果",
  create: "新建库、表、索引或插入数据",
  change: "更新数据、修改结构或设置键过期时间",
  delete: "删除数据、删除对象或清空表",
  maintain: "分析统计信息、整理空间或重建索引",
  listen: "定时查询或订阅 Redis 频道",
};

export function DatabasePermissions({ task }: { task?: DatabaseConversation }) {
  const { t } = useTranslation();
  const [open, show] = useState(false);
  return <>
    <Button size="sm" onClick={() => show(true)} aria-label={t("数据库权限")}>
      <ShieldCheck size={14}/>{task && task.grants.length > 1
        ? t("数据库权限") + " · " + task.grants.length : t("只读")}
    </Button>
    {open && task && <Modal open title={t("数据库权限")} width={460} onClose={() => show(false)}
      footer={<Button variant="primary" onClick={() => show(false)}>{t("完成")}</Button>}>
      <div className="space-y-3 text-13">
        <p className="break-all font-medium">{task.name} · {task.database}</p>
        <p className="text-12 text-fg-muted">{t("仅对本次任务连接有效。重新连接后恢复只读，写操作仍需逐次确认。")}</p>
        {task.target?.profile.read_only && <p className="text-warning">{t("此连接已设为只读")}</p>}
        {(Object.keys(grantLabel) as DatabaseGrant[]).filter(key =>
          !task.redis || ["read", "change", "listen"].includes(key)).map(key =>
          <label key={key} className="flex items-center gap-3 rounded-lg p-2 hover:bg-fg/[0.04]">
            <input type="checkbox" aria-label={t(grantLabel[key])} checked={task.grants.includes(key)}
              disabled={!task.target || key === "read" || task.busy || (key !== "listen" && task.target.profile.read_only)}
              onChange={e => task.setGrant(key, e.target.checked)}/>
            <span><strong className="font-medium">{t(grantLabel[key])}</strong>
              <span className="block text-12 text-fg-muted">{t(descriptions[key])}</span></span>
          </label>)}
        <p className="text-11 text-fg-muted">{t("请使用最小权限账号。语句检查无法识别所有触发器和函数的副作用。")}</p>
      </div>
    </Modal>}
  </>;
}

export function DatabaseStatus({ task, toggle, welcome = false, paneShown, trailing }: {
  task?: DatabaseConversation; toggle: () => void; welcome?: boolean; paneShown: boolean; trailing?: React.ReactNode;
}) {
  const { t } = useTranslation();
  return <div className={"flex min-w-0 max-w-full shrink-0 items-center text-12 text-fg-muted " +
    (welcome ? "justify-center gap-1" : "gap-2 px-4 py-2")}>
    {task ? <DatabaseBrand task={task} size={welcome ? 15 : 19} showName/> : !welcome && <Database size={14}/>}
    {!welcome && task?.database && <button type="button" className="min-w-0 truncate rounded-md px-2 py-1 hover:bg-fg/[0.06]"
      title={t(task.redis ? "浏览键" : "浏览库表")} onClick={() => task.openPane("objects")}>/ {task.database}</button>}
    {task?.connecting && <span role="status">{t("正在连接…")}</span>}
    {task && !task.target && !task.connecting && <Button size="xs" onClick={() => void task.connect()}>{t("连接")}</Button>}
    {task?.watch && <span className="text-11">{t("执行中")} · {task.watch.limit / 1000}s</span>}
    {task?.listening && <Button size="xs" className={task.redis ? "text-success" : undefined} onClick={() => task.openPane("monitor")}>{t(task.monitorLabel)}</Button>}
    <Button variant="ghost" size="sm" className={welcome ? undefined : "ml-auto"} aria-expanded={paneShown} onClick={toggle}>
      {welcome && <FileCode2 size={14}/>}
      {t(welcome ? paneShown ? "收起查询工作区" : "打开查询工作区（可选）" : "查询工作区")}
    </Button>
    {!welcome && trailing}
  </div>;
}

/** 数据库沿用任务工具入口，只显示当前连接可用的操作。 */
export function DatabaseTaskTools({ task, close }: { task: DatabaseConversation; close: () => void }) {
  const { t } = useTranslation();
  const l = useOpsLanguage();
  return (
    <Modal open title={l("任务工具", "Task tools")} width={540} onClose={close}>
      <div className="space-y-3 text-12">
        <div className="flex flex-wrap items-center gap-1">
          {databaseTabs(task.redis).map(({ id, shortcut, icon: Icon }) =>
            <Button key={id} size="sm" variant="ghost" onClick={() => { close(); task.openPane(id); }}>
              <Icon size={14}/>{t(shortcut)}
            </Button>)}
        </div>
        <ConnectionTools task={task} onDraft={close}/>
      </div>
    </Modal>
  );
}

// Advisory only. Permission decisions always use the backend classification.
function QueryHints({ sql }: { sql: string }) {
  const { t } = useTranslation();
  const hints = [
    /\bSELECT\s+\*/i.test(sql) && t("只选需要的列，减少读取和传输。"),
    /\bFROM\b/i.test(sql) && !/\bWHERE\b/i.test(sql) && t("检查能否按时间或主键缩小扫描范围。"),
    /\b(ORDER|GROUP)\s+BY\b|\bJOIN\b/i.test(sql) && t("检查排序、分组和关联列的索引及执行计划。"),
    /\bLIKE\s*'%/i.test(sql) && t("前置通配符可能导致索引失效。"),
  ].filter(Boolean);
  if (!hints.length) return null;
  return <ul className="list-disc space-y-1 pl-5 text-12 text-fg-muted">
    {hints.map(hint => <li key={String(hint)}>{hint}</li>)}
  </ul>;
}

export function SlowQueryDialog({ task, optimize }: {
  task: DatabaseConversation;
  optimize: (sql: string) => void;
}) {
  const { t } = useTranslation();
  const watch = task.watch!;
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, []);
  const elapsed = Math.max(0, Math.floor((now - watch.started) / 1000));
  return <Modal open title={t("查询仍在运行")} width={560} closeOnBackdrop={false} onClose={watch.wait}
    footer={<>
      <Button onClick={watch.wait}>{t("继续等待")}</Button>
      {watch.read && <Button variant="secondary" onClick={() => {
        watch.stop();
        optimize(watch.sql);
      }}>{t("停止并准备优化")}</Button>}
      <Button variant="danger" onClick={watch.stop}>{t("停止查询")}</Button>
    </>}>
    <div className="space-y-3 text-13">
      <strong>{task.name} · {task.database} · {task.endpoint}</strong>
      <p>{t("已用 {{elapsed}} 秒，到 {{limit}} 秒自动请求取消。继续等待不会延长上限。", {
        elapsed, limit: watch.limit / 1000,
      })}</p>
      <pre className="ops-scroll max-h-48 select-text overflow-auto whitespace-pre-wrap break-all rounded-lg bg-fg/[0.04] p-3">{watch.sql}</pre>
      {watch.read && <QueryHints sql={watch.sql}/>}
      <p className="text-12 text-fg-muted">{watch.read ?
        t("长查询可能占用连接或等锁。优化会把语句放进草稿，不会自动发送或重跑。") :
        t("取消写操作不代表已经回滚，请核实数据库状态后再决定下一步。")}</p>
    </div>
  </Modal>;
}

export function DatabaseInlineApproval({ turnId }: { turnId: string }) {
  const { task } = useContext(DatabaseContext);
  return task?.proposal?.turnId === turnId ? <DatabaseApproval task={task} inline/> : null;
}

export function DatabaseApproval({ task, inline = false }: { task: DatabaseConversation; inline?: boolean }) {
  const { t } = useTranslation();
  const proposal = task.proposal;
  const [checked, setChecked] = useState("");
  useEffect(() => setChecked(""), [proposal]);
  if (!proposal) return task.watch?.stopping ?
    <p role="status" className="mx-6 text-12 text-warning">{t("正在请求数据库停止，请等待确认…")}</p> :
    task.error ? <p role="alert" className="mx-6 break-all text-12 text-danger">{task.error}</p> : null;
  if (proposal.turnId && !inline) return null;
  const read = proposal.kind === "read";
  const destructive = proposal.kind === "delete";
  const name = task.name || task.profileId;
  const impact = read ? t("查询结果将发送给所选模型。") : destructive ?
    t("删除或清空数据可能无法恢复。请确认已有可用备份。") :
    t("将更改数据库，不会自动备份。请核对目标、影响范围和回滚方案。");
  return <AgentApprovalCard key={proposal.id} phase="pending" approval={{
    taskId: proposal.turnId ?? task.owner, callId: proposal.id, stepIndex: 0, workspaceId: task.owner,
    tool: "database", server: name, risk: read ? "read" : destructive ? "danger" : "write",
    command: proposal.text, cwd: "", deadline: proposal.deadline,
    summary: read ? t("确认只读查询") : t("确认执行") + " · " + t(grantLabel[proposal.kind]),
    impact: [task.endpoint, task.target?.profile.username, task.database].filter(Boolean).join(" · ") + "\n" + impact,
  }} onDecide={allow => {
    if (task.proposal === proposal) task.decide(allow, destructive ? checked : undefined);
  }} allowDisabled={destructive && checked !== name}
    commandPreview={!task.redis && <SqlBlock sql={proposal.text} allowDraft={false}/>}
    confirmationField={destructive && <label className="mx-4 mb-3 block text-12">
      {t("输入连接名称「{{name}}」确认删除", { name })}
      <input className="mt-1 block w-full rounded border border-line bg-transparent p-2" autoComplete="off"
        value={checked} onChange={e => setChecked(e.target.value)}/>
    </label>}/>;
}

export function DatabasePane({ task, width, overlay, expanded, onQuote }: {
  task: DatabaseConversation; width: number; overlay: boolean; expanded: boolean; onQuote: (text: string, analysisOnly?: boolean) => void;
}) {
  const { t } = useTranslation();
  const setView = useExtremeStore(s => s.setPaneView);
  const setWidth = useExtremeStore(s => s.setPaneWidth);
  const names = [...new Set([task.database, ...task.databases].filter(Boolean))];
  const [start, setStart] = useState<{ x: number; width: number }>();
  const [index, setIndex] = useState(String(task.index));
  useEffect(() => setIndex(String(task.index)), [task.index]);
  const tabs: PaneTab[] = databaseTabs(task.redis).map(({ id, label, icon }) => ({
    id, label: t(label), icon,
    badge: id === "monitor" && task.listening ? <span className="size-1.5 rounded-full bg-success"/> : undefined,
  }));
  const selectTab = (id: string) => task.openPane(id as DatabaseTab);
  const databaseLabel = isPg(task.target?.profile.engine) ? "Schema" : t("数据库名");
  const permissions = <DatabasePermissions task={task}/>;
  return <aside aria-label={t("查询工作区")} data-pane-view={expanded ? "expanded" : "split"}
    className={"extreme-core-frosted isolate flex min-h-0 min-w-0 shrink-0 flex-col overflow-hidden border-l border-line/70 bg-surface-1 text-12 " +
      (expanded ? "extreme-core-pane-expanded absolute inset-y-0 right-0 z-30" :
        overlay ? "absolute inset-y-0 right-0 z-30 max-w-full shadow-xl" : "relative")}
    style={expanded ? undefined : { width }}>
    {!expanded && <div role="separator" aria-orientation="vertical" aria-label={t("调整宽度")} tabIndex={0}
      aria-valuenow={Math.round(width)} aria-valuemin={300} aria-valuemax={Math.max(300, window.innerWidth - 96)}
      className="absolute inset-y-0 left-0 z-10 w-1 cursor-col-resize touch-none hover:bg-accent/40"
      onKeyDown={e => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        setWidth(width + (e.key === "ArrowLeft" ? 1 : -1) * (e.shiftKey ? 64 : 16));
      }}
      onPointerDown={e => { e.currentTarget.setPointerCapture(e.pointerId); setStart({ x: e.clientX, width }); }}
      onPointerMove={e => { if (start) setWidth(start.width + start.x - e.clientX, { persist: false }); }}
      onPointerUp={e => { if (start) setWidth(start.width + start.x - e.clientX); setStart(undefined); }}
      onLostPointerCapture={() => setStart(undefined)} />}
    <div className="flex shrink-0 items-center gap-1.5 px-3 pb-1 pt-2">
      <DatabaseBrand task={task} showName/>
      <span className="mr-auto"/>
      <Button size="xs" className="shrink-0" disabled={task.locked} onClick={() => task.target ? task.disconnect() : void task.connect()}>
        {task.connecting ? t("正在连接…") : task.target ? t("断开连接") : t("连接")}
      </Button>
      <ToolbarIcon label={t(expanded ? "返回分栏" : "展开视图")} icon={expanded ? ChevronsLeft : Maximize2}
        onClick={() => setView(expanded ? "split" : "expanded")}/>
      <ToolbarIcon label={t("关闭")} icon={X} onClick={() => setView("hidden")}/>
    </div>
    {task.target && <div className="flex shrink-0 items-center gap-2 px-3 pb-2">
      <span className="shrink-0 text-11 text-fg-muted">{databaseLabel}</span>
      {task.redis ? <>
        <input type="number" min="0" disabled={task.locked} value={index} aria-label={databaseLabel}
          className="w-16 rounded-md border border-line bg-transparent p-1" onChange={e => setIndex(e.target.value)}/>
        <Button size="xs" disabled={task.locked || !/^\d+$/.test(index) || index === task.database}
          onClick={() => void task.choose(index)}>{t("切换")}</Button>
        <strong className="shrink-0">DB {task.index}</strong>
      </> : <>
        <Select className="min-w-0 flex-1" ariaLabel={databaseLabel} value={task.database}
          options={names.map(value => ({ label: value, value }))} disabled={task.locked}
          onChange={name => void task.choose(name)}/>
        <ToolbarIcon icon={RefreshCw} disabled={task.locked} label={t("刷新库列表")} onClick={() => void task.loadDatabases()}/>
      </>}
      <span className="max-w-[40%] truncate text-11 text-fg-muted" title={task.endpoint}>
        {[task.target.profile.username, task.endpoint].filter(Boolean).join(" · ")}
      </span>
    </div>}
    <div className="extreme-core-pane-tabs shrink-0 border-b border-line/60 px-2 pb-1">
      {onMac() ? <div className="flex min-w-0 items-center gap-1">
        <MacSegmentedControl aria-label={t("查询工作区标签")} value={task.pane} onChange={selectTab}
          options={tabs.map(tab => ({ value: tab.id, label: tab.badge ? tab.label + " •" : tab.label }))}/>
        <WorkspaceOpenTabsButton tabs={tabs} activeTab={task.pane} onSelect={selectTab}/>
      </div> : <PaneTabBar tabs={tabs} value={task.pane} onChange={selectTab} ariaLabel={t("查询工作区标签")}
        trailing={<WorkspaceOpenTabsButton tabs={tabs} activeTab={task.pane} onSelect={selectTab}/>}/>}
    </div>
    <div className="ops-scroll flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-3">
      {task.review && <p role="alert" className="break-all text-warning">{task.review}
        <Button size="xs" disabled={!task.canResume} onClick={() => task.resumeQueue()}>{t("已核对，继续")}</Button></p>}
      {task.connectionNotice && <p role="status" className="break-all text-warning">{task.connectionNotice}</p>}
      {task.error && <p role="alert" className="break-all text-danger">{task.error}</p>}
      {task.watch && <QueryProgress watch={task.watch} stop={() => task.busy ? task.stop() : task.watch?.stop()}/>}
      {task.listening && task.pane !== "monitor" && <div className="flex items-center gap-2 rounded-lg bg-fg/[0.035] px-2">
        <Button size="xs" onClick={() => task.openPane("monitor")}><Activity size={12}/>{t(task.monitorLabel)}</Button>
        <Button size="xs" className="ml-auto" onClick={() => task.stopListening("manual")}>{t("停止监听")}</Button>
      </div>}
      {task.pane === "query" && <QueryTools task={task} onQuote={onQuote}/>}
      {task.pane === "objects" && <DatabaseObjectsPane key={task.database} task={task} onQuote={onQuote}/>}
      {task.pane === "history" && <DatabaseHistory task={task} onQuote={onQuote}/>}
      {task.pane === "monitor" && <DatabaseMonitor task={task}>{permissions}</DatabaseMonitor>}
      {task.pane === "connection" && <ConnectionTools task={task}>{permissions}</ConnectionTools>}
    </div>
  </aside>;
}
