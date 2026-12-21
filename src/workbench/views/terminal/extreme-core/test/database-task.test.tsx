import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { databaseApi as db, opsApi } from "@/api/ops-api";
import type { DatabaseProfile, DbSessionInfo } from "@/api/types/database";
import { databaseCard, DatabaseTurn, databaseMessageView } from "../database-turn";
import { planDraft, selectDraft, diagnosticDrafts } from "../database-workspace";
import { DatabaseConversation } from "../database-conversation";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { execute, parseAction, splitDatabaseReply, streamedProse } from "../database-actions";

const stream = vi.hoisted(() => ({ emit: (_taskId: string, _delta: string) => {}, off: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_event: string, receive: (event: { payload: { taskId: string; delta: string } }) => void) => {
    stream.emit = (taskId, delta) => receive({ payload: { taskId, delta } });
    return stream.off;
  },
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const profile = { id: "a", name: "sample", engine: "sqlite", updated_at: 1, engine_options: { path: "private.db" } } as DatabaseProfile;
const session = { profile_id: "a", session_id: "isolated" } as DbSessionInfo;
const sql = '{"tool":"sql","sql":"SELECT 1","sessionId":"other"}';
const previous = useExtremeStore.getState();
let task: DatabaseConversation;
const selection = { providerId: "provider", model: "model" };
beforeEach(async () => {
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.getState().addDatabaseWorkspace(profile.id, profile.name);
  task = new DatabaseConversation(useExtremeStore.getState().workspaceId!, profile.id, vi.fn());
  vi.spyOn(db, "databases").mockResolvedValue([]);
  vi.spyOn(db, "chatQueryKind").mockResolvedValue("read");
  vi.spyOn(db, "chatConnect").mockResolvedValue(session);
  vi.spyOn(db, "sessionInfo").mockResolvedValue(session);
  vi.spyOn(db, "disconnect").mockResolvedValue();
  vi.spyOn(db, "getProfile").mockResolvedValue(profile);
  vi.spyOn(db, "chatQueryStart").mockResolvedValue({ query_id: "q" } as Awaited<ReturnType<typeof db.chatQueryStart>>);
  vi.spyOn(db, "queryRelease").mockResolvedValue();
  vi.spyOn(db, "queryNext").mockResolvedValue({
    state: "completed", batch: null, query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0,
  });
  await task.connect();
});
afterEach(() => {
  task.disconnect(true);
  useExtremeStore.setState(previous, true);
  vi.useRealTimers();
  useExtremeSettingsStore.getState().reset();
  vi.restoreAllMocks();
});

describe("database chat", () => {
  const echo = 'DATABASE_RESULT: [{"kind":"scan","database":"0","returned":1,"names":["private:key"],"data":{"tool":"databases"}}]';

  it("keeps raw result echoes out of deltas, historical text and future assistant messages", async () => {
    const intro = "已扫描。";
    for (let n = 1; n <= echo.length; n++) {
      expect(streamedProse(intro + "\n" + echo.slice(0, n))).toBe(intro);
    }
    expect(splitDatabaseReply(intro + "\n~~~json\n" + echo)).toMatchObject({
      prose: intro, tool: "", ambiguous: true, resultEcho: true,
    });
    const old = { id: "old", role: "assistant" as const, text: echo,
      parts: [{ kind: "text" as const, id: "p", text: echo }] };
    const view = databaseMessageView(old);
    expect(view.text).toContain("无法据此确认");
    expect(JSON.stringify(view)).not.toContain("private:key");
    expect(databaseMessageView({ ...old, text: "" }).text).toBe(view.text);
    expect(databaseMessageView({ ...old, role: "user" }).text).toBe(echo);
    expect(old.parts[0].text).toBe(echo);
    vi.mocked(db.databases).mockClear(); // The initial connection lists databases.
    useExtremeStore.getState().pushMessageTo(task.owner, old);
    const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ model: "test", content: echo });
    task.send({ text: "继续", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(ai).toHaveBeenCalledOnce();
    expect(JSON.stringify(ai.mock.calls[0][0])).not.toContain("private:key");
    expect(db.databases).not.toHaveBeenCalled();
    const reply = useExtremeStore.getState().messages.slice(-1)[0];
    expect(reply.text).toContain("当前任务为只读，本轮未执行数据库操作");
    expect(JSON.stringify(reply)).not.toContain("DATABASE_RESULT");
  });

  it("accounts for the sent Redis prompt and preserves verified cards without repeating a scan", async () => {
    const redis = { ...profile, engine: "redis" as const };
    task.target = { profile: redis, session: null };
    vi.mocked(db.getProfile).mockResolvedValue(redis);
    const scan = vi.spyOn(db, "redisScan").mockResolvedValue({
      keys: [{ key: "private:key", kind: "hash", ttl_ms: 500 }], cursor: 0, dbsize: 1,
    });
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ model: "test", content: '{"tool":"scan","index":0}' })
      .mockResolvedValueOnce({ model: "test", content: echo })
      .mockResolvedValue({ model: "test", content: "当前只读。" });
    task.send({ text: "检查 private:key", selection: { ...selection, contextBudget: 1000000 }, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(scan).toHaveBeenCalledOnce();
    expect(ai).toHaveBeenCalledTimes(2);
    const reply = useExtremeStore.getState().messages.slice(-1)[0];
    expect(reply.text).toContain("查看本轮数据库操作记录");
    expect(reply.parts?.filter(p => p.kind === "database-card")).toHaveLength(1);
    expect(reply.text).not.toContain("private:key");
    const usage = useExtremeStore.getState().taskUsage[reply.taskId!];
    expect(usage).toMatchObject({ source: "database", budget: 1000000, toolCalls: 1,
      cumulative: { requests: 2, byModel: [{ model: "test", requests: 2, estimated: true }] } });
    expect(usage.used).toBe(usage.breakdown.history + usage.breakdown.system + usage.breakdown.tools);
    expect(usage.breakdown.tools).toBeGreaterThan(0);
    expect(usage.cumulative.inputTokens).toBeGreaterThan(usage.used);
    expect(usage.cumulative.outputTokens).toBeGreaterThan(0);
    expect(JSON.stringify(usage)).not.toContain("private:key");
    task.send({ text: "能否删除", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    const history = ai.mock.calls[2][0];
    expect(history.some(m => m.role === "user" && m.content.startsWith("DATABASE_RESULT:") && m.content.includes('"historical":true'))).toBe(true);
    expect(history.some(m => m.role === "assistant" && m.content.includes("DATABASE_RESULT:"))).toBe(false);
    const next = useExtremeStore.getState().messages.slice(-1)[0];
    expect(useExtremeStore.getState().taskUsage[next.taskId!].cumulative.requests).toBe(1);
    expect(scan).toHaveBeenCalledOnce();
  });

  const nativeCall = '<｜｜DSML｜｜calls><｜｜DSML｜｜invoke name="tool" string="true">key</｜｜DSML｜｜parameter>' +
    '<｜｜DSML｜｜parameter name="index" string="false">0</｜｜DSML｜｜parameter>' +
    '<｜｜DSML｜｜parameter name="key" string="true">rate:api/**</｜｜DSML｜｜parameter></｜｜DSML｜｜calls>';

  it("never streams even a partial provider tag and leaves normal comparisons alone", () => {
    const intro = "已扫描。";
    for (const call of [nativeCall, nativeCall.replace(/｜/g, "|"), "< | DSML | function_calls>"]) {
      for (let n = 1; n <= call.length; n++) {
        expect(streamedProse(intro + call.slice(0, n))).toBe(intro);
      }
    }
    expect(streamedProse("TTL < 100，查看 <key>")).toBe("TTL < 100，查看 <key>");
    expect(splitDatabaseReply("检查结果\n```xml\n" + nativeCall + "\n```").prose).toBe("检查结果");
  });

  it("recovers a Redis lookup after a scan without replaying the scan or leaking the malformed request", async () => {
    const redis = { ...profile, engine: "redis" as const };
    task.target = { profile: redis, session: null };
    vi.mocked(db.getProfile).mockResolvedValue(redis);
    const scan = vi.spyOn(db, "redisScan").mockResolvedValue({
      keys: [{ key: "cart:1", kind: "hash", ttl_ms: 500 }], cursor: 0, dbsize: 1,
    });
    const info = vi.spyOn(db, "redisKeyInfo").mockResolvedValue({
      key: "cart:1", kind: "hash", ttl_ms: 400, memory_bytes: 123,
    });
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: '{"tool":"scan","index":0}', model: "test" })
      .mockResolvedValueOnce({ content: nativeCall, model: "test" })
      .mockResolvedValueOnce({ content: '{"tool":"key","index":0,"key":"cart:1"}', model: "test" })
      .mockResolvedValueOnce({ content: "已核对键类型。", model: "test" });
    task.send({ text: "查看购物车键", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(scan).toHaveBeenCalledOnce();
    expect(info).toHaveBeenCalledOnce();
    expect(info).toHaveBeenCalledWith("a", 0, "cart:1");
    const retry = JSON.stringify(ai.mock.calls[2][0]);
    expect(retry).toContain("cart:1");
    expect(retry).not.toContain("rate:api");
    const reply = useExtremeStore.getState().messages.slice(-1)[0];
    expect(reply.text).toBe("已核对键类型。");
    expect(reply.parts?.flatMap(p => p.kind === "database-card" ? [p.card.kind] : [])).toEqual(["scan", "key"]);
    expect(JSON.stringify(reply)).not.toContain("DSML");
  });

  it("rejects mixed calls, stops after bounded corrections and never runs embedded SQL", async () => {
    const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: nativeCall + "\n" + sql, model: "test" });
    task.send({ text: "查表", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(ai).toHaveBeenCalledTimes(3);
    expect(db.chatQueryKind).not.toHaveBeenCalled();
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    const reply = useExtremeStore.getState().messages.slice(-1)[0];
    expect(reply.interrupted).toBe("failed");
    expect(reply.text).toContain("该步骤未执行");
    expect(reply.text).not.toContain("DSML");
  });

  it("keeps history readable offline without mutating user text or returning old provider markup to the model", async () => {
    const text = "已扫描。\n" + nativeCall;
    const old = { id: "historical", text, role: "assistant" as const, parts: [{ kind: "text" as const, id: "1", text }] };
    const view = databaseMessageView(old);
    expect(view.text).toContain("已扫描。");
    expect(view.text).toContain("这一步未执行");
    expect(JSON.stringify(view)).not.toContain("DSML");
    expect(old.parts[0].text).toBe(text);
    expect(databaseMessageView({ ...old, role: "user" }).text).toBe(text);
    useExtremeStore.getState().pushMessageTo(task.owner, old);
    const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValueOnce({ content: "好的", model: "test" });
    task.send({ text: "继续", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(ai.mock.calls[0][0].filter(m => m.role === "assistant").map(m => m.content)).toEqual(["已扫描。"]);
  });

  it("handles a DeepSeek explanation plus a trailing SQL tool without showing raw JSON or ending the turn", async () => {
    const statement = "SELECT table_schema, table_name, table_rows FROM information_schema.tables ORDER BY data_length DESC LIMIT 25";
    const tool = JSON.stringify({ tool: "sql", sql: statement });
    const preface = "我重新实查确认。";
    const mixed = preface + "\n\n" + tool;
    expect(streamedProse(mixed.slice(0, preface.length + 6))).toBe(preface);
    expect(streamedProse(mixed)).toBe(preface);
    const old = { id: "historical", text: mixed, role: "assistant" as const };
    const replay = databaseMessageView(old, profile);
    expect(replay.text).toContain("历史语句，未确认执行");
    expect(replay.text).toContain(statement);
    expect(replay.text).not.toContain('"tool"');
    expect(old.text).toBe(mixed);
    expect(splitDatabaseReply("示例\n" + tool).ambiguous).toBe(true);
    expect(parseAction(splitDatabaseReply(mixed + "\n" + tool).tool, profile)).toBeNull();
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: mixed, model: "test" })
      .mockResolvedValueOnce({ content: "已检查。", model: "test" });
    task.send({ text: "查表", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.proposal?.text).toBe(statement));
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    task.decide(true);
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(ai).toHaveBeenCalledTimes(2);
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
    const reply = useExtremeStore.getState().messages.slice(-1)[0];
    expect(reply.parts?.map(p => p.kind)).toEqual(["text", "step", "tool-batch-end", "database-card", "text"]);
    expect(reply.text).toContain(preface);
    expect(reply.text).toContain("已检查。");
    expect(reply.text).not.toContain("tool");
    expect(reply.text).not.toContain(statement);
  });

  it("allows a confirmed catalog read error to lead to real metadata inspection, without retrying SQL", async () => {
    vi.spyOn(db, "invalidateMetadata").mockResolvedValue({} as Awaited<ReturnType<typeof db.invalidateMetadata>>);
    vi.mocked(db.queryNext).mockResolvedValueOnce({ state: "failed", query_id: "q", generation: 1,
      in_flight: 0, in_flight_bytes: 0, batch: { kind: "error", error: { stage: "query", code: 1146,
        sql_state: "42S02", message: "Table not found", detail: null, retryable: false } } })
      .mockResolvedValueOnce({ state: "failed", query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0, batch: null });
    vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: sql, model: "test" })
      .mockResolvedValueOnce({ content: '{"tool":"databases"}', model: "test" })
      .mockResolvedValueOnce({ content: "catalog checked", model: "test" });
    task.send({ text: "read", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.proposal?.kind).toBe("read"));
    task.decide(true);
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
    expect(db.invalidateMetadata).toHaveBeenCalledOnce();
    expect(useExtremeStore.getState().messages.slice(-1)[0].text).toBe("catalog checked");
  });

  it("keeps a completed preview and finishes the reply after a lost MySQL read session", async () => {
    const owner = { ...session, state: "ready" as const, read_only: true, current_database: "shop", transaction: "none" as const };
    task.target!.session = owner;
    task.setGrant("delete", true);
    vi.mocked(db.sessionInfo).mockResolvedValueOnce(owner).mockResolvedValueOnce({ ...owner, state: "lost" });
    vi.mocked(db.chatConnect).mockResolvedValueOnce({ ...owner, session_id: "restored", current_database: null });
    const choose = vi.spyOn(db, "useDatabase").mockResolvedValue({ ...owner, session_id: "restored" });
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: sql, model: "test" })
      .mockResolvedValueOnce({ content: "kept the preview", model: "test" });
    task.send({ text: "read", selection, only: false, context: "" });
    await vi.waitFor(() => expect(task.proposal?.kind).toBe("read"));
    task.decide(true);
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(choose).toHaveBeenCalledWith("restored", "shop");
    expect(task.target?.session?.session_id).toBe("restored");
    expect(task.grants).toEqual(["read"]);
    expect(task.results.size).toBe(1);
    expect(ai).toHaveBeenCalledTimes(2);
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
    expect(task.connectionNotice).toContain("未重新执行");
    expect(useExtremeStore.getState().messages.slice(-1)[0].text).toBe("kept the preview");
  });

  it("retries only a failed probe and never resubmits the operation", async () => {
    vi.mocked(db.sessionInfo).mockRejectedValueOnce(new Error("IPC"));
    task.query.text = "SELECT 1";
    await task.runQuery();
    expect(task.target?.session).toEqual(session);
    expect(db.sessionInfo).toHaveBeenCalledTimes(2);
    expect(db.disconnect).not.toHaveBeenCalled();
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
  });

  it("keeps the write result but never reconnects or replays a write after loss", async () => {
    vi.mocked(db.chatQueryKind).mockResolvedValue("change");
    vi.mocked(db.sessionInfo).mockResolvedValueOnce(session).mockResolvedValue({ ...session, state: "lost" });
    task.setGrant("change", true);
    task.query.text = "UPDATE t SET v=1 WHERE id=2";
    const pending = task.runQuery();
    await vi.waitFor(() => expect(task.proposal?.kind).toBe("change"));
    task.decide(true);
    await pending;
    expect(task.target).toBeUndefined();
    expect(task.query.result).toContain("completed");
    expect(task.grants).toEqual(["read"]);
    expect(db.chatConnect).toHaveBeenCalledOnce();
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
  });

  it("retains valid local JSON over 12k, never journals row data and limits execution to selection", async () => {
    const base = { state: "running" as const, query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0 };
    vi.mocked(db.queryNext).mockResolvedValueOnce({ ...base, batch: { kind: "result_set", result_set_id: "r", index: 0,
      columns: [{ name: "item" } as import("@/api/types/database").DbColumn], statement: "SELECT item FROM inventory" } })
      .mockResolvedValueOnce({ ...base, batch: { kind: "rows", result_set_id: "r", sequence: 1, bytes: 18000,
        rows: Array.from({ length: 20 }, () => [{ kind: "text" as const, value: "sensitive".repeat(100), bytes: 900, truncated: false }]) } });
    task.query.text = "DROP TABLE other; SELECT item FROM inventory";
    await task.runQuery("SELECT item FROM inventory");
    expect(db.chatQueryStart).toHaveBeenCalledWith("isolated", "SELECT item FROM inventory", expect.anything(), expect.anything());
    expect(JSON.parse(task.query.result).results.length).toBe(21);
    expect(task.journal.entries[0]).toMatchObject({ rows: 20, state: "success", source: "manual" });
    expect(JSON.stringify(task.journal.entries)).not.toContain("sensitive");
    task.disconnect();
    expect(task.journal.entries).toHaveLength(0);
  });

  it("isolates drafts by active database and clears old data and elevated grants", async () => {
    task.target!.session = { ...session, current_database: "a" };
    vi.spyOn(db, "useDatabase").mockImplementation(async (_, name) => ({ ...session, current_database: name }));
    task.query.text = "DELETE FROM t WHERE id=1";
    task.query.result = "private";
    task.setGrant("delete", true);
    await task.choose("b");
    expect(task.query.text).toBe("");
    expect(task.grants).toEqual(["read"]);
    task.query.text = "SELECT 1";
    await task.choose("a");
    expect(task.query.text).toBe("DELETE FROM t WHERE id=1");
    expect(task.query.result).toBe("");
  });

  it("scans Redis on explicit request, inspects key metadata and guards the selected DB", async () => {
    const redis = { ...profile, engine: "redis" as const };
    task.target = { profile: redis, session: null };
    vi.mocked(db.getProfile).mockResolvedValue(redis);
    const scan = vi.spyOn(db, "redisScan").mockResolvedValue({ keys: [{ key: "cart:1", kind: "hash", ttl_ms: 500 }], cursor: 7, dbsize: 30 });
    const info = vi.spyOn(db, "redisKeyInfo").mockResolvedValue({ key: "cart:1", kind: "hash", ttl_ms: 400, memory_bytes: 123 });
    task.openPane("objects");
    expect(scan).not.toHaveBeenCalled();
    await task.browse({ tool: "scan", index: 0, pattern: "cart:*", cursor: 0 });
    const page = task.panelCard!;
    expect(task.results.get(page.id)?.scan?.cursor).toBe(7);
    await task.browse({ tool: "key", index: 1, key: "cart:1" }, page);
    expect(info).not.toHaveBeenCalled();
    await task.browse({ tool: "key", index: 0, key: "cart:1" }, page);
    expect(task.panelCard?.kind).toBe("key");
    task.back();
    await task.browse({ tool: "scan", index: 0, ...task.results.get(page.id)!.scan! }, page);
    expect(scan).toHaveBeenLastCalledWith("a", 0, "cart:*", 7, 50);
    expect(task.panelCard?.kind).toBe("scan");
  });

  it("quotes selected columns, creates non-executing plans and provides per-engine drafts", () => {
    expect(selectDraft("postgres", "a", 'or"der', ['na"me'])).toBe('SELECT "na""me" FROM "a"."or""der" LIMIT 50');
    expect(planDraft("sqlite", "SELECT 1")).toBe("EXPLAIN QUERY PLAN SELECT 1");
    expect(planDraft("mysql", "UPDATE x SET y = 1")).toBe("");
    expect(diagnosticDrafts("mysql").some(d => d.sql.includes("Threads_connected"))).toBe(true);
    expect(diagnosticDrafts("postgres").some(d => d.sql.includes("pg_locks"))).toBe(true);
    expect(db.chatQueryStart).not.toHaveBeenCalled();
  });

  it("streams prose only for the active request and hides tool JSON", async () => {
    vi.useFakeTimers();
    const turn = new DatabaseTurn(task.owner, "inspect");
    const last = () => useExtremeStore.getState().workspaces.find(w => w.id === task.owner)?.messages.slice(-1)[0]?.text;
    vi.spyOn(opsApi, "aiChatStream").mockImplementation(async (_messages, id) => {
      stream.emit("another", "foreign");
      stream.emit(id, sql);
      await vi.advanceTimersByTimeAsync(40);
      expect(last()).toBe("");
      return { model: "test", content: sql };
    }).mockImplementationOnce(async (_messages, id) => {
      stream.emit("another", "foreign");
      stream.emit(id, "hello");
      await vi.advanceTimersByTimeAsync(40);
      expect(last()).toBe("hello");
      return { model: "test", content: "hello" };
    });
    await turn.request([], selection, new AbortController().signal);
    turn.resumeAfterInput();
    await turn.request([], selection, new AbortController().signal);
    expect(stream.off).toHaveBeenCalled();
  });

  it("makes catalog counts actionable without treating user data aliases as database names", () => {
    const value = { results: [{ columns: ["table_schema", "table_count"] }, ["store", 7]] };
    const card = (sql: string) => databaseCard("task", { profile, session }, { tool: "sql", sql }, value);
    expect(card("SELECT table_schema, COUNT(*) AS table_count FROM information_schema.tables WHERE table_schema NOT IN ('mysql', 'sys') GROUP BY table_schema ORDER BY table_schema"))
      .toMatchObject({ kind: "databases", rows: [{ name: "store", detail: "7 张表" }] });
    expect(card("SELECT email AS table_schema, 7 AS table_count FROM people")).toMatchObject({ kind: "result", rows: [] });
  });

  it("places the response after the steering message and discards the superseded proposal", async () => {
    let resolve!: (reply: { content: string; model: string }) => void;
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockImplementationOnce(() => new Promise(done => { resolve = done; }))
      .mockResolvedValueOnce({ content: "new answer", model: "test" });
    task.send({ text: "inspect", context: "", selection, only: false });
    await vi.waitFor(() => expect(ai).toHaveBeenCalledOnce());
    task.send({ text: "instead explain", context: "", selection, only: false }, "steer");
    resolve({ content: sql, model: "test" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().workspaces.find(w => w.id === task.owner)?.messages.slice(-2).map(m => m.text))
      .toEqual(["instead explain", "new answer"]);
  });

  it("uses the selected provider and bound session, then waits for SQL approval", async () => {
    const ai = vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: '{"tool":"databases","profileId":"other"}', model: "test" })
      .mockResolvedValueOnce({ content: sql, model: "test" })
      .mockResolvedValueOnce({ content: "OK", model: "test" });
    vi.spyOn(db, "invalidateMetadata").mockResolvedValue({} as Awaited<ReturnType<typeof db.invalidateMetadata>>);
    task.send({ text: "inspect", context: "", selection, only: false });
    await vi.waitFor(() => expect(task.proposal?.text).toBe("SELECT 1"));
    expect(db.databases).toHaveBeenLastCalledWith("a");
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    expect(JSON.stringify(ai.mock.calls)).not.toContain("private.db");
    expect(ai.mock.calls[0][2]).toEqual(selection);
    task.decide(true);
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(db.chatQueryStart).toHaveBeenCalledWith("isolated", "SELECT 1", expect.anything(),
      { expected: "read", profileId: "a", grants: ["read"], monitoring: false, database: null, revision: 1, timeoutMs: 30000 });
    expect(db.queryRelease).toHaveBeenCalledWith("q");
  });
  it("requires a separate delete grant in manual queries and honours refusal", async () => {
    vi.mocked(db.chatQueryKind).mockResolvedValue("delete");
    task.query.text = "DELETE FROM t";
    task.setGrant("change", true);
    await task.runQuery();
    expect(task.query.result).toContain("未授权");
    task.setGrant("delete", true);
    const running = task.runQuery();
    await vi.waitFor(() => expect(task.proposal?.kind).toBe("delete"));
    task.decide(true, "other-database");
    expect(task.proposal?.kind).toBe("delete");
    task.decide(false);
    await running;
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    task.disconnect();
    expect(task.grants).toEqual(["read"]);
    expect(db.disconnect).toHaveBeenCalledWith("isolated");
  });
  it("requires monitoring access, refuses writes during polling, preserves query tabs", async () => {
    task.query.text = "SELECT 1";
    await task.listen();
    expect(task.listening).toBe(false);
    task.setGrant("listen", true);
    await task.listen();
    expect(task.listening).toBe(true);
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
    task.stopListening();
    task.newQuery();
    task.query.text = "DELETE FROM t";
    vi.mocked(db.chatQueryKind).mockResolvedValue("delete");
    task.setGrant("delete", true);
    await task.listen();
    expect(task.listening).toBe(false);
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
    task.closeQuery(2);
    expect(task.query.text).toBe("SELECT 1");
  });
  it("rejects a changed target before execution", async () => {
    vi.mocked(db.getProfile).mockResolvedValue({ ...profile, updated_at: 2 });
    await expect(execute({ profile, session }, { tool: "sql", sql: "SELECT 1" }, new AbortController().signal,
      { profileId: "a", grants: ["read"], expected: "read", monitoring: false, database: null, revision: 1, timeoutMs: 30000 })).rejects.toThrow("Connection changed");
    expect(db.chatQueryStart).not.toHaveBeenCalled();
  });
  it("warns on a slow manual query, waiting never extends the deadline and cancellation is scoped", async () => {
    vi.useFakeTimers();
    useExtremeSettingsStore.getState().update({ databaseSlowSeconds: 2, databaseTimeoutSeconds: 10 });
    const cancel = vi.spyOn(db, "queryCancel").mockResolvedValue("cancelling");
    vi.mocked(db.queryNext).mockImplementation(() => new Promise(() => {}));
    task.query.text = "SELECT * FROM huge";
    const done = task.runQuery();
    await vi.advanceTimersByTimeAsync(1999);
    expect(task.watch?.slow).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(task.phase).toBe("waiting");
    task.watch!.wait();
    expect(task.phase).toBe("running");
    await vi.advanceTimersByTimeAsync(8000);
    expect(cancel).toHaveBeenCalledWith("q");
    expect(task.watch?.timedOut).toBe(true);
    expect(task.watch?.stopping).toBe(true);
    await vi.advanceTimersByTimeAsync(5000);
    await done;
    expect(task.query.result).toContain("结果未知");
    expect(db.queryRelease).toHaveBeenCalledOnce();
    expect(task.watch).toBeUndefined();
  });

  it("stops a slow polling query and never schedules the next one after cancellation", async () => {
    vi.useFakeTimers();
    const cancel = vi.spyOn(db, "queryCancel").mockResolvedValue("cancelling");
    let finish!: () => void;
    vi.mocked(db.queryNext).mockImplementation(() => new Promise(resolve => {
      finish = () => resolve({ state: "cancelled", batch: null, query_id: "q", generation: 1,
        in_flight: 0, in_flight_bytes: 0 });
    }));
    task.query.text = "SELECT 1";
    task.setGrant("listen", true);
    const polling = task.listen();
    await vi.advanceTimersByTimeAsync(5000);
    task.watch!.stop();
    task.watch!.stop();
    expect(cancel).toHaveBeenCalledOnce();
    finish();
    await polling;
    expect(task.monitor).toContain("查询已取消");
    expect(task.listening).toBe(false);
    await vi.advanceTimersByTimeAsync(60000);
    expect(db.chatQueryStart).toHaveBeenCalledOnce();
  });

  it("cannot elevate a read-only profile or execute a refused AI change", async () => {
    task.target!.profile = { ...profile, read_only: true };
    task.setGrant("delete", true);
    expect(task.grants).toEqual(["read"]);
    vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ model: "test", content: '{"tool":"sql","sql":"DROP TABLE t"}' });
    vi.mocked(db.chatQueryKind).mockResolvedValue("delete");
    task.send({ text: "drop", selection, only: true, context: "" });
    await vi.waitFor(() => expect(task.busy).toBe(false));
    expect(db.chatQueryStart).not.toHaveBeenCalled();
    expect(task.proposal).toBeUndefined();
  });
  it("stale timers cannot cancel the next query", async () => {
    vi.useFakeTimers();
    const cancel = vi.spyOn(db, "queryCancel").mockResolvedValue("cancelling");
    task.query.text = "SELECT 1";
    await task.runQuery();
    await vi.advanceTimersByTimeAsync(60000);
    expect(cancel).not.toHaveBeenCalled();
    expect(task.watch).toBeUndefined();
  });
  it("binds delete approval to the connection, SQL snapshot and selected database", async () => {
    vi.mocked(db.chatQueryKind).mockResolvedValue("delete");
    task.setGrant("delete", true);
    task.query.text = "DELETE FROM t WHERE id=7";
    const run = task.runQuery();
    await vi.waitFor(() => expect(task.proposal?.kind).toBe("delete"));
    task.query.text = "DROP TABLE t";
    task.decide(true, profile.name);
    await run;
    expect(db.chatQueryStart).toHaveBeenCalledWith(session.session_id, "DELETE FROM t WHERE id=7",
      expect.anything(), expect.objectContaining({ expected: "delete", deleteConfirmation: "sample" }));
    vi.spyOn(db, "useDatabase").mockResolvedValue({ ...session, current_database: "archive" });
    await task.choose("archive");
    expect(task.grants).toEqual(["read"]);
  });

  it("subscribes only after an explicit grant and unsubscribes when it is revoked", async () => {
    task.target = { profile: { ...profile, engine: "redis" }, session: null };
    const subscribe = vi.spyOn(db, "chatRedisSubscribe").mockResolvedValue("subscription");
    const unsubscribe = vi.spyOn(db, "redisUnsubscribe").mockResolvedValue();
    task.channel = "changes";
    await task.listen();
    expect(subscribe).not.toHaveBeenCalled();
    task.setGrant("listen", true);
    await task.listen();
    expect(subscribe).toHaveBeenCalledWith("a", 0, "changes", expect.any(Function),
      expect.objectContaining({ expected: "listen", database: "0" }));
    task.setGrant("listen", false);
    expect(unsubscribe).toHaveBeenCalledWith("subscription");
    expect(task.listening).toBe(false);
  });

  it("redacts sensitive origin columns even if aliased before sending results to the model", async () => {
    const next = vi.mocked(db.queryNext);
    const base = { state: "running" as const, query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0 };
    next.mockResolvedValueOnce({ ...base, batch: { kind: "result_set", result_set_id: "r", index: 0,
      columns: [{ name: "alias", org_name: "api_key" } as import("@/api/types/database").DbColumn],
      statement: "SELECT api_key AS alias FROM t" } });
    next.mockResolvedValueOnce({ ...base, batch: { kind: "rows", result_set_id: "r", sequence: 1, bytes: 8,
      rows: [[{ kind: "text", value: "testsecret", bytes: 10, truncated: false }]] } });
    const result = await execute({ profile, session }, { tool: "sql", sql: "SELECT api_key AS alias FROM t" },
      new AbortController().signal, { profileId: "a", grants: ["read"], expected: "read", monitoring: false,
        database: null, revision: 1, timeoutMs: 30000 });
    expect(JSON.stringify(result)).toContain("[REDACTED]");
    expect(JSON.stringify(result)).not.toContain("testsecret");
  });

  it("limits Redis actions to the correct engine and positive expiry on writable profiles", () => {
    const redis = { ...profile, engine: "redis" } as DatabaseProfile;
    const expire = { tool: "expire", index: 2, key: "cache", ttlMs: 5000 };
    expect(parseAction(sql, redis)).toBeNull();
    expect(parseAction(JSON.stringify(expire), redis)).toEqual(expire);
    expect(parseAction(JSON.stringify(expire), { ...redis, read_only: true })).toBeNull();
    expect(parseAction(JSON.stringify({ ...expire, ttlMs: 0 }), redis)).toBeNull();
    expect(parseAction(JSON.stringify(expire), profile)).toBeNull();
  });
});

