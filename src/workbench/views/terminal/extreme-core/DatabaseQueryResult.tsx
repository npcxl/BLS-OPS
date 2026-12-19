import type { RedisKeyBrief } from "@/api/types/database";
import { Button } from "@/components/ui/button";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";

const firstCell = { row: 0, col: 0 };

export function QueryResult({ result, tools = false, onKey }: { result: string; tools?: boolean; onKey?: (key: string) => void }) {
  const { t } = useTranslation();
  const [needle, setNeedle] = useState("");
  const body = useRef<HTMLTableSectionElement>(null);
  const preview = useRef<HTMLPreElement>(null);
  const [active, setActive] = useState(firstCell);
  const [selected, select] = useState<{ result: string; row: number; col: number; keyboard: boolean }>();
  // Row coordinates belong to one displayed result and filter only.
  useLayoutEffect(() => {
    setActive(firstCell);
    select(undefined);
    if (tools && document.activeElement?.tagName === "TD" && body.current?.contains(document.activeElement)) focusCell(0, 0);
  }, [result, needle, tools]);
  useLayoutEffect(() => {
    if (selected?.keyboard) preview.current?.focus();
  }, [selected]);

  function focusCell(row: number, col: number) {
    const target = body.current?.children[row]?.children[col];
    if (target instanceof HTMLElement) target.focus();
  }
  function closePreview() {
    if (!selected) return;
    select(undefined);
    focusCell(selected.row, selected.col);
  }
  function escapePreview(event: KeyboardEvent) {
    if (!selected || event.key !== "Escape" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    closePreview();
  }
  function cellKey(event: KeyboardEvent<HTMLTableCellElement>, row: number, col: number) {
    // Leave nested controls (e.g. Redis details) and application shortcuts alone.
    if (event.target !== event.currentTarget || event.defaultPrevented || event.nativeEvent.isComposing ||
        event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    switch (event.key) {
      case "ArrowUp": focusCell(row - 1, col); break;
      case "ArrowDown": focusCell(row + 1, col); break;
      case "ArrowLeft": focusCell(row, col - 1); break;
      case "ArrowRight": focusCell(row, col + 1); break;
      case "Enter":
      case " ": select({ result, row, col, keyboard: true }); break;
      case "Escape": return escapePreview(event);
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
  }

  const data = useMemo(() => {
    try {
      const parsed = JSON.parse(result);
      if (Array.isArray(parsed?.keys) || typeof parsed?.key === "string") {
        const keys: RedisKeyBrief[] = parsed.keys ?? [parsed];
        return { columns: [t("键"), t("类型"), "TTL (ms)", ...(parsed.keys ? [] : [t("内存") + " (B)"])],
          rows: keys.map(k => [k.key, k.kind, k.ttl_ms, ...(parsed.keys ? [] : [parsed.memory_bytes])]),
          truncated: Boolean(parsed.truncated || parsed.cursor), elapsed: undefined };
      }
      if (parsed?.command === "PEXPIRE" && parsed.verification === "pending")
        return { columns: [t("命令"), t("核验状态")], rows: [["PEXPIRE", t("待核验")]], summary: true, truncated: false, elapsed: undefined };
      if (!Array.isArray(parsed?.results)) return null;
      const columns = parsed.results[0]?.columns;
      if (!Array.isArray(columns) || !columns.length) {
        const summary = parsed.results.find((r: { affected?: number }) => r?.affected != null);
        if (!summary) return null;
        return { columns: [t("影响行数"), t("警告")], rows: [[summary.affected, summary.warnings]], summary: true,
          elapsed: parsed.elapsed_ms, truncated: false };
      }
      return { columns: columns.map(String) as string[], rows: parsed.results.filter(Array.isArray) as unknown[][],
        elapsed: parsed.elapsed_ms, truncated: Boolean(parsed.truncated) };
    } catch { return null; }
  }, [result, t]);
  const query = tools && !data?.summary ? needle.trim().toLowerCase() : "";
  const rows = data?.rows.filter(row => !query || row.some((v: unknown) => String(v).toLowerCase().includes(query))) ?? [];
  // Only the returned rows are available locally, even when Redis reports a database size.
  const rowCount = !data || data.summary ? null
    : !data.rows.length ? t("本次返回 0 行")
    : query ? t("当前已返回的 {{returned}} 行中匹配 {{matched}} 行", { returned: data.rows.length, matched: rows.length })
    : t("{{n}} 行", { n: data.rows.length });
  const cell = selected && selected.result === result ? rows[selected.row]?.[selected.col] : undefined;
  return <div className="flex min-h-24 min-w-0 flex-1 flex-col gap-1">
    {data && tools && !data.summary && <div className="flex flex-wrap items-center gap-1">
      <input className="h-7 min-w-24 flex-1 rounded-md bg-fg/[0.045] px-2 text-11"
        placeholder={t("筛选当前结果")} aria-label={t("筛选当前结果")} value={needle}
        onChange={e => { setNeedle(e.target.value); select(undefined); }}/>
      <Button size="xs" disabled={!rows.length}
        onClick={() => void copyTextWithFeedback(JSON.stringify({ columns: data.columns, rows }, null, 2))}>{t("复制 JSON")}</Button>
    </div>}
    <div className="ops-scroll min-h-12 min-w-0 flex-1 select-text overflow-auto rounded-lg bg-fg/[0.04]">
    {data ? <>
      <div role="status" className="sticky left-0 p-2 text-fg-muted">
        {[rowCount, data.elapsed != null && data.elapsed + " ms"].filter(Boolean).join(" · ")}
        {data.truncated && " · " + t("结果已截断")}
        {tools && data.truncated && <p className="mt-1 text-11 leading-4 text-warning">
          {t("仅在当前预览中筛选，不会查询其余数据。")}
        </p>}
      </div>
      <table className="w-full whitespace-nowrap text-left font-mono text-12"
        role={tools ? "grid" : undefined} aria-readonly={tools || undefined} aria-label={tools ? t("查询结果") : undefined}
        aria-description={tools ? t("方向键移动，Enter 或空格预览单元格，Esc 收起并返回原格。") : undefined}>
        <thead className="sticky top-0 bg-surface-1"><tr>{data.columns.map((name, i) =>
          <th className="border-b border-line px-3 py-2 font-medium" key={i}>{name}</th>)}</tr></thead>
        <tbody ref={body}>{rows.map((row, i) => <tr key={i} className="border-b border-line/60">
          {row.map((cell: unknown, j: number) => <td className={"max-w-80 truncate px-3 py-1.5" +
            (tools ? " cursor-pointer scroll-mt-10 hover:bg-fg/[0.08] focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent" : "")}
            key={j} title={String(cell)}
            tabIndex={tools ? (i === active.row && j === active.col ? 0 : -1) : undefined}
            onFocus={tools ? e => { if (e.target === e.currentTarget) setActive({ row: i, col: j }); } : undefined}
            onKeyDown={tools ? e => cellKey(e, i, j) : undefined}
            onClick={tools ? e => {
              e.currentTarget.focus({ preventScroll: true });
              select({ result, row: i, col: j, keyboard: false });
            } : undefined}>
            {j === 0 && onKey && typeof cell === "string" && <Button size="xs" className="mr-2"
              onClick={e => { e.stopPropagation(); onKey(cell); }}>{t("详情")}</Button>}
            {cell === null ? <em className="text-fg-subtle">NULL</em> : String(cell)}
          </td>)}
        </tr>)}</tbody>
      </table>
    </> : <pre className="whitespace-pre-wrap break-all p-3">{result || t("查询结果")}</pre>}
    </div>
    {tools && data && selected && cell !== undefined && <div onKeyDown={escapePreview} className="rounded-lg border border-line px-2 py-1">
      <div className="flex items-center gap-1 text-11">
        <strong className="mr-auto truncate">{data.columns[selected.col]}</strong>
        <Button size="xs" onClick={() => void copyTextWithFeedback(cell === null ? "NULL" : String(cell))}>{t("复制")}</Button>
        <Button size="xs" onClick={closePreview}>{t("收起")}</Button>
      </div>
      <pre ref={preview} tabIndex={0} aria-label={data.columns[selected.col]}
        className="ops-scroll max-h-28 select-text overflow-auto whitespace-pre-wrap break-all focus-visible:outline-2 focus-visible:outline-accent">{cell === null ? "NULL" : String(cell)}</pre>
    </div>}
  </div>;
}
