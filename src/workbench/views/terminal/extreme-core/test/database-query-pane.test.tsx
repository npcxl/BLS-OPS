import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, afterEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import * as toasts from "@/components/ui/toast";
import { databaseApi, opsApi } from "@/api/ops-api";
import type { DatabaseProfile, DbSessionInfo } from "@/api/types/database";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { DatabaseContext } from "../database-context";
import { DatabaseConversation, useDatabaseConversations } from "../database-conversation";
import { QueryResult } from "../DatabaseQueryResult";
import { DatabaseListCard } from "../DatabaseListCard";
import { DatabaseApproval, DatabaseInlineApproval, DatabasePane } from "../DatabasePane";
import type { DatabaseCard } from "../database-turn";

vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({ writeText: vi.fn(), readText: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const previous = useExtremeStore.getState();
const language = i18n.language;
const card: DatabaseCard = { kind: "result", id: "27", owner: "demo", profileId: "local", revision: 7,
  database: "sample", connection: "MySQL", count: 27, rows: [] };
const sql = "SELECT id FROM orders LIMIT 27";
const result = JSON.stringify({ results: [{ columns: ["id"] }, ...Array.from({ length: 27 }, (_, i) => [i + 1])] });
let task: DatabaseConversation, holder: HTMLDivElement, root: ReturnType<typeof createRoot>, revision: number;
function render() {
  root.render(<DatabaseContext.Provider value={{ task, revision: ++revision }}>
    <main>
      {task.proposal && <DatabaseApproval task={task} inline/>}
      {task.lastCard && <DatabaseListCard card={task.lastCard}/>}
    </main>
    <DatabasePane task={task} width={340} overlay={false} expanded={false} onQuote={vi.fn()}/>
  </DatabaseContext.Provider>);
}
const editor = () => holder.querySelector<HTMLTextAreaElement>("aside textarea")!;
const click = async (selector: string, label: string) => {
  const buttons = Array.from(holder.querySelectorAll<HTMLElement>(selector)).filter(b => b.textContent === label);
  expect(buttons).toHaveLength(1);
  await act(async () => buttons[0].click());
};
const checkResult = () => {
  expect(holder.querySelectorAll("aside textarea")).toHaveLength(1);
  expect(holder.querySelectorAll("aside table")).toHaveLength(1);
  expect(holder.querySelectorAll("aside tbody tr")).toHaveLength(27);
  expect(databaseApi.chatQueryStart).not.toHaveBeenCalled();
};
beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(databaseApi, "chatQueryStart").mockRejectedValue(new Error("unexpected query"));
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.setState({ workspaceId: "demo", paneView: "split" });
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
  revision = 0;
  task = new DatabaseConversation("demo", "local", render);
  task.target = {
    profile: { id: "local", name: "MySQL", engine: "mysql", updated_at: 7, engine_options: {} } as DatabaseProfile,
    session: { profile_id: "local", session_id: "mock", current_database: "sample" } as DbSessionInfo,
  };
  task.results.set(card.id, { card, sql, result });
  task.lastCard = card;
});
afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  useExtremeStore.setState(previous, true);
  await i18n.changeLanguage(language);
  vi.mocked(writeText).mockReset();
  vi.mocked(invoke).mockReset();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("流式刷新同一查询结果只保留一个编辑器和一张结果表", async () => {
  Object.assign(task.query, { text: sql, executed: sql, result });
  await act(async () => render());
  const node = editor();
  node.setSelectionRange(2, 5);
  for (let i = 0; i < 6; i++) {
    await act(async () => render());
    checkResult();
    expect(editor()).toBe(node);
    expect(editor().selectionStart).toBe(2);
    expect(task.queries).toHaveLength(1);
  }
});

it("重复查看同一卡只定位，切换查询保留草稿、选区和结果，显式新建只增加一次", async () => {
  const tabs = 'aside [role="tab"]';
  Object.assign(task.query, { text: "SELECT 99", result: JSON.stringify({ results: [{ columns: ["n"] }, [99]] }) });
  await act(async () => render());
  editor().setSelectionRange(1, 4, "backward");
  await click("main button", "在右侧查看");
  const original = editor();
  expect(original.value).toBe(sql);
  original.setSelectionRange(7, 9);
  for (let i = 0; i < 3; i++) {
    await click("main button", "在右侧查看");
    checkResult();
    expect(editor()).toBe(original);
    expect(task.queries).toHaveLength(1);
  }
  await click("main button", "新建查询");
  expect(task.queries).toHaveLength(2);
  expect(editor().value).toBe(sql);
  expect(holder.querySelector("aside table")).toBeNull();
  await click(tabs, "查询 1");
  expect(editor().value).toBe("SELECT 99");
  expect([editor().selectionStart, editor().selectionEnd, editor().selectionDirection]).toEqual([1, 4, "backward"]);
  expect(holder.querySelector("aside tbody")?.textContent).toContain("99");
  await click(tabs, "对话结果");
  expect([editor().selectionStart, editor().selectionEnd]).toEqual([7, 9]);
  checkResult();
});

it("长按执行快捷键只发送一次，再次查看卡片恢复原始结果并保留编辑内容", async () => {
  await act(async () => task.showCard(card));
  const run = vi.spyOn(task, "runQuery").mockResolvedValue();
  for (const repeat of [false, true, true]) {
    await act(async () => {
      editor().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, repeat, bubbles: true }));
    });
  }
  expect(run).toHaveBeenCalledOnce();
  Object.assign(task.query, { text: "SELECT 42", executed: "SELECT 42", result: "42" });
  await act(async () => render());
  await click("main button", "在右侧查看");
  checkResult();
  expect(editor().value).toBe("SELECT 42");
  expect(task.query.executed).toBe(sql);
  expect(run).toHaveBeenCalledOnce();
});

