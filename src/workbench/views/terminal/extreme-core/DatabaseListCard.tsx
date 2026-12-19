import { useContext, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronRight, Database, RefreshCw, Search } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { DatabaseBrand } from "./DatabaseBrand";
import { DatabaseContext } from "./database-context";
import { SqlBlock } from "./ReplyCodeBlock";
import type { DatabaseCard } from "./database-turn";
import { QueryResult } from "./DatabaseQueryResult";
import { ServiceCardReveal, ServiceRows, SERVICE_PREVIEW_COUNT, useServiceExpansion } from "./ServiceListMotion";


const titles = { databases: "数据库列表", tables: "数据表", schema: "表结构", result: "查询结果",
  scan: "扫描键", key: "查看键信息", expire: "设置键过期时间" };
const types: Record<string, string> = { database: "数据库", system: "系统库", table: "表", view: "视图",
  column: "字段", index: "索引" };

export function DatabaseListCard({ card, panel = false, fresh = false }: {
  card: DatabaseCard; panel?: boolean; fresh?: boolean;
}) {
  const { t } = useTranslation();
  const { task } = useContext(DatabaseContext);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("");
  const { expanded, transition, toggle, settle } = useServiceExpansion();
  const matching = task?.matches(card);
  const live = task?.results.get(card.id);
  const rows = live?.card.rows ?? card.rows;
  const needle = search.trim().toLowerCase();
  const visible = rows.filter(row => (!filter || row.kind === filter) &&
    [row.name, row.detail, row.database, t(types[row.kind] || row.kind)].join(" ").toLowerCase().includes(needle));
  const page = panel || expanded || transition === "closing" ? visible : visible.slice(0, SERVICE_PREVIEW_COUNT);
  const catalog = ["databases", "tables", "schema"].includes(card.kind);
  const disabled = !matching || task?.locked;
  const refresh = () => {
    if (card.kind === "databases") void task?.inspect(card, { tool: "databases" }, panel);
    if (card.kind === "tables" && card.database) void task?.inspect(card, { tool: "tables", database: card.database }, panel);
    if (card.kind === "schema" && card.database && card.table)
      void task?.inspect(card, { tool: "schema", database: card.database, table: card.table }, panel);
  };
  const choices = card.kind === "schema" ? ["column", "index"] : card.kind === "tables" ? ["table", "view"] : ["database", "system"];
  return <ServiceCardReveal fresh={fresh} panel={panel}>
    <section data-testid="database-list-card" data-kind={card.kind}
      className="my-2.5 min-h-0 w-full min-w-0 rounded-[12px] bg-fg/[0.03] p-1.5">
      <div className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5">
        <div className="flex min-w-0 items-center gap-2">
          {task && matching ? <DatabaseBrand task={task} size={16}/> : <Database size={13} className="shrink-0 text-accent"/>}
          <span className="truncate text-12 font-semibold text-fg">{t(titles[card.kind])}</span>
          {(catalog || (card.kind === "result" && card.affected == null) || card.kind === "scan") &&
            <span className="rounded-full bg-fg/[0.06] px-1.5 py-0.5 text-10 tabular-nums text-fg-subtle">
              {catalog && (needle || filter) ? visible.length + "/" : ""}{card.count}
            </span>}
        </div>
        <div className="flex min-w-0 items-center gap-1.5 text-11 text-fg-subtle">
          <span className="truncate">{[card.connection, card.database, card.table].filter(Boolean).join(" / ")}</span>
          {!live && <span className="shrink-0">{t("历史快照")}</span>}
          {catalog && (card.kind === "databases" || card.database) && <Button size="xs" disabled={disabled}
            onClick={refresh} aria-label={t("刷新")}><RefreshCw size={12}/></Button>}
          {!panel && live?.sql && matching && <Button size="xs" onClick={() => task?.newQuery(live.sql)}>{t("新建查询")}</Button>}
          {!panel && task && <Button size="xs" onClick={() => task.showCard(card)}>{t("在右侧查看")}</Button>}
        </div>
      </div>
      {panel && task?.busy && <p role="status" className="px-3 py-1 text-11 text-fg-muted">{t("处理中…")}</p>}
      {catalog && <>
        {(rows.length > SERVICE_PREVIEW_COUNT || card.kind === "schema" || panel) &&
          <div className="flex flex-wrap items-center gap-2 px-2.5 py-1.5">
            <label className="relative min-w-28 flex-1">
              <Search size={12} className="absolute left-2 top-2 text-fg-subtle"/>
              <input value={search} onChange={e => setSearch(e.target.value)} placeholder={t("搜索名称或类型")}
                aria-label={t("搜索名称或类型")} className="h-7 w-full rounded-[8px] bg-fg/[0.045] pl-7 pr-2 text-11 outline-none focus:bg-fg/[0.07]"/>
            </label>
            <div className="flex items-center gap-1">
              {["", ...choices].map(kind => <button type="button" key={kind} aria-pressed={filter === kind}
                className="h-5 cursor-pointer rounded-full px-2 text-10 font-medium text-fg-subtle hover:bg-fg/[0.055] aria-pressed:bg-fg/[0.085] aria-pressed:text-fg"
                onClick={() => setFilter(kind)}>{t(types[kind] || "全部")}</button>)}
            </div>
          </div>}
        <div role="list" className="mt-0.5 flex flex-col gap-0.5">
          {!visible.length && <p className="p-3 text-center text-11 text-fg-subtle">{t("没有匹配的对象")}</p>}
          <ServiceRows panel={panel} transition={transition} settle={settle}>
            {page.map((row, index) => {
              const database = row.database || card.database;
              const canOpen = card.kind === "databases" || (card.kind === "tables" && !!database);
              const open = () => {
                if (card.kind === "databases") void task?.inspect(card, { tool: "tables", database: row.name }, panel);
                else if (database) void task?.inspect(card, { tool: "schema", database, table: row.name }, true);
              };
              const detail = [row.database, row.detail, row.estimate != null ? t("约 {{n}} 行", { n: row.estimate }) : "",
                row.nullable === false ? "NOT NULL" : ""].filter(Boolean).join(" · ");
              const body = <>
                <span className="flex min-w-0 items-center gap-1.5">
                  <span className="size-1.5 shrink-0 rounded-full bg-accent/70" aria-hidden="true"/>
                  <span title={row.name} className="min-w-0 truncate font-mono text-12 font-semibold text-fg select-text">{row.name}</span>
                  <span className="shrink-0 rounded-[6px] bg-fg/[0.06] px-1.5 py-0.5 text-10 text-fg-muted">{t(types[row.kind] || row.kind)}</span>
                  {(row.primary || row.unique) && <span className="shrink-0 text-10 text-accent">{t(row.primary ? "主键" : "唯一")}</span>}
                </span>
                {detail && <span className="mt-0.5 block truncate pl-3 text-11 text-fg-subtle select-text" title={detail}>{detail}</span>}
              </>;
              return <div key={index} role="listitem" className="group flex flex-wrap items-center justify-between gap-2 rounded-[10px] px-2.5 py-2 transition-colors hover:bg-fg/[0.055]">
                {canOpen ? <button type="button" className="min-w-24 flex-1 cursor-pointer text-left" disabled={disabled}
                  onClick={open}>{body}</button> : <div className="min-w-0 flex-1">{body}</div>}
                {canOpen && <div className="flex shrink-0 items-center gap-1">
                  <Button size="sm" variant="secondary" disabled={disabled} onClick={open}>
                    {t(card.kind === "databases" ? "查看表" : "详情")}<ChevronRight size={11}/>
                  </Button>
                  {card.kind === "tables" && database && <Button size="sm" className="bg-accent/10 text-accent" disabled={!matching}
                    onClick={() => task?.draftQuery(card, database, row.name)}>{t("查询")}</Button>}
                </div>}
              </div>;
            })}
          </ServiceRows>
        </div>
        {!panel && visible.length > SERVICE_PREVIEW_COUNT && <button type="button" onClick={toggle} aria-expanded={expanded}
          className="mt-1 flex w-full items-center justify-center gap-1 rounded-lg py-2 text-11 text-fg-muted hover:bg-fg/[0.05]">
          {expanded ? t("收起") : t("展开全部 {{n}} 项", { n: visible.length })}<ChevronDown size={12} className={expanded ? "rotate-180" : ""}/>
        </button>}
        {rows.length < card.count && <p className="p-2 text-11 text-fg-subtle">{t("结果已截断")}</p>}
        {card.kind === "schema" && card.database && card.table && <Button variant="secondary" size="sm" disabled={!matching}
          onClick={() => task?.draftQuery(card, card.database!, card.table!)}>{t("新建查询")}</Button>}
      </>}
      {live?.sql && <details className="mx-2 mb-2 text-11" open={panel || undefined}>
        <summary className="cursor-pointer">{t("查询语句")}</summary>
        <SqlBlock sql={live.sql} allowDraft={false}/>
      </details>}
      {!catalog && (live ? <div className={panel ? "flex min-h-40 flex-col" : "flex max-h-64 flex-col"}>
        <QueryResult result={live.result} tools={panel}
          onKey={panel && !disabled && task?.redis && live.scan && card.database === task.database
            ? key => void task.browse({ tool: "key", index: task.index, key }, card) : undefined}/>
        {panel && task?.redis && live.scan && card.database === task.database && live.scan.cursor > 0 &&
          <Button size="sm" disabled={disabled || !Number.isSafeInteger(live.scan.cursor)}
            onClick={() => void task.browse({ tool: "scan", index: task.index, ...live.scan! }, card)}>{t("继续扫描")}</Button>}
      </div> : <p className="px-3 py-2 text-11 text-fg-muted">{t("原始结果仅在本次连接中显示")}</p>)}
      {(!live || catalog) && (card.elapsed != null || card.truncated || card.affected != null) && <p className="px-2.5 py-1 text-11 text-fg-muted">
        {[card.elapsed != null ? card.elapsed + " ms" : "", card.affected != null ? t("影响 {{n}} 行", { n: card.affected }) : "",
          card.truncated ? t("结果已截断") : ""].filter(Boolean).join(" · ")}
      </p>}
    </section>
  </ServiceCardReveal>;
}
