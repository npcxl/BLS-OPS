import { nativeReady } from "@/platform/macos/bridge";
import { commentKey, commentLines } from "@/platform/macos/keys";
import { statementAtCursor } from "../../database/sql-split";
import { engineMeta } from "../../database/db-engines";
import { useLayoutEffect, useRef, useState } from "react";
import type { TFunction } from "i18next";
import type { DbEngine } from "@/api/types/database";
import { useTranslation } from "react-i18next";
import { Activity, Copy, FileCode2, FolderOpen, Play, Plus, Save, Search, Square, Star, Trash2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { PaneTabBar } from "@/components/ui/pane-tab-bar";
import { databaseApi } from "@/api/ops-api";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { useExtremeStore } from "@/stores/extreme-store";
import { ToolbarIcon } from "../ToolbarIcon";
import { formatSql } from "../../database/sql-format";
import { describeError, grantLabel } from "./database-actions";
import type { DatabaseConversation } from "./database-conversation";
import { planDraft, type HistoryEntry } from "./database-workspace";
import { QueryResult } from "./DatabaseQueryResult";

type Props = { task: DatabaseConversation; onQuote: (text: string, analysisOnly?: boolean) => void };

export function QueryTools({ task, onQuote }: Props) {
  const { t } = useTranslation();
  const q = task.query;
  const editor = useRef<HTMLTextAreaElement>(null);
  const [selection, setSelection] = useState("");
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [files, setFiles] = useState(false);
  const pane = useExtremeStore(s => s.paneView);
  useLayoutEffect(() => {
    const node = editor.current;
    const range = q.selection;
    if (node && range) node.setSelectionRange(range.start, range.end, range.direction);
    setSelection(range ? q.text.slice(range.start, range.end).trim() : "");
    setNotice("");
    setError("");
    return () => {
      if (node) q.selection = { start: node.selectionStart, end: node.selectionEnd, direction: node.selectionDirection };
    };
  }, [q]);
  const activeText = selection || q.text;
  const locked = task.locked || !!task.review || !task.target;
  const run = () => {
    const node = editor.current;
    const selected = node?.value.slice(node.selectionStart, node.selectionEnd).trim();
    if (!locked) void task.runQuery(selected || undefined);
  };
  const plan = task.target && !task.redis && planDraft(task.target.profile.engine, activeText);
  const file = async (open: boolean) => {
    const target = task.target;
    const database = task.database;
    setFiles(true);
    setNotice("");
    setError("");
    try {
      if (open) {
        const data = await databaseApi.openSqlFile();
        if (data && task.target === target && task.database === database &&
            useExtremeStore.getState().workspaceId === task.owner) task.newQuery(data.content);
      } else {
        const path = await databaseApi.saveSqlFile(q.text, "query-" + q.id);
        if (path) setNotice(t("已保存到 {{path}}", { path }));
      }
    } catch (e) { setError(describeError(e)); }
    finally { setFiles(false); }
  };
  return <>
    <PaneTabBar size="sm" ariaLabel={t("查询标签")} value={String(q.id)}
      tabs={(task.preview ? [task.preview, ...task.queries] : task.queries).map(tab => ({
        id: String(tab.id), label: tab === task.preview ? t("对话结果") : t("查询") + " " + tab.id,
        title: tab.text.trim().slice(0, 100) || undefined,
        onClose: task.busy ? undefined : () => task.closeQuery(tab.id) }))}
      onChange={id => task.selectQuery(Number(id))}
      trailing={<Button size="xs" className="whitespace-nowrap" onClick={() => task.newQuery()}>
        <Plus size={12}/>{t("新建查询")}</Button>}/>
    <div className="flex shrink-0 flex-wrap items-center gap-1">
      <Button variant="primary" size="sm" disabled={locked || (!task.redis && !activeText.trim())} onClick={run}>
        <Play size={11}/>{selection ? t("执行选中") : task.redis ? "SCAN" : t("执行查询")}
      </Button>
      {task.busy && <Button size="sm" disabled={task.watch?.stopping} onClick={() => task.stop()}>
        <Square size={11}/>{t("停止")}</Button>}
      {!task.redis && <>
        <Button size="xs" disabled={!q.text.trim() || locked} onClick={() => {
          const formatted = formatSql(q.text);
          if (formatted !== q.text) task.newQuery(formatted);
        }}>{t("格式化副本")}</Button>
        <Button size="xs" title={t("仅为 SELECT 生成 EXPLAIN 草稿")} disabled={locked || !plan}
          onClick={() => { if (plan) task.newQuery(plan); }}>{t("执行计划")}</Button>
        <span className="ml-auto flex">
          <ToolbarIcon icon={FolderOpen} label={t("打开 SQL 文件")} disabled={files || locked} onClick={() => void file(true)}/>
          <ToolbarIcon icon={Save} label={t("另存 SQL 文件")} disabled={files || !q.text.trim()} onClick={() => void file(false)}/>
        </span>
      </>}
    </div>
    {(notice || error) && <p role="status" className={"truncate text-11 " + (error ? "text-danger" : "text-fg-muted")}
      title={error || notice}>{error || notice}</p>}
    <textarea key={"editor:" + q.id} ref={editor} className={"ops-scroll min-h-20 min-w-0 max-h-[48%] shrink-0 resize-y rounded-[10px] border border-line bg-fg/[0.015] p-3 font-mono text-13 leading-5 " +
      (task.redis ? "h-20" : pane === "expanded" ? "h-[34%]" : "h-[26%]")}
      value={q.text} spellCheck={false} aria-label={t("查询语句")} placeholder={task.redis ? t("键匹配模式，例如 order:*") : "SELECT …"}
      onChange={e => { q.text = e.target.value; q.selection = undefined; setSelection(""); task.update(); }}
      onSelect={e => { const n = e.currentTarget; q.selection = { start: n.selectionStart, end: n.selectionEnd, direction: n.selectionDirection }; setSelection(n.value.slice(n.selectionStart, n.selectionEnd).trim()); }}
      onKeyDown={e => {
        if ((e.metaKey || e.ctrlKey) && e.key === "Enter" && !e.nativeEvent.isComposing) {
          e.preventDefault();
          if (e.repeat) return;
          const node = e.currentTarget;
          if (nativeReady() && e.metaKey && !task.redis && !locked && task.target && node.selectionStart === node.selectionEnd) {
            const statement = statementAtCursor(q.text, node.selectionStart, engineMeta(task.target.profile.engine).descriptor?.dialect_rules);
            if (statement.trim()) void task.runQuery(statement);
          } else run();
        } else if (!task.redis && commentKey(e)) {
          const node = e.currentTarget;
          const { from, to, text } = commentLines(q.text, node.selectionStart, node.selectionEnd);
          node.setRangeText(text, from, to, "select");
          q.text = node.value;
          q.selection = { start: from, end: from + text.length, direction: "forward" };
          setSelection(text.trim());
          task.update();
        }
      }}/>
    <div className="flex flex-wrap items-center gap-1">
      {!task.redis && <Button size="xs" disabled={!activeText.trim()}
        onClick={() => onQuote(t("只分析以下慢查询，给出索引、过滤条件和执行计划优化建议，不要执行 SQL。") + "\n" + activeText, true)}>
        {t("优化建议")}
      </Button>}
      <Button size="xs" disabled={!activeText.trim()} onClick={() => onQuote(activeText)}>{t("引用到对话")}</Button>
      {task.lastCard && !task.previewActive && <Button size="xs" onClick={() => task.showCard(task.lastCard!)}>{t("对话执行结果")}</Button>}
      <ToolbarIcon icon={Activity} label={t("监听")} active={task.listening} onClick={() => task.openPane("monitor")}/>
      <ToolbarIcon icon={Copy} label={t("复制语句")} disabled={!activeText} onClick={() => void copyTextWithFeedback(activeText)}/>
    </div>
    {q.executed && q.executed.trim() !== (q.text.trim() || (task.redis ? "*" : "")) &&
      <details key={"previous:" + q.id} className="shrink-0 text-11 text-fg-muted"><summary className="cursor-pointer">{t("下方结果对应之前执行的语句")}</summary>
        <pre className="max-h-20 select-text overflow-auto whitespace-pre-wrap break-all">{q.executed}</pre></details>}
    {q.result ? <QueryResult key={"result:" + q.id} result={q.result} tools/> :
      <div className="flex min-h-24 flex-1 flex-col items-center justify-center gap-2 rounded-[10px] bg-fg/[0.025] text-center text-fg-muted">
        <FileCode2 size={18}/><span>{t("执行后在这里查看结果")}</span>
        <div className="flex flex-wrap justify-center gap-1">
          <Button size="xs" onClick={() => task.openPane("objects")}>{t(task.redis ? "浏览键" : "浏览库表")}</Button>
          <Button size="xs" onClick={() => task.openPane("history")}>{t("查询历史")}</Button>
        </div>
      </div>}
    <div className="flex shrink-0 flex-wrap justify-between gap-1 text-11 text-fg-subtle">
      <span>{task.redis ? t("仅扫描键，不读取键值") : t("手动查询结果仅在本地显示，最多返回 50 行。")}</span>
      <kbd>{/mac/i.test(navigator.platform) ? "⌘" : "Ctrl"} + Enter</kbd>
    </div>
  </>;
}

const states = { checking: "待确认", running: "执行中", success: "已完成", blocked: "未执行", failed: "执行失败", cancelled: "查询已取消", review: "结果未知" };

// Clipboard output is an allowlist. Never fall back to a profile name, raw
// engine identifier, SQL, result data or error text.
const diagnosticEngines = new Map<DbEngine, string>([
  ["mysql", "MySQL"], ["mariadb", "MariaDB"], ["postgres", "PostgreSQL"], ["sqlite", "SQLite"],
  ["redis", "Redis"], ["tidb", "TiDB"], ["oceanbase_mysql", "OceanBase (MySQL)"], ["doris", "Apache Doris"],
  ["starrocks", "StarRocks"], ["aurora_mysql", "Aurora MySQL"], ["aurora_pg", "Aurora PostgreSQL"],
  ["cockroach", "CockroachDB"], ["sqlserver", "SQL Server"], ["oracle", "Oracle"],
  ["mongodb", "MongoDB"], ["clickhouse", "ClickHouse"],
]);

function diagnosticSummary({ engine, state, started, elapsed }: Pick<HistoryEntry, "engine" | "state" | "started" | "elapsed">, t: TFunction) {
  const lines: string[] = [];
  const name = engine && diagnosticEngines.get(engine);
  if (name) lines.push(t("引擎") + " · " + name);
  const status = Object.prototype.hasOwnProperty.call(states, state) ? states[state] : "结果未知";
  lines.push(t("运行状态") + " · " + t(status));
  // A blocked request only has a proposal timestamp and time spent waiting for approval.
  if (state !== "checking" && state !== "blocked") {
    if (Number.isSafeInteger(started) && started > 0 && started <= 8.64e15)
      lines.push(t("开始时间 (UTC)") + " · " + new Date(started).toISOString());
    if (elapsed != null && Number.isSafeInteger(elapsed) && elapsed >= 0)
      lines.push(t("查询耗时") + " · " + elapsed + " ms");
  }
  return lines.join("\n");
}

// 仅清理明确结束的记录。新增状态默认保留，尤其不能丢掉结果未知的请求。
function canClear(entry: HistoryEntry) {
  return !entry.pinned && ["success", "failed", "cancelled", "blocked"].includes(entry.state);
}

function historyCleanup(task: DatabaseConversation) {
  const target = task.target;
  const session = target?.session;
  if (!target || task.busy || task.connecting || target.profile.id !== task.profileId ||
      (!task.redis && (!session || session.state === "lost" || session.profile_id !== task.profileId))) return;
  const entries = task.journal.entries;
  const ids = new Set(entries.filter(canClear).map(entry => entry.id));
  if (!ids.size) return;
  return {
    task, target, revision: target.profile.updated_at, database: task.database,
    sessionId: session?.session_id, generation: session?.generation,
    entries, size: entries.length, ids,
  };
}

type Cleanup = NonNullable<ReturnType<typeof historyCleanup>>;

function stillCurrent(plan: Cleanup, task: DatabaseConversation) {
  const now = historyCleanup(task);
  return now && plan.task === task && useExtremeStore.getState().workspaceId === task.owner &&
    plan.target === now.target && plan.revision === now.revision && plan.database === now.database &&
    plan.sessionId === now.sessionId && plan.generation === now.generation &&
    plan.entries === now.entries && plan.size === now.size && plan.ids.size === now.ids.size &&
    [...now.ids].every(id => plan.ids.has(id));
}

export function DatabaseHistory({ task, onQuote }: Props) {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("");
  const [cleanup, setCleanup] = useState<Cleanup>();
  const [expired, setExpired] = useState(false);
  function invalidate() {
    setCleanup(undefined);
    setExpired(true);
  }
  // 连接与历史是可变对象。重绘时收回过期确认，点击时再同步复核一次。
  useLayoutEffect(() => {
    if (cleanup && !stillCurrent(cleanup, task)) invalidate();
  });
  function confirmCleanup() {
    if (!cleanup || !stillCurrent(cleanup, task)) return invalidate();
    task.journal.entries = task.journal.entries.filter(entry => !canClear(entry) || !cleanup.ids.has(entry.id));
    setCleanup(undefined);
    task.update();
  }
  const unknownNotice = t("结果未知。请在数据库端核实，切勿直接重试。");
  const needle = search.trim().toLowerCase();
  const entries = task.journal.entries.filter(e => {
    if (![e.database, e.text].join(" ").toLowerCase().includes(needle)) return false;
    switch (filter) {
      case "pinned": return e.pinned;
      case "slow": return e.slow;
      case "error": return ["failed", "review", "blocked"].includes(e.state);
      case "review": return e.state === "review";
      default: return true;
    }
  }).sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned));
  return <>
    <div className="flex items-center gap-2 rounded-[8px] bg-fg/[0.045] px-2">
      <Search size={13}/><input className="h-8 min-w-0 flex-1 bg-transparent outline-none" placeholder={t("搜索库名或语句")}
        aria-label={t("搜索库名或语句")} value={search} onChange={e => setSearch(e.target.value)}/>
      <ToolbarIcon icon={Trash2} label={t("清理查询历史")} disabled={!historyCleanup(task)}
        onClick={() => { setExpired(false); setCleanup(historyCleanup(task)); }}/>
    </div>
    {expired && <p role="status" className="text-12 text-warning">{t("连接或历史记录已变化，未清理。请重新核对。")}</p>}
    {cleanup && <ConfirmDialog open danger title={t("清理查询历史")} confirmLabel={t("确认清理")}
      description={<>
        <p>{t("将清理当前连接所有库的 {{n}} 条本地查询记录，包括当前筛选未显示的记录。", { n: cleanup.ids.size })}</p>
        <p className="mt-1">{t("保留收藏、待确认、执行中和结果未知的记录。")}</p>
      </>}
      onCancel={() => setCleanup(undefined)} onConfirm={confirmCleanup}/>}
    <div className="flex flex-wrap gap-1">
      {[["", "全部"], ["pinned", "收藏"], ["slow", "慢查询"], ["error", "异常"], ["review", states.review]].map(([key, name]) =>
        <Button key={key} size="xs" aria-pressed={filter === key} variant={filter === key ? "secondary" : "ghost"}
          onClick={() => setFilter(key)}>{t(name)}</Button>)}
    </div>
    {filter === "review" && entries.length > 0 && !task.review.endsWith(unknownNotice)
      ? <p className="text-12 leading-5 text-warning">{t("语句可能已执行。请先核实，切勿直接重试。")}</p>
      : <p className="text-11 text-fg-muted">{t("仅保留本次连接最近 50 条，断开后清空。打开语句不会自动执行。")}</p>}
    <div className="ops-scroll min-h-0 flex-1 divide-y divide-line overflow-auto">
      {!entries.length && <p className="py-10 text-center text-fg-muted">{t("暂无匹配记录")}</p>}
      {entries.map(e => <article key={e.id} className="space-y-1.5 py-2.5">
        <div className="flex flex-wrap items-center gap-2 text-11 text-fg-muted">
          <span className={e.state === "success" ? "text-success" : e.state === "failed" ? "text-danger" : "text-warning"}>
            {t(states[e.state])}</span>
          {e.slow && <span className="text-warning">{t("慢查询")}</span>}
          <span>{t(e.source === "chat" ? "对话" : "手动")}</span>
          {e.kind && <span>{t(grantLabel[e.kind])}</span>}
          <span className="ml-auto">{new Date(e.started).toLocaleTimeString()}</span>
          <ToolbarIcon icon={Star} label={t(e.pinned ? "取消收藏" : "收藏")} active={e.pinned}
            onClick={() => { e.pinned = !e.pinned; task.update(); }}/>
        </div>
        <pre className="ops-scroll max-h-32 select-text overflow-auto whitespace-pre-wrap break-all rounded-lg bg-fg/[0.035] p-2">{e.text}</pre>
        {e.detail && !(filter === "review" && e.detail === unknownNotice) &&
          <p className="select-text break-all text-11 text-warning">{e.detail}</p>}
        <div className="flex flex-wrap items-center gap-1 text-11 text-fg-muted">
          <span className="mr-auto break-all">{[e.database, e.elapsed != null && e.elapsed + " ms",
            e.rows != null && t("{{n}} 行", { n: e.rows }), e.affected != null && t("影响 {{n}} 行", { n: e.affected }),
            e.truncated && t("结果已截断")].filter(Boolean).join(" · ")}</span>
          <Button size="xs" onClick={() => void copyTextWithFeedback(diagnosticSummary(e, t))}>
            {t("复制诊断摘要")}
          </Button>
        </div>
        <div className="flex flex-wrap items-center justify-end gap-1">
          <ToolbarIcon icon={Copy} label={t("复制语句")} onClick={() => void copyTextWithFeedback(e.text)}/>
          <Button size="xs" onClick={() => onQuote(e.text)}>{t("引用到对话")}</Button>
          <Button size="xs" disabled={!task.target || e.database !== task.database || task.connecting}
            onClick={() => task.newQuery(e.text)}>{t(e.database === task.database ? "打开草稿" : "请先切换库")}</Button>
        </div>
      </article>)}
    </div>
  </>;
}