it("失联后重连到其他数据库不沿用对话预览，也不重放 SQL", async () => {
  const { profile, session } = task.target!;
  vi.spyOn(databaseApi, "sessionInfo").mockRejectedValue(new Error("IPC"));
  vi.spyOn(databaseApi, "disconnect").mockResolvedValue();
  vi.spyOn(databaseApi, "getProfile").mockResolvedValue(profile);
  vi.spyOn(databaseApi, "chatConnect").mockResolvedValue({ ...session!, current_database: "another" });
  vi.spyOn(databaseApi, "databases").mockResolvedValue([]);
  await act(async () => task.showCard(card));
  checkResult();
  await act(async () => task.refreshSession());
  await act(async () => task.connect());
  expect(task.database).toBe("another");
  expect(task.preview).toBeUndefined();
  expect(editor().value).toBe("");
  await act(async () => task.showCard(card));
  expect(task.pane).toBe("objects");
  expect(databaseApi.chatQueryStart).not.toHaveBeenCalled();
});

// Keep the real query API, grant checks, batch reader and journal. Only the
// native boundary is fake. Each start gets its own handle and distinct rows.
function mockQueryBridge(outcome: "completed" | "outcome_unknown") {
  vi.mocked(databaseApi.chatQueryStart).mockRestore();
  const { profile, session } = task.target!;
  const handles = new Map<string, number>();
  const bridge = vi.mocked(invoke).mockClear().mockImplementation(async (command, args) => {
    if (command === "db_chat_query_kind") return "read";
    if (command === "db_profile_get") return profile;
    if (command === "db_session_info") return session;
    if (command === "db_chat_query_start") {
      const query_id = "run-" + (handles.size + 1);
      handles.set(query_id, 0);
      return { query_id, generation: 1, state: "running" };
    }
    if (command === "db_query_next") {
      const { queryId } = args as { queryId: string };
      const index = handles.get(queryId);
      if (index == null || index > 2) throw new Error("Unexpected query handle or batch");
      handles.set(queryId, index + 1);
      const base = { query_id: queryId, generation: 1, in_flight: 0, in_flight_bytes: 0 };
      if (outcome === "outcome_unknown" || index === 2) return { ...base, state: outcome, batch: null };
      const result_set_id = queryId + "-set";
      const batch = index === 0
        ? { kind: "result_set", result_set_id, index: 0, columns: [{ name: "id" }], statement: sql }
        : { kind: "rows", result_set_id, sequence: 0, bytes: 108, rows: Array.from({ length: 27 }, (_, i) =>
            [{ kind: "int", unsigned: false, value: String((queryId === "run-1" ? 1 : 101) + i) }]) };
      return { ...base, state: "running", batch };
    }
    return null;
  });
  return (name: string) => bridge.mock.calls.filter(([cmd]) => cmd === name).map(([, args]) => args);
}

it("MySQL 对话授权后只发起一次，重放保持同一结果，主动重跑同一 SQL 产生独立历史", async () => {
  const target = task.target;
  useExtremeStore.getState().addDatabaseWorkspace("local", "MySQL");
  task = new DatabaseConversation(useExtremeStore.getState().workspaceId!, "local", render);
  task.target = target;
  const calls = mockQueryBridge("completed");
  vi.spyOn(opsApi, "aiChatStream")
    .mockResolvedValueOnce({ content: JSON.stringify({ tool: "sql", sql }), model: "mock" })
    .mockResolvedValueOnce({ content: "查询完成", model: "mock" });
  await act(async () => {
    task.send({ text: "查询订单编号", context: "", only: false, selection: { providerId: "mock", model: "mock" } });
  });
  const starts = () => calls("db_chat_query_start");
  expect(starts()).toHaveLength(0);
  await click("main button", "允许本次");
  const request = expect.objectContaining({ sql, sessionId: "mock",
    access: expect.objectContaining({ database: "sample", expected: "read", grants: ["read"] }) });
  expect(starts()).toEqual([request]);
  const first = task.journal.entries[0];
  expect(first).toMatchObject({ text: sql, source: "chat", state: "success", rows: 27 });
  const source = task.lastCard!.id;
  const tabs = 'aside [role="tab"]';
  const checkReplay = () => {
    expect(starts()).toHaveLength(1);
    expect(calls("db_query_start")).toHaveLength(0);
    expect(calls("db_query_release")).toEqual([{ queryId: "run-1" }]);
    expect([...task.results.keys()]).toEqual([source]);
    expect(task.journal.entries).toEqual([first]);
    expect(holder.querySelectorAll("main [data-kind=result]")).toHaveLength(1);
    expect(holder.querySelectorAll("aside table")).toHaveLength(1);
    expect(holder.querySelectorAll("aside tbody tr")).toHaveLength(27);
    expect(holder.querySelector("aside td")?.textContent).toBe("1");
  };
  await click("main button", "在右侧查看");
  checkReplay();
  await click(tabs, "查询 1");
  await click(tabs, "对话结果");
  await click(tabs, "历史");
  expect(holder.querySelectorAll("aside article")).toHaveLength(1);
  await click(tabs, "查询");
  await click("main button", "在右侧查看");
  await act(async () => root.render(null));
  await act(async () => render());
  checkReplay();

  await click("aside button", "执行查询");
  expect(starts()).toEqual([request, request]);
  expect(calls("db_query_release")).toEqual([{ queryId: "run-1" }, { queryId: "run-2" }]);
  expect(task.journal.entries).toEqual([expect.objectContaining({
    text: sql, state: "success", source: "manual", rows: 27,
  }), first]);
  expect(task.journal.entries[0].id).not.toBe(first.id);
  expect(holder.querySelectorAll("aside table")).toHaveLength(1);
  expect(holder.querySelector("aside td")?.textContent).toBe("101");
  await click("main button", "在右侧查看");
  expect(holder.querySelector("aside td")?.textContent).toBe("1");
  await click(tabs, "历史");
  expect(holder.querySelectorAll("aside article")).toHaveLength(2);
  expect(starts()).toHaveLength(2);
  expect(calls("db_query_start")).toHaveLength(0);
});

