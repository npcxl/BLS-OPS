/**
 * 每个数据库标签页的 SQL 编辑器 / 结果状态。
 *
 * 内存上限（前端也有，不只靠后端）：
 * - 单标签最多保留 `MAX_RESULT_SETS` 个结果集；
 * - 累计最多 `MAX_RESULT_ROWS` 行；超出丢弃**最早**的结果集并给出提示。
 * 后端已经按 1,000 行 / 8 MiB 截断单个结果集，这里防的是"脚本连跑 50 条
 * SELECT"这种累计膨胀。
 *
 * 拉取循环是**串行**的：一直接 `db_query_next` 直到终态。Rust 端的
 * `mpsc::channel(2)` 因此只保留两批，前端不拉就停读 —— 真正的背压。
 */
import { create } from "zustand";

import { databaseApi } from "@/api/ops-api";
import { recordDbBatch } from "@/lib/db-perf";
import type {
  DbColumn,
  DbErrorInfo,
  DbQueryState,
  DbValue,
} from "@/api/types/database";
import { toDbError } from "@/stores/database-store";

export const MAX_RESULT_SETS = 8;
export const MAX_RESULT_ROWS = 4_000;

const TERMINAL: DbQueryState[] = [
  "completed",
  "cancelled",
  "failed",
  "outcome_unknown",
];

export interface StatementResult {
  sourceSql?: string;
  sessionId?: string;
  generation?: number;
  key: string;
  statementIndex: number;
  resultSetIndex: number;
  statement: string;
  columns: DbColumn[];
  rows: DbValue[][];
  affectedRows: number;
  lastInsertId: string | null;
  warnings: number;
  info: string;
  elapsedMs: number;
  receivedRows: number;
  bytes: number;
  truncated: boolean;
  truncationReason: string | null;
  error: DbErrorInfo | null;
}

export type TabRunState =
  | "idle"
  | "ready"
  | "running"
  | "cancelling"
  | "completed"
  | "cancelled"
  | "failed"
  | "outcome_unknown";

/**
 * 单条只读查询的分页上下文。
 *
 * 结果集是单向流，做不到"翻页时继续读同一个游标"；这里用 SQL 层分页
 * （外层包 `LIMIT n OFFSET m`，翻页重新执行），所以必须记住原始语句。
 */
export interface QueryPagination {
  /** 用户原始语句（未包 LIMIT/OFFSET），翻页时以它为基准。 */
  baseSql: string;
  pageSize: number;
  offset: number;
  /** 本页是否可能还有下一页：本页返回行数 === pageSize。 */
  hasMore: boolean;
}

export interface DatabaseTabState {
  runId?: symbol;
  pendingResultEdits?: number;
  resultWriteInFlight?: boolean;
  profileId: string;
  sql: string;
  results: StatementResult[];
  activeResultKey: string | null;
  /** 仅单条只读 SELECT 有值；多语句/写操作不分页。 */
  pagination?: QueryPagination | null;
  runState: TabRunState;
  queryId: string | null;
  currentStatement: number;
  totalStatements: number;
  error: DbErrorInfo | null;
  elapsedMs: number;
  receivedRows: number;
  bytes: number;
  truncated: boolean;
  truncationReason: string | null;
  /** 结果缓存裁剪提示（前端内存上限触发）。 */
  cacheWarning: string | null;
  lastRunAt: number | null;
}

const draftKey = (profileId: string) => `ops.db.sql.${profileId}`;
const historyFlagKey = "ops.db.history.enabled";

function loadDraft(tabId: string, profileId: string): string {
  try {
    const own = localStorage.getItem(draftKey(tabId));
    if (own !== null && own !== "") return own;
    // 兼容旧版本：草稿曾经按连接存。第一次打开新工作项时迁移一次，
    // 避免升级后用户发现草稿"消失"。
    const legacyKey = draftKey(profileId);
    const legacy = localStorage.getItem(legacyKey);
    if (legacy) {
      localStorage.removeItem(legacyKey);
      localStorage.setItem(draftKey(tabId), legacy);
      return legacy;
    }
    // **不按连接兜底**：查询工作项每次新建 id 都不同，拿"同连接最后一份草稿"
    // 会让新查询带着上一次的 SQL（用户明确要求新建查询从当前上下文开始）。
    return "";
  } catch {
    return "";
  }
}