const queuedRequest = { text: "queued", selection, context: "", only: false };
it.each(["lost", "unknown"])("retains local data on %s status without replay", async status => {
  task.query.text = "SELECT 1";
  await task.runQuery();
  task.setGrant("delete", true);
  if (status === "lost") vi.mocked(db.sessionInfo).mockResolvedValue({ ...session, state: "lost" });
  else vi.mocked(db.sessionInfo).mockRejectedValue(new Error("IPC"));
  await task.refreshSession();
  expect(task.query.text).toBe("SELECT 1");
  expect(task.query.result).toContain("completed");
  expect(task.journal.entries[0].state).toBe("success");
  expect(task.grants).toEqual(["read"]);
  expect(task.connectionNotice).toContain(status === "lost" ? "断开" : "无法确认");
  expect(task.target).toBeUndefined();
  await task.connect();
  expect(task.query.result).toContain("completed");
  expect(db.chatQueryStart).toHaveBeenCalledOnce();
});
it("never transfers a stale draft to a changed profile", async () => {
  task.query.text = "SELECT 1";
  vi.mocked(db.sessionInfo).mockRejectedValue(new Error("IPC"));
  await task.runQuery();
  vi.mocked(db.getProfile).mockResolvedValue({ ...profile, updated_at: 2 });
  await task.connect();
  expect(task.query.text).toBe("");
  expect(task.query.result).toBe("");
});
it.each(["cancelled", "failed", "completed", "outcome_unknown"] as const)("respects %s after stop and retains queued input", async state => {
  vi.useFakeTimers();
  vi.spyOn(db, "queryCancel").mockResolvedValue("cancelling");
  const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: "ok", model: "test" });
  let finish!: () => void;
  vi.mocked(db.queryNext).mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve({ state, batch: null, query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0 });
  }));
  task.query.text = "SELECT 1";
  const pending = task.runQuery();
  await vi.advanceTimersByTimeAsync(1);
  task.send(queuedRequest, "queue");
  task.stop();
  finish();
  await pending;
  await vi.advanceTimersByTimeAsync(1);
  expect(task.journal.entries[0].state).toBe(({ completed: "success", outcome_unknown: "review", failed: "failed", cancelled: "cancelled" })[state]);
  if (state === "completed") expect(task.query.result).toContain("completed");
  expect(task.queued + ai.mock.calls.length).toBe(1);
  if (state === "outcome_unknown") {
    expect(task.queued).toBe(1);
    expect(task.phase).toBe("waiting");
    expect(ai).not.toHaveBeenCalled();
  }
});
it("does not count errors or accept overlapping foreground sends during polling", async () => {
  task.query.text = "SELECT 1";
  task.setGrant("listen", true);
  vi.mocked(db.queryNext).mockResolvedValue({ state: "failed", batch: null, query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0 });
  const pending = task.listen();
  expect(task.send(queuedRequest)).toBe(false);
  await pending;
  expect(task.monitor).toContain("failed");
  expect(task.sampleCount).toBe(0);
  expect(task.lastSample).toBeUndefined();
});
it.each(["只分析，不执行", "Analyze this slow query. Do not execute SQL."])("blocks database dispatch for %s", async text => {
  vi.mocked(db.getProfile).mockClear();
  vi.mocked(db.databases).mockClear();
  vi.spyOn(db, "invalidateMetadata").mockResolvedValue({ profile_id: "a", entries: 0, last_invalidated_at: null });
  vi.spyOn(opsApi, "aiChatStream").mockResolvedValueOnce({ content: '{"tool":"databases"}', model: "test" })
    .mockResolvedValueOnce({ content: sql, model: "test" }).mockResolvedValue({ content: "analysis", model: "test" });
  useExtremeSettingsStore.getState().update({ databaseConfirmRead: false });
  task.send({ ...queuedRequest, text });
  await vi.waitFor(() => expect(task.busy).toBe(false));
  for (const spy of [db.chatQueryKind, db.getProfile, db.invalidateMetadata, db.databases, db.chatQueryStart])
    expect(spy).not.toHaveBeenCalled();
  expect(task.proposal).toBeUndefined();
});