it("MySQL 明确返回结果未知后切换历史和重新挂载不会自动重试", async () => {
  const calls = mockQueryBridge("outcome_unknown");
  await act(async () => render());
  await click("main button", "新建查询");
  await click("aside button", "执行查询");
  expect(task.review).toContain("结果未知");
  await click('aside [role="tab"]', "历史");
  await click("aside button[aria-pressed]", "结果未知");
  expect(holder.querySelector("aside")?.textContent?.match(/切勿直接重试/g)).toHaveLength(1);
  expect(holder.querySelectorAll("aside article")).toHaveLength(1);
  await click('aside [role="tab"]', "查询");
  await act(async () => root.render(null));
  await act(async () => render());
  expect(holder.querySelector("aside")?.textContent).toContain("结果未知");
  expect(task.journal.entries).toEqual([expect.objectContaining({ text: sql, state: "review" })]);
  expect(calls("db_chat_query_start")).toHaveLength(1);
  expect(calls("db_query_start")).toHaveLength(0);
  expect(calls("db_query_next")).toEqual([{ queryId: "run-1" }]);
  expect(calls("db_query_release")).toEqual([{ queryId: "run-1" }]);
});

it.each([
  ["completed", "已完成", "Done"],
  ["outcome_unknown", "结果未知", "Outcome unknown"],
] as const)("诊断摘要只复制当前运行的安全字段，不执行数据库操作 · %s", async (outcome, zh, en) => {
  const toast = vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
  const write = vi.mocked(writeText).mockResolvedValue(undefined);
  const calls = mockQueryBridge(outcome);
  Object.assign(task.target!.profile, { name: "private-alias", host: "hidden.example", username: "private-user",
    engine_options: { path: "/private/db" }, credential_id: "private-credential" });
  task.query.text = "SELECT 'secret-value' AS private_column";
  await act(async () => render());
  await click("aside button", "执行查询");
  expect(calls("db_chat_query_start")).toHaveLength(1);
  const entry = task.journal.entries[0];
  expect(entry.engine).toBe("mysql");
  Object.assign(entry, { started: Date.parse("2026-01-01T01:02:03.456+08:00"), elapsed: 0,
    detail: "private-error\nstack trace: private-credential", database: "private-database", rows: 7132 });
  task.query.result = "private-row";
  task.target = undefined;
  await click('aside [role="tab"]', "历史");
  expect(holder.querySelector("aside article")?.textContent).toContain(zh);
  expect(write).not.toHaveBeenCalled();
  const before = vi.mocked(invoke).mock.calls.length;
  await click("aside article button", "复制诊断摘要");
  expect(write.mock.calls).toEqual([[
    "引擎 · MySQL\n运行状态 · " + zh + "\n开始时间 (UTC) · 2025-12-31T17:02:03.456Z\n查询耗时 · 0 ms",
  ]]);
  expect(toast).toHaveBeenCalledWith(i18n.t("Copied"), "success", expect.objectContaining({ persist: false }));
  await act(async () => { await i18n.changeLanguage("en"); });
  expect(write).toHaveBeenCalledTimes(1);
  await click("aside article button", "Copy diagnostic summary");
  expect(write.mock.calls[1]).toEqual([
    "Engine · MySQL\nStatus · " + en + "\nStarted (UTC) · 2025-12-31T17:02:03.456Z\nQuery duration · 0 ms",
  ]);
  expect(invoke).toHaveBeenCalledTimes(before);
  expect(task.journal.entries).toHaveLength(1);
});

it("未识别的引擎与无效时间不进入摘要，剪贴板拒绝时只报告失败", async () => {
  const toast = vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
  const write = vi.mocked(writeText).mockRejectedValueOnce(new Error("private details"));
  const entry = task.journal.start("private-db", "SELECT 'private'", true);
  Object.assign(entry, { engine: "mysql://private-host", started: Number.NaN, elapsed: -1, state: "review" });
  await act(async () => task.openPane("history"));
  expect(write).not.toHaveBeenCalled();
  const before = vi.mocked(invoke).mock.calls.length;
  await click("aside article button", "复制诊断摘要");
  expect(write.mock.calls).toEqual([["运行状态 · 结果未知"]]);
  expect(toast).toHaveBeenCalledOnce();
  expect(toast).toHaveBeenCalledWith("复制失败，请检查剪贴板权限", "error", expect.objectContaining({ persist: false }));
  expect(invoke).toHaveBeenCalledTimes(before);
});