/** `_profileId` 保留在签名里：调用方按"工作项 + 连接"记录上下文，暂未参与存储键。 */
export function saveDraft(tabId: string, sql: string, _profileId?: string): void {
  try {
    // 空内容不落盘：编辑器挂载早期 `sqlText` 还是 ""，500ms 后写回会把用户
    // 上一次的 SQL 覆盖成空。宁可"清空后重开又回来"，也不能悄悄丢内容。
    if (!sql) return;
    localStorage.setItem(draftKey(tabId), sql);
  } catch {
    // 存不进去只影响"下次恢复"，不阻塞编辑。
  }
}

export function clearDraft(tabId: string, _profileId?: string): void {
  try {
    localStorage.removeItem(draftKey(tabId));
  } catch {
    // ignore
  }
}

function emptyTab(tabId: string, profileId: string): DatabaseTabState {
  return {
    profileId,
    // 草稿按**工作项**隔离：一份查询一个草稿，不会互相覆盖。
    sql: loadDraft(tabId, profileId),
    results: [],
    activeResultKey: null,
    runState: "idle",
    queryId: null,
    currentStatement: 0,
    totalStatements: 0,
    error: null,
    elapsedMs: 0,
    receivedRows: 0,
    bytes: 0,
    truncated: false,
    truncationReason: null,
    cacheWarning: null,
    lastRunAt: null,
  };
}

interface WorkbenchDbState {
  tabs: Record<string, DatabaseTabState>;
  historyEnabled: boolean;
  /**
   * 为工作项建立运行时状态。
   * `initialSql` 显式传入时用它覆盖草稿（从某张表新建查询）；不传才读工作项草稿。
   */
  ensureTab: (tabId: string, profileId: string, initialSql?: string) => void;
  setSql: (tabId: string, sql: string) => void;
  setPendingResultEdits: (tabId: string, count: number) => void;
  setResultWriteInFlight: (tabId: string, active: boolean) => void;
  clearResults: (tabId: string) => void;
  setActiveResult: (tabId: string, key: string) => void;
  runStatements: (args: {
    tabId: string;
    profileId: string;
    sessionId: string;
    statements: string[];
    /** 单条只读查询的分页上下文；其它场景传 null/不传。 */
    pagination?: QueryPagination | null;
  }) => Promise<void>;
  cancel: (tabId: string) => Promise<void>;
  /**
   * 释放工作项运行时资源。
   * 默认保留草稿：标签切换/连接标签关闭不应静默丢掉用户输入。
   * 只有用户明确关闭查询工作项时才传 clearDraft。
   */
  dispose: (tabId: string, options?: { clearDraft?: boolean }) => void;
  setHistoryEnabled: (enabled: boolean) => void;
}