it("keeps the second owner independent while a stopped poll waits for a query handle", async () => {
  const other = new DatabaseConversation("other", profile.id, vi.fn());
  const cancel = vi.spyOn(db, "queryCancel").mockResolvedValue("cancelling");
  let resolve!: () => void;
  vi.mocked(db.chatConnect).mockResolvedValue({ ...session, session_id: "other-session" });
  await other.connect();
  vi.mocked(db.chatQueryStart).mockImplementationOnce(() => new Promise(done => {
    resolve = () => done({ query_id: "old" } as Awaited<ReturnType<typeof db.chatQueryStart>>);
  }));
  task.query.text = "SELECT 1";
  task.setGrant("listen", true);
  const pending = task.listen();
  await vi.waitFor(() => expect(db.chatQueryStart).toHaveBeenCalledOnce());
  task.stopListening();
  const accepted = task.send(queuedRequest);
  other.query.text = "SELECT 2";
  vi.mocked(db.sessionInfo).mockResolvedValueOnce(other.target!.session!);
  await other.runQuery();
  vi.mocked(db.queryNext).mockResolvedValueOnce({ state: "cancelled", batch: null, query_id: "old", generation: 1, in_flight: 0, in_flight_bytes: 0 });
  resolve();
  await pending;
  expect(accepted).toBe(false);
  expect(cancel.mock.calls).toEqual([["old"]]);
  expect(other.query.result).toContain("completed");
  expect(task.watch).toBeUndefined();
  other.disconnect(true);
});
it("pauses a queued request on lost result transport until manual review", async () => {
  task.query.text = "SELECT 1";
  const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: "ok", model: "test" });
  vi.mocked(db.queryNext).mockRejectedValueOnce(new Error("IPC"));
  const pending = task.runQuery();
  task.send(queuedRequest, "queue");
  await pending;
  expect(task.journal.entries[0].state).toBe("review");
  expect(ai).not.toHaveBeenCalled();
  task.resumeQueue();
  await vi.waitFor(() => expect(task.busy).toBe(false));
  expect(ai).toHaveBeenCalledOnce();
  expect(db.chatQueryStart).toHaveBeenCalledOnce();
});

