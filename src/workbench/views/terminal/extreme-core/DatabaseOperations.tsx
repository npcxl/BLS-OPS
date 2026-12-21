import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Activity, FileCode2, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { grantLabel } from "./database-actions";
import type { DatabaseConversation } from "./database-conversation";
import { diagnosticDrafts, isPg } from "./database-workspace";
import { QueryResult } from "./DatabaseQueryResult";
import type { QueryWatch } from "./database-query-watch";

type Props = { task: DatabaseConversation; children?: ReactNode };

export function QueryProgress({ watch, stop }: { watch: QueryWatch; stop: () => void }) {
  const { t } = useTranslation();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [watch]);
  const elapsed = Math.max(0, Math.floor((now - watch.started) / 1000));
  return <div role="status" className="shrink-0 space-y-1 rounded-lg bg-fg/[0.04] px-2 py-1">
    <div className="flex items-center gap-2 text-11">
      <Activity size={13}/><span>{watch.stopping ? t("正在请求数据库停止，请等待确认…") : t("执行中")}</span>
      <span className="ml-auto tabular-nums">{elapsed}s / {watch.limit / 1000}s</span>
      <Button size="xs" disabled={watch.stopping} onClick={stop}>{t("停止查询")}</Button>
    </div>
    <code className="block truncate text-11 text-fg-muted" title={watch.sql}>{watch.sql}</code>
  </div>;
}