// Use the workspace owner map and approval button, not a direct call to decide().
function ApprovalWorkspace() {
  const entries = useExtremeStore(s => s.workspaces);
  const current = useExtremeStore(s => s.workspaceId);
  const view = useDatabaseConversations(entries, current, true);
  if (!view.task) return null;
  task = view.task;
  return <DatabaseContext.Provider value={view}>
    <main>{task.proposal?.turnId && <DatabaseInlineApproval turnId={task.proposal.turnId}/>}</main>
  </DatabaseContext.Provider>;
}

it.each(["valid", "lost", "replaced", "reconnected", "generation", "database", "unverified"] as const)(
  "只读审批只属于原工作区和原会话，切换 A → B → A 后会话为 %s", async mode => {
    const calls = mockQueryBridge("completed");
    const profile = task.target!.profile;
    const session = (id: string, generation = 1): DbSessionInfo => ({
      profile_id: id, session_id: id + "-" + generation, current_database: "sample",
      generation, state: "ready", read_only: true,
    } as DbSessionInfo);
    vi.spyOn(databaseApi, "getProfile").mockImplementation(async id => ({ ...profile, id, name: "MySQL-" + id }));
    vi.spyOn(databaseApi, "chatConnect").mockImplementation(async id => session(id));
    vi.spyOn(databaseApi, "databases").mockResolvedValue([]);
    const info = vi.spyOn(databaseApi, "sessionInfo").mockResolvedValue(session("A"));
    vi.spyOn(opsApi, "aiChatStream")
      .mockResolvedValueOnce({ content: JSON.stringify({ tool: "sql", sql }), model: "mock" })
      .mockResolvedValueOnce({ content: "查询完成", model: "mock" });
    const state = useExtremeStore.getState;
    state().addDatabaseWorkspace("A", "MySQL-A");
    await act(async () => root.render(<ApprovalWorkspace/>));
    const a = task;
    await act(async () => {
      a.send({ text: "查询订单编号", context: "", only: false, selection: { providerId: "mock", model: "mock" } });
    });
    const proposal = a.proposal!;
    expect(proposal.text).toBe(sql);
    await act(async () => state().addDatabaseWorkspace("B", "MySQL-B"));
    expect(task.target?.session?.session_id).toBe("B-1");
    expect(holder.querySelector('[data-testid="agent-approval"]')).toBeNull();
    if (mode === "lost") info.mockResolvedValue({ ...session("A"), state: "lost" });
    if (mode === "generation") info.mockResolvedValue({ ...session("A"), generation: 2 });
    if (mode === "database") info.mockResolvedValue({ ...session("A"), current_database: "another" });
    if (mode === "unverified") info.mockRejectedValue(new Error("IPC"));
    if (mode === "replaced") {
      // Simulate a session replacement on the same profile while its card is hidden.
      a.target!.session = session("A", 2);
      info.mockResolvedValue(session("A", 2));
    }
    if (mode === "reconnected") {
      await act(async () => a.disconnect());
      vi.mocked(databaseApi.chatConnect).mockResolvedValueOnce(session("A", 2));
      await act(async () => a.connect());
      expect(a.target?.session?.session_id).toBe("A-2");
    }
    await act(async () => state().openWorkspace(a.owner));
    expect(task).toBe(a);
    expect(calls("db_chat_query_start")).toHaveLength(0);
    const approval = holder.querySelector('[data-testid="agent-approval"]');
    if (mode === "reconnected") {
      expect(approval).toBeNull();
      expect(a.proposal).toBeUndefined();
    } else {
      expect(approval?.textContent).toContain("MySQL-A");
      expect(a.proposal).toBe(proposal);
      await click("main button", "允许本次");
    }
    expect(calls("db_query_start")).toHaveLength(0);
    expect(calls("db_chat_query_start")).toEqual(mode === "valid" ? [expect.objectContaining({
      sql, sessionId: "A-1", access: expect.objectContaining({ profileId: "A", expected: "read", database: "sample" }),
    })] : []);
    expect(a.results.size).toBe(mode === "valid" ? 1 : 0);
    if (mode !== "valid" && mode !== "reconnected") {
      expect(a.journal.entries[0]).toMatchObject({ state: "blocked", detail: expect.stringContaining("审批已失效") });
      expect(calls("db_query_next")).toHaveLength(0);
    }
    expect(info.mock.calls.every(([id]) => id === "A-1")).toBe(true);
  },
);

