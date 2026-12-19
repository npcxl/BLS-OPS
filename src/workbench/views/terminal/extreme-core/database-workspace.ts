import type { DbEngine, DatabaseGrant } from "@/api/types/database";
import type { Action } from "./database-actions";
import { familyOf } from "../../database/db-engines";

export type DatabaseTab = "query" | "objects" | "history" | "monitor" | "connection";
export type QueryTab = {
  id: number; text: string; result: string; executed?: string;
  selection?: { start: number; end: number; direction: "forward" | "backward" | "none" };
};
export type CatalogAction = Extract<Action, { tool: "databases" | "tables" | "schema" | "key" | "scan" }>;
export type HistoryEntry = {
  id: string;
  engine?: DbEngine;
  database: string;
  text: string;
  source: "manual" | "chat";
  kind?: DatabaseGrant;
  started: number;
  elapsed?: number;
  state: "checking" | "running" | "success" | "blocked" | "failed" | "cancelled" | "review";
  slow?: boolean;
  pinned?: boolean;
  detail?: string;
  rows?: number;
  affected?: number;
  truncated?: boolean;
};

// This journal lives only on the originating connection. Neither values nor
// credentials from returned rows are copied into a history entry.
export class QueryJournal {
  entries: HistoryEntry[] = [];
  start(database: string, text: string, manual: boolean) {
    const entry: HistoryEntry = { id: crypto.randomUUID(), database, text, started: Date.now(),
      state: "checking", source: manual ? "manual" : "chat" };
    this.entries = [entry, ...this.entries].slice(0, 50);
    return entry;
  }
  finish(entry: HistoryEntry, raw: string) {
    entry.state = "success";
    try {
      const value = JSON.parse(raw);
      if (Array.isArray(value.keys)) entry.rows = value.keys.length;
      if (Array.isArray(value.results)) {
        if (value.results[0]?.columns?.length) entry.rows = value.results.filter(Array.isArray).length;
        else entry.affected = value.results.find((r: { affected?: number }) => r.affected != null)?.affected;
      }
      entry.truncated = Boolean(value.truncated || value.cursor);
      entry.elapsed = value.elapsed_ms;
    } catch { /* An unavailable summary must not change the execution outcome. */ }
  }
}

export function isPg(engine?: DbEngine) {
  return !!engine && (familyOf(engine) === "postgres" || ["postgres", "cockroach", "aurora_pg"].includes(engine));
}

export function selectDraft(engine: DbEngine, database: string, table: string, columns: string[] = []) {
  const quote = engine === "sqlite" || isPg(engine) ? '"' : String.fromCharCode(96);
  const identifier = (s: string) => quote + s.split(quote).join(quote + quote) + quote;
  const list = columns.length ? columns.map(identifier).join(", ") : "*";
  return "SELECT " + list + " FROM " + identifier(database) + "." + identifier(table) + " LIMIT 50";
}

export function planDraft(engine: DbEngine, sql: string) {
  const text = sql.trim();
  if (!/^select\b/i.test(text)) return "";
  return (engine === "sqlite" ? "EXPLAIN QUERY PLAN " : "EXPLAIN ") + text;
}

// Open as drafts only. Favor aggregate metadata over query text or other users' data.
export function diagnosticDrafts(engine: DbEngine) {
  if (engine === "redis") return [];
  const drafts = [{ title: "连接自检", sql: "SELECT 1" }];
  if (engine === "sqlite") drafts.push(
    { title: "对象统计", sql: "SELECT type, COUNT(*) AS total FROM main.sqlite_schema GROUP BY type" },
    { title: "索引清单", sql: "SELECT tbl_name, name FROM main.sqlite_schema WHERE type = 'index' LIMIT 50" });
  else if (isPg(engine)) drafts.push(
    { title: "会话分布", sql: "SELECT state, COUNT(*) AS total FROM pg_catalog.pg_stat_activity GROUP BY state" },
    { title: "等待事件", sql: "SELECT wait_event_type, wait_event, COUNT(*) AS total FROM pg_catalog.pg_stat_activity WHERE wait_event IS NOT NULL GROUP BY wait_event_type, wait_event LIMIT 50" },
    { title: "锁等待", sql: "SELECT locktype, mode, COUNT(*) AS total FROM pg_catalog.pg_locks WHERE NOT granted GROUP BY locktype, mode LIMIT 50" });
  else if (familyOf(engine) === "mysql" || ["mysql", "mariadb", "aurora_mysql"].includes(engine)) drafts.push(
    { title: "活跃连接", sql: "SHOW GLOBAL STATUS LIKE 'Threads_connected'" },
    { title: "慢查询计数", sql: "SHOW GLOBAL STATUS LIKE 'Slow_queries'" },
    { title: "锁等待", sql: "SHOW GLOBAL STATUS LIKE 'Innodb_row_lock_current_waits'" });
  return drafts;
}