export function DatabaseMonitor({ task, children }: Props) {
  const { t } = useTranslation();
  const source = task.listening ? task.monitorSource : task.redis ? task.channel : task.query.text;
  const allowed = task.grants.includes("listen");
  return <div className="ops-scroll flex min-h-0 flex-1 flex-col gap-3 overflow-auto">
    <div className="space-y-2 rounded-[10px] bg-fg/[0.035] p-3">
      <div className="flex flex-wrap items-center gap-2">
        <Activity size={14}/><strong>{task.redis ? t("频道订阅") : t("只读查询监听")}</strong>
        <span role="status" className={"ml-auto text-11 " + (task.redis && task.listening ? "text-success" : "text-fg-muted")}>
          {t(task.monitorLabel)}</span>
      </div>
      {task.redis ? <input className="h-8 w-full rounded-md border border-line bg-surface-1 px-2" value={task.channel}
        aria-label={t("频道名称")} placeholder={t("频道名称")} disabled={task.listening}
        onChange={e => { task.channel = e.target.value; task.update(); }}/> :
        <>
          <pre className="ops-scroll max-h-32 select-text overflow-auto whitespace-pre-wrap break-all rounded-md bg-surface-1 p-2">
            {source || t("请先在查询页填写只读语句")}</pre>
          <div className="flex flex-wrap items-center gap-2">
            <span>{t("采样间隔")}</span>
            <Select ariaLabel={t("采样间隔")} value={String(task.interval)} disabled={task.listening}
              options={[10, 30, 60, 300].map(n => ({ label: n + " s", value: String(n) }))}
              onChange={value => { task.interval = Number(value); task.update(); }}/>
            <Button size="xs" onClick={() => task.openPane("query")}>{t("返回查询")}</Button>
          </div>
          <p className="text-11 text-fg-muted">{t("按启动时的完整语句采样，执行中跳过下一次采样，出错即停止。")}</p>
        </>}
      {!allowed && <p className="text-11 text-fg-muted">{t("请在数据库权限中开启监听。")}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Button variant={task.listening ? "secondary" : "primary"} size="sm"
          disabled={!task.listening && (!allowed || task.locked || !!task.review || !task.target || !source.trim())}
          onClick={() => task.listening ? task.stopListening("manual") : void task.listen()}>
          {t(task.listening ? "停止监听" : "开始监听")}
        </Button>
        {children}
      </div>
    </div>
    <div className="flex flex-wrap items-center gap-2 text-11 text-fg-muted">
      <span>{t(task.previousMonitor ? "上次连接的监听记录" : "记录")} · {task.sampleCount}</span>
      {task.lastSample != null && <span>
        {t(task.redis ? "最近更新" : task.previousMonitor ? "上次连接的成功样本" :
          task.listening ? "最近成功样本" : "停止前的成功样本")}{" "}
        {task.redis ? new Date(task.lastSample).toLocaleTimeString() : new Date(task.lastSample).toLocaleString()}
      </span>}
      <Button className="ml-auto" size="xs" disabled={!task.monitor} onClick={() => {
        task.monitor = task.lastSampleResult = "";
        task.sampleCount = 0;
        task.lastSample = undefined;
        task.update();
      }}>{t("清空记录")}</Button>
    </div>
    {task.lastSampleResult && <div className="flex min-h-36 flex-1 flex-col">
      <QueryResult result={task.lastSampleResult}/>
    </div>}
    {task.monitor && <pre className="ops-scroll min-h-24 flex-1 select-text overflow-auto whitespace-pre-wrap break-all rounded-lg bg-fg/[0.04] p-2 text-11">
      {task.monitor}</pre>}
  </div>;
}

export function ConnectionTools({ task, children, onDraft }: Props & { onDraft?: () => void }) {
  const { t } = useTranslation();
  const target = task.target;
  const slow = useExtremeSettingsStore(s => s.databaseSlowSeconds);
  const timeout = useExtremeSettingsStore(s => s.databaseTimeoutSeconds);
  const confirm = useExtremeSettingsStore(s => s.databaseConfirmRead);
  if (!target) return <p>{t("请先连接数据库")}</p>;
  const { profile, session } = target;
  const limit = Math.min((profile.query_timeout_ms || 60000) / 1000, timeout);
  const rows = [
    [t("引擎"), [profile.engine, session?.server_version || task.redisVersion].filter(Boolean).join(" · ")],
    [t("地址"), task.endpoint],
    [t("用户名"), profile.username],
    [t("数据库名"), isPg(profile.engine) ? profile.default_database : task.database],
    ["Schema", isPg(profile.engine) ? task.database : null],
    [t("会话"), session?.connection?.label],
    ["TLS", session ? session.tls_active ? [session.tls_version, session.tls_cipher].filter(Boolean).join(" · ") || t("已启用") :
      t("未启用") : undefined],
    [t("事务状态"), session?.transaction],
    [t("任务权限"), task.grants.map(k => t(grantLabel[k])).join(" · ")],
    [t("慢查询提醒"), task.redis ? null : Math.min(slow, limit * 0.8) + " s"],
    [t("查询超时"), task.redis ? null : limit + " s"],
    [t("对话只读 SQL 确认"), task.redis ? null : t(confirm ? "已启用" : "未启用")],
  ];
  return <div className="ops-scroll min-h-0 flex-1 space-y-4 overflow-auto">
    <div className="space-y-1 rounded-[10px] bg-fg/[0.03] p-3">
      <div className="flex flex-wrap items-center gap-2 pb-1">
        <strong className="mr-auto text-13">{t("连接信息")}</strong>
        <Button size="xs" disabled={task.locked} onClick={() => void task.refreshSession()}>
          <RefreshCw size={12}/>{t("刷新状态")}</Button>{children}
      </div>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2">
        {rows.filter(([, value]) => !!value).map(([label, value]) =>
          <div key={label} className="contents">
            <dt className="text-fg-muted">{label}</dt><dd className="select-text break-all text-right">{value}</dd>
          </div>)}
      </dl>
    </div>
    {!task.redis && <>
      <strong className="block">{t("运维诊断")}</strong>
      <p className="text-11 text-fg-muted">{t("按当前引擎生成只读草稿，检查后手动执行。可用性取决于版本和账号权限。")}</p>
      <div className="grid grid-cols-2 gap-1.5">
        {diagnosticDrafts(profile.engine).map(draft => <button key={draft.title} type="button"
          className="flex items-center gap-2 rounded-lg bg-fg/[0.04] p-3 text-left hover:bg-fg/[0.08]"
          title={draft.sql} onClick={() => { onDraft?.(); task.newQuery(draft.sql); }}>
          <FileCode2 size={14}/>{t(draft.title)}
        </button>)}
      </div>
    </>}
  </div>;
}