it("honours a structured analysis-only request even if the visible quote is edited", async () => {
  const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValueOnce({ content: sql, model: "test" })
    .mockResolvedValue({ content: "ok", model: "test" });
  const request = { ...queuedRequest, analysisOnly: true, text: "Explain this" };
  task.send(request);
  await vi.waitFor(() => expect(ai).toHaveBeenCalled());
  expect(db.chatQueryKind).not.toHaveBeenCalled();
  expect(task.proposal).toBeUndefined();
});
it("does not automatically process a queued message when the start receipt is unknown", async () => {
  const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: "unexpected", model: "test" });
  vi.mocked(db.chatQueryStart).mockRejectedValue({ stage: "outcome_unknown", message: "IPC" });
  task.query.text = "SELECT 1";
  const pending = task.runQuery();
  task.send(queuedRequest);
  await pending;
  expect(task.journal.entries[0].state).toBe("review");
  expect(task.queued).toBe(1);
  expect(ai).not.toHaveBeenCalled();
});

it("processes a queued message once after an ordinary failure", async () => {
  vi.mocked(db.queryNext).mockResolvedValueOnce({ state: "failed", query_id: "q", batch: null,
    generation: 1, in_flight: 0, in_flight_bytes: 0 });
  const ai = vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: "done", model: "test" });
  task.query.text = "SELECT 1";
  const pending = task.runQuery();
  task.send(queuedRequest, "queue");
  await pending;
  await vi.waitFor(() => expect(task.busy).toBe(false));
  expect(task.journal.entries[0].state).toBe("failed");
  expect(ai).toHaveBeenCalledOnce();
  expect(db.chatQueryStart).toHaveBeenCalledOnce();
});

it("unknown chat results use the unverified step and never offer a failed-turn retry", async () => {
  useExtremeSettingsStore.getState().update({ databaseConfirmRead: false });
  vi.spyOn(opsApi, "aiChatStream").mockResolvedValue({ content: sql, model: "test" });
  vi.mocked(db.queryNext).mockResolvedValueOnce({ state: "outcome_unknown", query_id: "q", batch: null,
    generation: 1, in_flight: 0, in_flight_bytes: 0 });
  task.send(queuedRequest);
  await vi.waitFor(() => expect(task.busy).toBe(false));
  const message = useExtremeStore.getState().messages.slice(-1)[0];
  expect(message.interrupted).toBeFalsy();
  expect(message.parts?.find(p => p.kind === "step")?.databaseStep?.blocked).toBe("uncertain");
  expect(task.phase).toBe("waiting");
  expect(db.chatQueryStart).toHaveBeenCalledOnce();
});