it("结果未知仅筛选当前连接的待核对记录，保留搜索、异常汇总和原始历史", async () => {
  const calls = mockQueryBridge("completed");
  for (const state of ["checking", "running", "success", "blocked", "failed", "cancelled", "review"] as const) {
    const entry = task.journal.start(state === "review" ? "orders" : "sample", "SELECT '" + state + "'", true);
    entry.state = state;
    entry.pinned = state === "blocked";
    entry.slow = state === "failed";
  }
  const original = structuredClone(task.journal.entries);
  await act(async () => task.openPane("history"));
  const rows = () => Array.from(holder.querySelectorAll("aside article pre"), node => node.textContent);
  const filter = (name: string) => click("aside button[aria-pressed]", name);
  const search = async (text: string) => {
    const input = holder.querySelector<HTMLInputElement>('aside input[aria-label="搜索库名或语句"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };
  const all = rows();
  expect(all).toHaveLength(7);
  expect(all[0]).toBe("SELECT 'blocked'");
  await filter("异常");
  expect(rows()).toEqual(["SELECT 'blocked'", "SELECT 'review'", "SELECT 'failed'"]);
  await filter("结果未知");
  expect(rows()).toEqual(["SELECT 'review'"]);
  expect(holder.querySelector("aside article")?.textContent).toContain("结果未知");
  expect(holder.querySelector("aside")?.textContent).toContain("语句可能已执行");
  await search(" ORDERS ");
  expect(rows()).toEqual(["SELECT 'review'"]);
  await search("failed");
  expect(rows()).toEqual([]);
  expect(holder.querySelector("aside")?.textContent).toContain("暂无匹配记录");
  await filter("异常");
  expect(rows()).toEqual(["SELECT 'failed'"]);
  await search("");
  await filter("收藏");
  expect(rows()).toEqual(["SELECT 'blocked'"]);
  await filter("慢查询");
  expect(rows()).toEqual(["SELECT 'failed'"]);
  await filter("全部");
  expect(rows()).toEqual(all);
  await act(async () => { await i18n.changeLanguage("en"); });
  await filter("Outcome unknown");
  expect(rows()).toEqual(["SELECT 'review'"]);
  expect(holder.querySelector("aside")?.textContent).toContain("The statement may have run");
  expect(task.journal.entries).toEqual(original);
  expect(calls("db_chat_query_start")).toHaveLength(0);
  expect(calls("db_query_start")).toHaveLength(0);
  expect(writeText).not.toHaveBeenCalled();
});

function expectLocalHistoryOnly() {
  expect(databaseApi.chatQueryStart).not.toHaveBeenCalled();
  // The workspace store can flush a debounced save from a previous render.
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name !== "extreme_workspace_sync")).toEqual([]);
}

const trash = () => holder.querySelector<HTMLButtonElement>('aside button[aria-label="清理查询历史"]')!;
const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
async function respondToCleanup(text: string) {
  const button = Array.from(dialog()!.querySelectorAll("button")).find(b => b.textContent === text);
  expect(button).toBeTruthy();
  await act(async () => button!.click());
}