export const useDatabaseWorkbenchStore = create<WorkbenchDbState>()((set, get) => ({
  tabs: {},
  historyEnabled: (() => {
    try {
      return localStorage.getItem(historyFlagKey) !== "false";
    } catch {
      return true;
    }
  })(),

  ensureTab: (tabId, profileId, initialSql) =>
    set((state) => {
      const existing = state.tabs[tabId];
      if (existing && existing.profileId === profileId) return state;
      const tab = emptyTab(tabId, profileId);
      // 显式给了初始 SQL（例如从某张表新建查询）就覆盖草稿：
      // 新查询的上下文来自用户刚打开的表，而不是上一次编辑的内容。
      if (initialSql !== undefined) tab.sql = initialSql;
      return { tabs: { ...state.tabs, [tabId]: tab } };
    }),

  setSql: (tabId, sql) =>
    set((state) => {
      const tab = state.tabs[tabId];
      if (!tab) return state;
      return { tabs: { ...state.tabs, [tabId]: { ...tab, sql } } };
    }),

  clearResults: (tabId) =>
    set((state) => {
      const tab = state.tabs[tabId];
      if (!tab || tab.runId || tab.resultWriteInFlight || (tab.pendingResultEdits ?? 0) > 0) return state;
      return {
        tabs: {
          ...state.tabs,
          [tabId]: {
            ...tab,
            queryId: null,
            pagination: null,
            results: [],
            activeResultKey: null,
            runState: "ready",
            error: null,
            elapsedMs: 0,
            receivedRows: 0,
            bytes: 0,
            truncated: false,
            truncationReason: null,
            cacheWarning: null,
          },
        },
      };
    }),

  setActiveResult: (tabId, key) =>
    set((state) => {
      const tab = state.tabs[tabId];
      if (!tab) return state;
      return { tabs: { ...state.tabs, [tabId]: { ...tab, activeResultKey: key } } };
    }),

  setHistoryEnabled: (enabled) => {
    try {
      localStorage.setItem(historyFlagKey, String(enabled));
    } catch {
      // ignore
    }
    set({ historyEnabled: enabled });
  },

  setPendingResultEdits: (tabId, count) => set(state => {
    const tab = state.tabs[tabId];
    if (!tab || (tab.pendingResultEdits ?? 0) === count) return state;
    return {tabs: {...state.tabs, [tabId]: {...tab, pendingResultEdits: count}}};
  }),
  setResultWriteInFlight: (tabId, active) => set(state => {
    const tab=state.tabs[tabId];if(!tab || !!tab.resultWriteInFlight===active)return state;
    return {tabs:{...state.tabs,[tabId]:{...tab,resultWriteInFlight:active}}};
  }),

  runStatements: async ({ tabId, profileId, sessionId, statements, pagination }) => {
    const filtered = statements.map((statement) => statement.trim()).filter(Boolean);
    const existing = get().tabs[tabId];
    if (!filtered.length || existing?.runId || existing?.resultWriteInFlight || existing?.pendingResultEdits) return;
    const runId = Symbol(tabId);
    const isCurrent = () => get().tabs[tabId]?.runId === runId;
    const canStart = () => isCurrent() && get().tabs[tabId].runState === "running";

    const reset: DatabaseTabState = {
      ...emptyTab(tabId, profileId),
      runId,
      sql: get().tabs[tabId]?.sql ?? "",
      pagination: pagination ?? null,
      runState: "running",
      totalStatements: filtered.length,
      currentStatement: 0,
      lastRunAt: Date.now(),
    };
    set((state) => ({ tabs: { ...state.tabs, [tabId]: reset } }));

    let firstError: DbErrorInfo | null = null;
    let finalState: DbQueryState = "running";
    /** 最后一条语句返回的行数：判断"是否还有下一页"。 */
    let lastRows = 0;

    for (let index = 0; index < filtered.length; index += 1) {
      if (!isCurrent()) return;
      if (!canStart()) {
        finalState = "cancelled";
        break;
      }
      const statement = filtered[index];

      set((state) => {
        const tab = state.tabs[tabId];
        if (!tab) return state;
        return {
          tabs: {
            ...state.tabs,
            [tabId]: { ...tab, currentStatement: index },
          },
        };
      });

      let started;
      try {
        started = await startWithRetry(sessionId, statement, canStart);
        if (!started) {
          finalState = "cancelled";
          break;
        }
      } catch (error) {
        if (!isCurrent()) return;
        finalState = "failed";
        const info = toDbError(error);
        firstError = firstError ?? info;
        set((state) => {
          const tab = state.tabs[tabId];
          if (!tab) return state;
          return {
            tabs: {
              ...state.tabs,
              [tabId]: {
                ...tab,
                runState: "failed",
                error: info,
                results: [
                  ...tab.results,
                  statementErrorResult(`error:${index}`, index, 0, statement, info),
                ],
                activeResultKey: `error:${index}`,
              },
            },
          };
        });
        break;
      }

      if (!isCurrent()) {
        await databaseApi.queryRelease(started.query_id).catch(() => undefined);
        return;
      }

      set((state) => {
        const tab = state.tabs[tabId];
        if (!tab) return state;
        return {
          tabs: { ...state.tabs, [tabId]: { ...tab, queryId: started.query_id } },
        };
      });

      // Cancel may have been requested before queryStart returned an ID.
      if (!canStart()) await get().cancel(tabId);
      const statementResult = await drainQuery({
        isCurrent,
        sessionId,
        generation: started.generation,
        tabId,
        profileId,
        statementIndex: index,
        statement,
        sourceSql: pagination?.baseSql ?? statement,
        queryId: started.query_id,
        onUpdate: (updater) =>
          set((state) => {
            const tab = state.tabs[tabId];
            if (tab?.runId !== runId) return state;
            return { tabs: { ...state.tabs, [tabId]: updater(tab) } };
          }),
      });

      if (get().historyEnabled) {
        void databaseApi
          .historyRecord({
            profile_id: profileId,
            session_id: sessionId,
            sql: statement,
            succeeded: !statementResult.error && statementResult.state === "completed",
            rows: statementResult.rows,
            elapsed_ms: statementResult.elapsedMs,
            error: statementResult.error?.message ?? null,
          })
          .catch(() => undefined);
      }

      finalState = statementResult.state;
      lastRows = statementResult.rows;
      if (statementResult.error) {
        firstError = firstError ?? statementResult.error;
      }
      if (!isCurrent()) return; // dispose already released the query
      set((state) => ({
        tabs: { ...state.tabs, [tabId]: { ...state.tabs[tabId], queryId: null } },
      }));
      await databaseApi.queryRelease(started.query_id).catch(() => undefined);
      if (finalState !== "completed" || firstError) break;
    }

    set((state) => {
      const tab = state.tabs[tabId];
      if (tab?.runId !== runId) return state;
      return {
        tabs: {
          ...state.tabs,
          [tabId]: {
            ...tab,
            queryId: null,
            runId: undefined,
            pagination: finalState === "completed" && tab.pagination
              ? { ...tab.pagination, hasMore: lastRows >= tab.pagination.pageSize }
              : null,
            runState: toTabRunState(finalState),
            error: firstError,
          },
        },
      };
    });
  },

  cancel: async (tabId) => {
    const tab = get().tabs[tabId];
    if (!tab?.runId) return;
    set((state) => {
      const current = state.tabs[tabId];
      if (!current) return state;
      return { tabs: { ...state.tabs, [tabId]: { ...current, runState: "cancelling" } } };
    });
    if (!tab.queryId) return;
    try {
      await databaseApi.queryCancel(tab.queryId);
    } catch (error) {
      set((state) => {
        const current = state.tabs[tabId];
        if (current?.queryId !== tab.queryId) return state;
        return {
          tabs: {
            ...state.tabs,
            [tabId]: { ...current, error: toDbError(error) },
          },
        };
      });
    }
  },

  dispose: (tabId, options) => {
    const tab = get().tabs[tabId];
    if (tab?.resultWriteInFlight) return;
    if (tab?.queryId) {
      void databaseApi.queryRelease(tab.queryId).catch(() => undefined);
    }
    // 默认保留草稿；只有显式关闭工作项才清，避免标签切换误删用户输入。
    if (options?.clearDraft) clearDraft(tabId, tab?.profileId);
    set((state) => {
      const tabs = { ...state.tabs };
      delete tabs[tabId];
      return { tabs };
    });
  },
}));

