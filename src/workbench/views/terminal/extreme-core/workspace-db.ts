/**
 * 对话正文的数据库读写。
 *
 * localStorage 只保留为启动兜底与旧版本迁移来源；数据库（SQLite
 * `extreme_workspaces`）才是长期保存的位置。后端只存整份 JSON，字段演进
 * 不需要每次迁移表结构。
 */
import { opsApi } from "@/api/ops-api";
import type { ExtremeWorkspace } from "./workspace-history";

/** 读取全部对话；返回 `null` = 后端不可用（非 Tauri / 调用失败），保留本地兜底。 */
export async function loadWorkspacesFromDb(): Promise<ExtremeWorkspace[] | null> {
  try {
    const rows = await opsApi.extremeWorkspaceList();
    if (!Array.isArray(rows)) return null;
    return rows.filter(
      (row) =>
        Boolean(row) &&
        typeof row === "object" &&
        typeof (row as { id?: unknown }).id === "string" &&
        Array.isArray((row as { messages?: unknown }).messages),
    ) as unknown as ExtremeWorkspace[];
  } catch {
    return null;
  }
}

function serializePayload(entries: ExtremeWorkspace[]): Record<string, unknown>[] {
  /*
   * 只存可恢复的持久字段：`context` 是当前镜像（计划 / executing 等运行时
   * 状态），存下来会在重启后把"执行中"错误地恢复；消息里的 `tools` 也不进
   * 历史，和 localStorage 的格式保持一致。
   */
  return entries.map((entry) => {
    const { context: _context, ...rest } = entry;
    return {
      ...rest,
      messages: entry.messages
        // 首字前停止也有独立状态，需要随对话恢复。
        .filter((message) => message.text || message.parts?.length || message.interrupted === "cancelled")
        .map(({ tools: _tools, ...message }) => message),
    };
  }) as unknown as Record<string, unknown>[];
}

/**
 * 串行化数据库同步（latest-wins）：
 * 避免前一次慢 IPC 在后一次重命名 / 删除之后落库，把新状态覆盖回旧值。
 */
let syncInFlight: Promise<boolean> | null = null;
let queuedPayload: Record<string, unknown>[] | null = null;
let queuedWaiters: Array<(ok: boolean) => void> = [];

async function runSyncLoop(initialPayload: Record<string, unknown>[]): Promise<boolean> {
  let payload: Record<string, unknown>[] | null = initialPayload;
  let activeWaiters: Array<(ok: boolean) => void> = [];
  let lastOk = true;
  while (payload !== null) {
    const current = payload;
    const waiters = activeWaiters;
    payload = null;
    activeWaiters = [];
    try {
      await opsApi.extremeWorkspaceSync(current);
      lastOk = true;
    } catch {
      lastOk = false;
    }
    for (const resolve of waiters) resolve(lastOk);
    if (queuedPayload !== null) {
      payload = queuedPayload;
      queuedPayload = null;
      activeWaiters = queuedWaiters;
      queuedWaiters = [];
    }
  }
  return lastOk;
}

/** 覆盖写入全部对话；失败时保留 localStorage，不阻断当前会话。 */
export async function saveWorkspacesToDb(entries: ExtremeWorkspace[]): Promise<boolean> {
  const payload = serializePayload(entries);
  if (syncInFlight) {
    queuedPayload = payload;
    return new Promise<boolean>((resolve) => {
      queuedWaiters.push(resolve);
    });
  }
  const job = runSyncLoop(payload).finally(() => {
    if (syncInFlight === job) syncInFlight = null;
  });
  syncInFlight = job;
  return job;
}
