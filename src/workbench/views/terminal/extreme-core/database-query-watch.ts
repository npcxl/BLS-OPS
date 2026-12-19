import { databaseApi } from "@/api/ops-api";
import type { DatabaseAccess } from "@/api/types/database";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { i18n } from "@/i18n";

export interface QueryWatch {
  sql: string;
  started: number;
  limit: number;
  slow: boolean;
  stopping: boolean;
  timedOut: boolean;
  read: boolean;
  stop: () => void;
  wait: () => void;
}

export class QueryStopped extends Error {}
export class QueryUnknown extends Error {
  constructor(prefix = "") {
    super(prefix + i18n.t("结果未知。请在数据库端核实，切勿直接重试。"));
  }
}

// Start the clock only when the backend has issued a unique query handle.
// The backend enforces the deadline independently of webview timer throttling.
export function watchQuery(id: string, sql: string, access: DatabaseAccess, signal: AbortSignal,
  change: (watch?: QueryWatch) => void) {
  const limit = access.timeoutMs;
  const warning = Math.min(useExtremeSettingsStore.getState().databaseSlowSeconds * 1000, limit * 0.8);
  let grace: ReturnType<typeof setTimeout> | undefined;
  let disposed = false;
  let fail!: (err: QueryStopped) => void;
  const expired = new Promise<never>((_, reject) => { fail = reject; });
  const watch: QueryWatch = {
    sql, limit, started: Date.now(), read: access.expected === "read", slow: false, stopping: false, timedOut: false,
    stop() {
      if (disposed || watch.stopping) return;
      watch.stopping = true;
      watch.slow = false;
      change(watch);
      grace = setTimeout(() => fail(new QueryUnknown()), 5000);
      void databaseApi.queryCancel(id).catch(() => {
        // A terminal batch may already be in transit. Let it win over a late cancel error.
      });
    },
    wait() {
      if (disposed || watch.stopping) return;
      watch.slow = false;
      change(watch);
    },
  };
  const reminder = setTimeout(() => {
    if (disposed || watch.stopping) return;
    watch.slow = true;
    change(watch);
  }, warning);
  const deadline = setTimeout(() => {
    if (disposed || watch.stopping) return;
    watch.timedOut = true;
    watch.stop();
  }, limit);
  change(watch);
  signal.addEventListener("abort", watch.stop);
  if (signal.aborted) watch.stop();
  return {
    isStopping: () => watch.stopping,
    next: async () => {
      try {
        const response = await Promise.race([databaseApi.queryNext(id), expired]);
        if (response.query_id !== id) throw new QueryUnknown();
        return response;
      } catch (error) { throw error instanceof QueryUnknown ? error : new QueryUnknown(); }
    },
    finish(state: string, error?: string) {
      // A cancellation request is not a terminal result. Preserve delivered data.
      if (state === "completed" && !error) return;
      const prefix = watch.timedOut ? i18n.t("查询超时") + " · " : "";
      if (state === "cancelled" && watch.read) throw new QueryStopped(prefix + i18n.t("查询已取消"));
      if (state === "outcome_unknown" || state === "cancelled") throw new QueryUnknown(prefix);
      throw new Error(error || state);
    },
    close() {
      disposed = true;
      clearTimeout(reminder);
      clearTimeout(deadline);
      clearTimeout(grace);
      signal.removeEventListener("abort", watch.stop);
      change();
    },
  };
}