it("筛选只显示一条时，清理须确认当前连接全部库的可清理条数；保留保护记录和冻结结果", async () => {
  const saved = task.results.get(card.id);
  for (const state of ["success", "failed", "blocked", "cancelled", "running", "checking", "review", "success"] as const) {
    const entry = task.journal.start(state === "failed" ? "visible" : "other", "sample-" + state, true);
    entry.state = state;
  }
  task.journal.entries[0].pinned = true;
  const original = structuredClone(task.journal.entries);
  await act(async () => task.openPane("history"));
  await click("aside button[aria-pressed]", "异常");
  const input = holder.querySelector<HTMLInputElement>('aside input[aria-label="搜索库名或语句"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "visible");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(holder.querySelectorAll("aside article")).toHaveLength(1);
  await act(async () => trash().click());
  expect(dialog()?.textContent).toContain("当前连接所有库的 4 条本地查询记录");
  expect(dialog()?.textContent).toContain("包括当前筛选未显示的记录");
  expect(dialog()?.textContent).toContain("保留收藏、待确认、执行中和结果未知的记录");
  expect(task.journal.entries).toEqual(original);
  await respondToCleanup("取消");
  expect(dialog()).toBeNull();
  expect(task.journal.entries).toEqual(original);
  await act(async () => trash().click());
  await respondToCleanup("确认清理");
  expect(dialog()).toBeNull();
  expect(task.journal.entries).toEqual(original.slice(0, 4));
  expect(trash().disabled).toBe(true);
  expect(input.value).toBe("visible");
  expect(holder.querySelector('aside button[aria-pressed="true"]')?.textContent).toBe("异常");
  expect(task.results.get(card.id)).toBe(saved);
  expect(task.lastCard).toBe(card);
  expectLocalHistoryOnly();
});

it.each(["断线", "替换会话", "切库", "切连接", "新增", "满额新增", "同数替换", "收藏", "结果未知"] as const)(
  "清理确认期间发生%s，旧确认无效且不修改任何记录", async change => {
    if (change === "满额新增") {
      for (let i = 0; i < 49; i++) task.journal.start("sample", "fixture", true).state = "success";
    }
    const entry = task.journal.start("sample", "fixture", true);
    entry.state = "success";
    await act(async () => task.openPane("history"));
    await act(async () => trash().click());
    expect(dialog()).toBeTruthy();
    const previous = task;
    if (change === "断线") task.target = undefined;
    if (change === "替换会话") task.target!.session = { ...task.target!.session!, session_id: "next" };
    if (change === "切库") task.target!.session!.current_database = "other";
    if (change === "切连接") {
      task = new DatabaseConversation("demo", "other", render);
      task.target = {
        profile: { ...previous.target!.profile, id: "other" },
        session: { ...previous.target!.session!, profile_id: "other", session_id: "next" },
      };
      task.pane = "history";
      task.journal.start("sample", "fixture", true).state = "success";
    }
    if (change === "新增") task.journal.start("sample", "new", true);
    if (change === "满额新增") {
      task.journal.start("sample", "fixture", true).state = "success";
      expect(task.journal.entries).toHaveLength(50);
    }
    if (change === "同数替换") task.journal.entries[0] = { ...entry, id: "next" };
    if (change === "收藏") entry.pinned = true;
    if (change === "结果未知") entry.state = "review";
    const before = structuredClone(task.journal.entries);
    const old = structuredClone(previous.journal.entries);
    // 模拟变更已发生但 React 还没重绘，确认回调也必须核对实时数据。
    if (change === "切连接" || change === "断线") await act(async () => render());
    else await respondToCleanup("确认清理");
    expect(dialog()).toBeNull();
    expect(holder.textContent).toContain("连接或历史记录已变化");
    expect(task.journal.entries).toEqual(before);
    expect(previous.journal.entries).toEqual(old);
    expectLocalHistoryOnly();
  },
);

it("英文清理确认保留保护记录，连接重绘不影响相同清理范围", async () => {
  task.journal.start("sample", "unknown", true).state = "review";
  task.journal.start("sample", "done", true).state = "success";
  await i18n.changeLanguage("en");
  await act(async () => task.openPane("history"));
  await act(async () => holder.querySelector<HTMLButtonElement>('aside button[aria-label="Clear query history"]')!.click());
  task.target!.session = { ...task.target!.session! };
  await act(async () => render());
  expect(dialog()?.textContent).toContain("across all databases on this connection");
  expect(dialog()?.textContent).toContain("including records hidden by the current filters");
  await respondToCleanup("Clear history");
  expect(task.journal.entries.map(e => e.state)).toEqual(["review"]);
  expectLocalHistoryOnly();
});

async function filterPreview(value: string) {
  const input = holder.querySelector<HTMLInputElement>('input[aria-label="筛选当前结果"]')!;
  const start = vi.mocked(invoke).mock.calls.length;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(databaseApi.chatQueryStart).not.toHaveBeenCalled();
  expect(vi.mocked(invoke).mock.calls.slice(start).filter(([name]) => name !== "extreme_workspace_sync")).toEqual([]);
  expect(writeText).not.toHaveBeenCalled();
}

it("截断预览只统计返回的数据行，筛选无匹配后仍能查看单元格并按原格式复制", async () => {
  const columns = ["id", "value"];
  const rows = [[1, "Alpha"], [2, "Beta"], [3, null]];
  const payload = JSON.stringify({ results: [{ columns }, ...rows, { affected: 0 }], elapsed_ms: 8, truncated: true });
  task.query.result = payload;
  await act(async () => render());
  const pane = holder.querySelector("aside")!;
  expect(pane.textContent).toContain("3 行 · 8 ms · 结果已截断");
  await filterPreview("absent");
  expect(pane.textContent).toContain("当前已返回的 3 行中匹配 0 行");
  expect(pane.textContent).toContain("仅在当前预览中筛选，不会查询其余数据。");
  expect(pane.textContent).not.toContain("本次返回 0 行");
  expect(pane.querySelectorAll("tbody tr")).toHaveLength(0);
  await filterPreview(" BETA ");
  expect(pane.textContent).toContain("当前已返回的 3 行中匹配 1 行 · 8 ms · 结果已截断");
  expect(pane.querySelectorAll("tbody tr")).toHaveLength(1);
  await act(async () => pane.querySelector<HTMLElement>("tbody td:nth-child(2)")!.click());
  expect(pane.querySelector("pre")?.textContent).toBe("Beta");
  vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
  vi.mocked(writeText).mockResolvedValue(undefined);
  await click("aside button", "复制 JSON");
  expect(vi.mocked(writeText).mock.calls).toEqual([[JSON.stringify({ columns, rows: [rows[1]] }, null, 2)]]);
  expect(task.query.result).toBe(payload);
});

it("普通表保留行数和耗时，真实返回零行与本地筛选零匹配分开显示", async () => {
  const show = async (rows: number[][]) => {
    const payload = JSON.stringify({ results: [{ columns: ["id"] }, ...rows], elapsed_ms: 0 });
    await act(async () => root.render(<QueryResult result={payload} tools/>));
  };
  await show([[1], [2]]);
  expect(holder.textContent).toContain("2 行 · 0 ms");
  await filterPreview("3");
  expect(holder.textContent).toContain("当前已返回的 2 行中匹配 0 行");
  expect(holder.textContent).not.toMatch(/截断|预览/);
  await filterPreview("   ");
  expect(holder.textContent).toContain("2 行 · 0 ms");
  expect(holder.textContent).not.toContain("匹配");
  await show([]);
  await filterPreview("3");
  expect(holder.textContent).toContain("本次返回 0 行 · 0 ms");
  expect(holder.textContent).not.toMatch(/匹配 0 行|截断|预览/);
});

it("Redis 未完成扫描仅在本页匹配，详情仍指向原键，英文提示随游标结束消失", async () => {
  const onKey = vi.fn();
  const show = async (cursor: number) => {
    const keys = ["first", "second"].map(key => ({ key, kind: "string", ttl_ms: -1 }));
    const payload = JSON.stringify({ keys, cursor, dbsize: 999 });
    await act(async () => root.render(<QueryResult result={payload} tools onKey={onKey}/>));
  };
  await show(42);
  await filterPreview("second");
  expect(onKey).not.toHaveBeenCalled();
  expect(holder.textContent).toContain("当前已返回的 2 行中匹配 1 行");
  expect(holder.textContent).not.toContain("999");
  await click("tbody button", "详情");
  expect(onKey.mock.calls).toEqual([["second"]]);
  await act(async () => { await i18n.changeLanguage("en"); });
  expect(holder.textContent).toContain("Matched 1 of 2 rows returned");
  expect(holder.textContent).toContain("Only this preview is filtered. No additional data is queried.");
  await show(0);
  expect(holder.textContent).not.toMatch(/preview|truncated/i);
  expect(holder.textContent).toContain("Matched 1 of 2 rows returned");
});

const tabbableCells = () => Array.from(holder.querySelectorAll<HTMLTableCellElement>("tbody td"))
  .filter(cell => cell.tabIndex === 0);
async function pressKey(key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  await act(async () => { document.activeElement!.dispatchEvent(event); });
  return event.defaultPrevented;
}

it("结果表只占一个单元格 Tab 停靠点，四向移动、打开长文本、Esc 还焦，不触发查询或复制", async () => {
  const long = "long value ".repeat(64);
  task.query.result = JSON.stringify({ results: [{ columns: ["id", "note"] }, [1, null], [2, long]] });
  await act(async () => render());
  const cells = holder.querySelectorAll<HTMLTableCellElement>("aside tbody td");
  expect(tabbableCells()).toEqual([cells[0]]);
  await act(async () => cells[0].focus());
  expect(await pressKey("Tab")).toBe(false);
  for (const [key, index] of [
    ["ArrowUp", 0], ["ArrowRight", 1], ["ArrowDown", 3], ["ArrowRight", 3],
    ["ArrowLeft", 2], ["ArrowUp", 0], ["ArrowDown", 2], ["ArrowRight", 3],
  ] as const) {
    expect(await pressKey(key)).toBe(true);
    expect(document.activeElement).toBe(cells[index]);
    expect(tabbableCells()).toEqual([cells[index]]);
  }
  expect(holder.querySelector("aside pre")).toBeNull();
  expect(await pressKey("Enter")).toBe(true);
  expect(holder.querySelector("aside pre")?.textContent).toBe(long);
  expect(document.activeElement).toBe(holder.querySelector("aside pre"));
  expect(await pressKey("Escape")).toBe(true);
  expect(document.activeElement).toBe(cells[3]);
  expect(holder.querySelector("aside pre")).toBeNull();
  await pressKey("ArrowUp");
  expect(await pressKey(" ")).toBe(true);
  expect(holder.querySelector("aside pre")?.textContent).toBe("NULL");
  await click("aside button", "收起");
  expect(document.activeElement).toBe(cells[1]);
  expect(writeText).not.toHaveBeenCalled();
  expectLocalHistoryOnly();
});

it("鼠标与键盘共用当前格，筛选不抢焦点，切换结果不会复活旧预览", async () => {
  const show = async (name: string) => {
    const payload = JSON.stringify({ results: [{ columns: ["id", "note"] }, [1, "first"], [2, name]] });
    await act(async () => root.render(<QueryResult result={payload} tools/>));
  };
  await show("second");
  const last = holder.querySelectorAll<HTMLTableCellElement>("td")[3];
  await act(async () => last.click());
  expect(holder.querySelector("pre")?.textContent).toBe("second");
  expect(tabbableCells()).toEqual([last]);
  const input = holder.querySelector("input")!;
  input.focus();
  expect(await pressKey("ArrowRight")).toBe(false);
  expect(await pressKey("Escape")).toBe(false);
  await filterPreview("second");
  expect(document.activeElement).toBe(input);
  expect(holder.querySelector("pre")).toBeNull();
  expect(tabbableCells().map(cell => cell.textContent)).toEqual(["2"]);
  await act(async () => tabbableCells()[0].focus());
  await pressKey("ArrowRight");
  await pressKey("Enter");
  expect(holder.querySelector("pre")?.textContent).toBe("second");
  await show("second-replaced");
  expect(holder.querySelector("pre")).toBeNull();
  await show("second");
  expect(holder.querySelector("pre")).toBeNull();
  expect(tabbableCells().map(cell => cell.textContent)).toEqual(["2"]);
  await filterPreview("absent");
  expect(tabbableCells()).toHaveLength(0);
  expect(writeText).not.toHaveBeenCalled();
  expectLocalHistoryOnly();
});

it("Redis 详情与复制按钮保留原按键，只有显式操作才调用对应入口", async () => {
  const onKey = vi.fn();
  const payload = JSON.stringify({ keys: [{ key: "sample", kind: "string", ttl_ms: -1 }], cursor: 0 });
  await act(async () => root.render(<QueryResult result={payload} tools onKey={onKey}/>));
  const detail = holder.querySelector<HTMLButtonElement>("td button")!;
  await act(async () => detail.focus());
  for (const key of ["Enter", " ", "ArrowRight"]) expect(await pressKey(key)).toBe(false);
  expect(document.activeElement).toBe(detail);
  expect(holder.querySelector("pre")).toBeNull();
  await click("td button", "详情");
  expect(onKey.mock.calls).toEqual([["sample"]]);
  const first = holder.querySelector("td")!;
  await act(async () => first.focus());
  await pressKey("Enter");
  expect(holder.querySelector("pre")?.textContent).toBe("sample");
  const copy = Array.from(holder.querySelectorAll("button")).find(b => b.textContent === "复制")!;
  copy.focus();
  expect(await pressKey("Enter")).toBe(false);
  expect(writeText).not.toHaveBeenCalled();
  vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
  vi.mocked(writeText).mockResolvedValue(undefined);
  await click("button", "复制");
  expect(vi.mocked(writeText).mock.calls).toEqual([["sample"]]);
  await pressKey("Escape");
  expect(document.activeElement).toBe(first);
  expect(onKey).toHaveBeenCalledOnce();
  expectLocalHistoryOnly();
  await act(async () => root.render(<QueryResult result={payload}/>));
  expect(tabbableCells()).toHaveLength(0);
});

async function openSqlMonitor() {
  task.query.text = sql;
  task.pane = "monitor";
  await act(async () => task.setGrant("listen", true));
}

it("SQL 监听等待首个样本，成功后才标明时间，手动停止后结果仍可查看", async () => {
  vi.useFakeTimers();
  try {
    const calls = mockQueryBridge("completed");
    let release!: () => void;
    vi.spyOn(databaseApi, "chatQueryKind").mockImplementationOnce(() => new Promise(resolve => {
      release = () => resolve("read");
    }));
    await openSqlMonitor();
    await click("aside button", "开始监听");
    expect(holder.textContent).toContain("等待首个样本");
    expect(holder.textContent).not.toContain("最近成功样本");
    expect(holder.querySelector("aside .text-success")).toBeNull();
    await act(async () => { release(); await vi.advanceTimersByTimeAsync(0); });
    expect(holder.textContent).toContain("最近成功样本");
    expect(task.sampleCount).toBe(1);
    expect(holder.querySelectorAll("aside tbody tr")).toHaveLength(27);
    const last = task.lastSampleResult;
    await click("aside button", "停止监听");
    expect(holder.textContent).toContain("已手动停止");
    expect(holder.textContent).toContain("停止前的成功样本");
    expect(holder.textContent).not.toContain("最近成功样本");
    expect(task.lastSampleResult).toBe(last);
    expect(holder.querySelectorAll("aside tbody tr")).toHaveLength(27);
    await act(async () => { await i18n.changeLanguage("en"); await vi.advanceTimersByTimeAsync(30_000); });
    expect(holder.textContent).toContain("Stopped manually");
    expect(calls("db_chat_query_start")).toHaveLength(1);
  } finally {
    vi.useRealTimers();
  }
});

it.each(["失败", "断线"] as const)("第二次采样%s后停止，旧样本保留且不冒充新连接的采集", async mode => {
  vi.useFakeTimers();
  try {
    const calls = mockQueryBridge("completed");
    await openSqlMonitor();
    await act(async () => task.listen());
    const first = task.lastSampleResult;
    const old = task.target!;
    if (mode === "失败") {
      vi.spyOn(databaseApi, "queryNext").mockResolvedValueOnce({
        state: "failed", query_id: "run-2", generation: 1, in_flight: 0, in_flight_bytes: 0, batch: null,
      });
    } else {
      vi.spyOn(databaseApi, "sessionInfo").mockResolvedValueOnce({ ...old.session!, state: "lost" });
    }
    await act(async () => { await vi.advanceTimersByTimeAsync(10_000); });
    expect(task.listening).toBe(false);
    expect(holder.textContent).toContain(mode === "失败" ? "采样失败，监听已停止" : "连接变化，监听已停止");
    expect(holder.textContent).toContain("停止前的成功样本");
    expect(task.sampleCount).toBe(1);
    expect(task.lastSampleResult).toBe(first);
    expect(holder.querySelector("aside tbody td")?.textContent).toBe("1");
    task.target = { profile: old.profile, session: { ...old.session!, session_id: "replacement" } };
    await act(async () => render());
    expect(holder.textContent).toContain("上次连接的监听记录");
    expect(holder.textContent).not.toMatch(/采样失败，监听已停止|连接变化，监听已停止|最近成功样本/);
    expect(holder.querySelector("aside tbody td")?.textContent).toBe("1");
    await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
    expect(calls("db_chat_query_start")).toHaveLength(2);
    expect(calls("db_chat_connect")).toHaveLength(0);
  } finally {
    vi.useRealTimers();
  }
});

it("主动停止后迟到的完成批次不会变成首个成功样本", async () => {
  vi.useFakeTimers();
  try {
    const calls = mockQueryBridge("completed");
    let finish!: () => void;
    vi.spyOn(databaseApi, "queryNext").mockImplementationOnce(() => new Promise(resolve => {
      finish = () => resolve({ state: "completed", query_id: "run-1", batch: null, generation: 1,
        in_flight: 0, in_flight_bytes: 0 });
    }));
    await openSqlMonitor();
    await click("aside button", "开始监听");
    await click("aside button", "停止监听");
    await act(async () => { finish(); await vi.advanceTimersByTimeAsync(30_000); });
    expect(holder.textContent).toContain("已手动停止");
    expect(holder.textContent).not.toContain("成功样本");
    expect(task.sampleCount).toBe(0);
    expect(task.lastSample).toBeUndefined();
    expect(task.lastSampleResult).toBe("");
    expect(calls("db_chat_query_start")).toHaveLength(1);
  } finally {
    vi.useRealTimers();
  }
});

it("采样结果未知保留核对提示，不标成失败或重试", async () => {
  vi.useFakeTimers();
  try {
    const calls = mockQueryBridge("outcome_unknown");
    await openSqlMonitor();
    await act(async () => task.listen());
    expect(holder.textContent).toContain("采样结果未知，监听已停止");
    expect(holder.textContent).not.toMatch(/采样失败|已手动停止|成功样本/);
    expect(task.review).toContain("结果未知");
    expect(task.sampleCount).toBe(0);
    await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
    expect(calls("db_chat_query_start")).toHaveLength(1);
  } finally {
    vi.useRealTimers();
  }
});

it("清空样本后等待下一次，撤销权限自动停止不冒充手动操作", async () => {
  vi.useFakeTimers();
  try {
    const calls = mockQueryBridge("completed");
    await openSqlMonitor();
    await act(async () => task.listen());
    await click("aside button", "清空记录");
    expect(holder.textContent).toContain("等待下次采样");
    expect(holder.textContent).not.toMatch(/首个样本|最近成功样本/);
    await act(async () => task.setGrant("listen", false));
    expect(holder.textContent).toContain("已停止");
    expect(holder.textContent).not.toMatch(/已手动停止|采样失败/);
    await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
    expect(calls("db_chat_query_start")).toHaveLength(1);
  } finally {
    vi.useRealTimers();
  }
});