function toTabRunState(state: DbQueryState): TabRunState {
  switch (state) {
    case "queued":
    case "running":
    case "streaming":
      return "running";
    case "cancelling":
      return "cancelling";
    case "completed":
      return "completed";
    case "cancelled":
      return "cancelled";
    case "failed":
      return "failed";
    case "outcome_unknown":
      return "outcome_unknown";
  }
}

function statementErrorResult(
  key: string,
  statementIndex: number,
  resultSetIndex: number,
  statement: string,
  error: DbErrorInfo,
): StatementResult {
  return {
    key,
    statementIndex,
    resultSetIndex,
    statement,
    columns: [],
    rows: [],
    affectedRows: 0,
    lastInsertId: null,
    warnings: 0,
    info: "",
    elapsedMs: 0,
    receivedRows: 0,
    bytes: 0,
    truncated: false,
    truncationReason: null,
    error,
  };
}

async function startWithRetry(sessionId: string, statement: string, canStart: () => boolean) {
  let lastError: unknown = null;
  for (let attempt = 0; attempt < 4; attempt += 1) {
    if (!canStart()) return null;
    try {
      return await databaseApi.queryStart(sessionId, statement);
    } catch (error) {
      lastError = error;
      const info = toDbError(error);
      // 会话正忙 = 上一条的连接还没归还；等一小会儿重试。
      if (info.stage !== "query" || !info.message.includes("正在执行")) break;
      await new Promise((resolve) => setTimeout(resolve, 60));
    }
  }
  throw lastError ?? new Error("无法启动查询");
}

