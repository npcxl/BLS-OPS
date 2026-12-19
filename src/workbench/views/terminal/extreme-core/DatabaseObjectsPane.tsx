import { lazy, Suspense, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ChevronLeft, Copy, Database, Table2 } from "@/components/icons";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import type { DatabaseConversation } from "./database-conversation";
import { DatabaseListCard } from "./DatabaseListCard";
import { ToolbarIcon } from "../ToolbarIcon";
import { isPg } from "./database-workspace";

const DdlCode = lazy(() => import("../../database/DdlCode").then(m => ({ default: m.DdlCode })));

type Props = { task: DatabaseConversation; onQuote: (text: string) => void };

function SchemaTools({ task, onQuote }: Props) {
  const { t } = useTranslation();
  const [fields, setFields] = useState<string[]>([]);
  const [filter, setFilter] = useState("");
  const card = task.panelCard!;
  const schema = task.results.get(card.id)?.schema;
  if (!schema || !task.matches(card)) return null;
  const visible = schema.columns.filter(c => c.name.toLowerCase().includes(filter.trim().toLowerCase()));
  return <div className="space-y-2 pt-1">
    <details className="rounded-lg bg-fg/[0.035] p-2">
      <summary className="cursor-pointer font-medium">{t("选择字段生成查询")} · {schema.columns.length}</summary>
      <input aria-label={t("搜索字段")} placeholder={t("搜索字段")} className="my-2 h-7 w-full rounded-md bg-surface-1 px-2"
        value={filter} onChange={e => setFilter(e.target.value)}/>
      <div className="ops-scroll max-h-52 space-y-1 overflow-auto">
        {visible.map(c => <label key={c.name} className="flex items-center gap-2 rounded-md p-1 hover:bg-fg/[0.055]">
          <input type="checkbox" checked={fields.includes(c.name)}
            onChange={e => setFields(e.target.checked ? [...fields, c.name] : fields.filter(name => name !== c.name))}/>
          <span className="min-w-0 truncate font-mono" title={c.name}>{c.name}</span>
          <span className="ml-auto truncate text-11 text-fg-muted">{c.column_type || c.data_type}</span>
        </label>)}
      </div>
      <div className="mt-2 flex flex-wrap gap-2">
        <Button size="sm" variant="secondary" disabled={!fields.length}
          onClick={() => task.draftQuery(card, schema.database, schema.table, fields)}>
          {t("生成查询")} · {fields.length}
        </Button>
        <Button size="sm" onClick={() => setFields([])}>{t("清空选择")}</Button>
      </div>
    </details>
    {schema.create_sql && <details className="rounded-lg bg-fg/[0.035] p-2">
      <summary className="cursor-pointer font-medium">{t("建表语句")} · DDL</summary>
      <div className="my-2 h-56">
        <Suspense fallback={<pre>{schema.create_sql}</pre>}><DdlCode sql={schema.create_sql}/></Suspense>
      </div>
      <Button size="xs" onClick={() => void copyTextWithFeedback(schema.create_sql!)}><Copy size={12}/>{t("复制 DDL")}</Button>
    </details>}
    <Button size="xs" onClick={() => onQuote([schema.database + "." + schema.table,
      ...schema.columns.map(c => [c.name, c.column_type || c.data_type, c.primary_key ? "PRIMARY KEY" : ""].join(" ")),
      ...schema.indexes.map(i => i.name + " (" + i.columns.map(c => c.name).join(", ") + ")")].join("\n"))}>
      {t("引用表结构到对话")}
    </Button>
  </div>;
}

export function DatabaseObjectsPane({ task, onQuote }: Props) {
  const { t } = useTranslation();
  const card = task.panelCard;
  const connected = task.target && !task.locked;
  const pg = isPg(task.target?.profile.engine);
  const [search, setSearch] = useState(task.pattern);
  const scan = () => {
    task.pattern = search.trim() || "*";
    void task.browse({ tool: "scan", pattern: task.pattern, cursor: 0, index: task.index });
  };
  return <>
    <div className="flex shrink-0 flex-wrap items-center gap-1">
      {task.canGoBack && <ToolbarIcon label={t("上一级")} icon={ChevronLeft} disabled={task.busy} onClick={() => task.back()}/>}
      {task.redis ? <>
        <input className="h-7 min-w-24 flex-1 rounded-md bg-fg/[0.045] px-2" value={search} aria-label={t("键匹配模式")}
          onChange={e => setSearch(e.target.value)} onKeyDown={e => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing && connected) scan();
          }}/>
        <Button size="sm" variant="secondary" disabled={!connected} onClick={scan}>{t("扫描键")}</Button>
      </> : <>
        <Button size="sm" disabled={!connected} onClick={() => void task.browse({ tool: "databases" })}>
          <Database size={12}/>{pg ? "Schema" : t("全部库")}</Button>
        <Button size="sm" disabled={!connected || !task.database} onClick={() => void task.browse()}>
          <Table2 size={12}/>{pg ? t("当前 Schema") : t("当前库")}</Button>
      </>}
      <Button size="xs" className="ml-auto" onClick={() => task.openPane("query")}>{t("返回查询")}</Button>
    </div>
    {task.redis && <span className="text-11 text-fg-muted">{t("仅扫描键，不读取键值")}</span>}
    <div key={card?.id} className="ops-scroll min-h-0 flex-1 overflow-auto">
      {!card && <p className="py-3 text-fg-muted">{task.busy ? t("处理中…") : !task.target ? t("请先连接数据库") :
        task.redis ? t("输入匹配模式后点击扫描键") : t("选择库查看表和视图")}</p>}
      {card && <>
        <DatabaseListCard card={card} panel/>
        {card.kind === "schema" && <SchemaTools task={task} onQuote={onQuote}/>}
      </>}
    </div>
  </>;
}