interface DrainArgs {
  isCurrent: () => boolean;
  sessionId: string;
  generation: number;
  tabId: string;
  profileId: string;
  statementIndex: number;
  statement: string;
  sourceSql: string;
  queryId: string;
  onUpdate: (updater: (tab: DatabaseTabState) => DatabaseTabState) => void;
}

async function drainQuery(args: DrainArgs): Promise<{
  state: DbQueryState;
  error: DbErrorInfo | null;
  rows: number;
  elapsedMs: number;
}> {
  let state: DbQueryState = "running";
  let error: DbErrorInfo | null = null;
  let rows = 0;
  let elapsedMs = 0;

  for (let guard = 0; guard < 100_000 && args.isCurrent(); guard += 1) {
    let batch;
    const ipcStarted = performance.now();
    try {
      batch = await databaseApi.queryNext(args.queryId);
    } catch (failure) {
      state = "outcome_unknown";
      error = toDbError(failure);
      break;
    }
    const ipcMs = performance.now() - ipcStarted;
    const processStarted = performance.now();

    state = batch.state;
    let finished = false;
    const payload = batch.batch;
    if (payload) {
      if (payload.kind === "result_set") {
        args.onUpdate((tab) => {
          const merged = upsertResultSet(tab.results, {
            // **必须**用后端 ID：rows / result_set_end 都按它匹配。
            // 以前这里用 `${statementIndex}:${index}`，和后端
            // `${queryId}:${index}` 不一致，行数据全部被丢掉 —— 显示 0 行。
            key: payload.result_set_id,
            statementIndex: args.statementIndex,
            resultSetIndex: payload.index,
            statement: args.sourceSql === args.statement ? payload.statement || args.statement : args.sourceSql,
            sourceSql: args.sourceSql,
            sessionId: args.sessionId,
            generation: args.generation,
            columns: payload.columns,
            rows: [],
            affectedRows: 0,
            lastInsertId: null,
            warnings: 0,
            info: "",
            elapsedMs: 0,
            receivedRows: 0,
            bytes: 0,
            truncated: false,
            truncationReason: null,
            error: null,
          });
          return {
            ...tab,
            results: merged.results,
            activeResultKey: tab.activeResultKey ?? payload.result_set_id,
            cacheWarning: merged.warning ?? tab.cacheWarning,
          };
        });
      } else if (payload.kind === "rows") {
        args.onUpdate((tab) => ({
          ...tab,
          results: tab.results.map((result) => {
            if (result.key !== payload.result_set_id) return result;
            // 追加批次不能每批 concat 整个历史数组：100 万行时是 O(n²) 复制。
            // 仅原地追加当前批次，并返回新的 result 对象触发 UI 更新。
            result.rows.push(...payload.rows);
            return { ...result, rows: result.rows };
          }),
        }));
      } else if (payload.kind === "result_set_end") {
        args.onUpdate((tab) => ({
          ...tab,
          results: tab.results.map((result) =>
            result.key === payload.result_set_id
              ? {
                  ...result,
                  affectedRows: payload.affected_rows,
                  lastInsertId: payload.last_insert_id,
                  warnings: payload.warnings,
                  info: payload.info,
                  elapsedMs: payload.elapsed_ms,
                  receivedRows: payload.rows,
                  bytes: payload.bytes,
                }
              : result,
          ),
        }));
      } else if (payload.kind === "error") {
        error = payload.error;
        args.onUpdate((tab) => {
          // 错误不是结果集：用独立前缀，避免和后端 result_set_id 撞车。
          const key = `error:${args.statementIndex}`;
          const existing = tab.results.find((result) => result.key === key);
          if (existing) {
            return {
              ...tab,
              results: tab.results.map((result) =>
                result.key === key ? { ...result, error: payload.error } : result,
              ),
            };
          }
          return {
            ...tab,
            results: [
              ...tab.results,
              statementErrorResult(key, args.statementIndex, 0, args.statement, payload.error),
            ],
            activeResultKey: key,
          };
        });
      } else if (payload.kind === "finished") {
        finished = true;
        state = payload.state;
        rows = payload.rows;
        elapsedMs = payload.elapsed_ms;
        args.onUpdate((tab) => ({
          ...tab,
          elapsedMs: tab.elapsedMs + payload.elapsed_ms,
          receivedRows: tab.receivedRows + payload.rows,
          bytes: tab.bytes + payload.bytes,
          truncated: tab.truncated || payload.truncated,
          truncationReason: payload.truncation_reason ?? tab.truncationReason,
        }));
      }
    }

    recordDbBatch({
      at: Date.now(),
      ipcMs,
      processMs: performance.now() - processStarted,
      kind: payload?.kind ?? "empty",
      rows: payload?.kind === "rows" ? payload.rows.length : 0,
      bytes: payload?.kind === "rows" ? payload.bytes : 0,
      resultSetId:
        payload?.kind === "rows" || payload?.kind === "result_set"
          ? payload.result_set_id
          : null,
    });

    // 只有"收到 Finished"或"终态且没有批次"才算结束：
    // 否则状态先变终态时会把 Finished 里的行数/截断信息丢掉。
    if (finished) break;
    if (!batch.batch && TERMINAL.includes(state)) break;
    // 终态先于最后一批数据到达时，达到循环上限也不能误报成功。
    state = "running";
    // 服务端还在跑但暂时没有数据：`queryNext` 20 秒后返回空批次，继续拉。
  }

  if (!TERMINAL.includes(state)) state = "outcome_unknown";
  if (error && state === "completed") state = "failed";
  return { state, error, rows, elapsedMs };
}

function upsertResultSet(
  results: StatementResult[],
  next: StatementResult,
): { results: StatementResult[]; warning: string | null } {
  const existing = results.findIndex((result) => result.key === next.key);
  const merged =
    existing >= 0
      ? results.map((result) => (result.key === next.key ? { ...next, rows: result.rows } : result))
      : [...results, next];

  // 前端缓存上限：结果集数量 + 累计行数。淘汰最早的，不静默无界增长。
  let trimmed = merged;
  let warning: string | null = null;
  if (trimmed.length > MAX_RESULT_SETS) {
    trimmed = trimmed.slice(trimmed.length - MAX_RESULT_SETS);
    warning = "结果集过多，已丢弃更早的结果（仅保留最近 8 个）";
  }
  let total = trimmed.reduce((sum, result) => sum + result.rows.length, 0);
  while (total > MAX_RESULT_ROWS && trimmed.length > 1) {
    const removed = trimmed[0];
    trimmed = trimmed.slice(1);
    total -= removed.rows.length;
    warning = "结果累计超过 4,000 行，已丢弃更早的结果集";
  }
  return { results: trimmed, warning };
}
