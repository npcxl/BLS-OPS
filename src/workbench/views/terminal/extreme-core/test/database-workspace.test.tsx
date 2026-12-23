import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { databaseApi, opsApi } from "@/api/ops-api";
import type { DatabaseProfile, DbSessionInfo } from "@/api/types/database";
import { useExtremeStore } from "@/stores/extreme-store";
import { i18n } from "@/i18n";
import * as platform from "@/lib/platform";
import { ExtremeCoreView } from "../ExtremeCoreView";
import { readWorkspaces, writeWorkspaces } from "../workspace-history";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => false, invoke: vi.fn(async () => null), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ scaleFactor: async () => 1, onResized: async () => () => {} }),
}));
vi.mock("@/components/backgrounds/galaxy", () => ({ default: () => null }));
vi.mock("@/components/backgrounds/aero-shards", () => ({ default: () => null }));

it("数据库按连接名进入任务列表，切换服务器和新建同库对话时隔离历史、草稿和审批", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const state = useExtremeStore.getState;
  const before = state();
  const lang = i18n.language;
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const db = { id: "db-1", name: "订单库", engine: "sqlite", engine_options: { path: "private.db" } } as DatabaseProfile;
  vi.spyOn(databaseApi, "getProfile").mockResolvedValue(db);
  vi.spyOn(databaseApi, "chatConnect").mockImplementation(async profile_id =>
    ({ profile_id, session_id: crypto.randomUUID() } as DbSessionInfo));
  vi.spyOn(databaseApi, "disconnect").mockResolvedValue();
  vi.spyOn(databaseApi, "databases").mockResolvedValue([]);
  vi.spyOn(databaseApi, "chatQueryKind").mockResolvedValue("read");
  const query = vi.spyOn(databaseApi, "chatQueryStart");
  let reply!: (value: { content: string; model: string }) => void;
  const ai = vi.spyOn(opsApi, "aiChatStream").mockImplementationOnce(() => new Promise(done => { reply = done; }))
    .mockResolvedValueOnce({ content: '{"tool":"sql","sql":"SELECT 1"}', model: "test" });
  const click = async (selector: string) => {
    const node = holder.querySelector<HTMLButtonElement>(selector);
    expect(node, selector).toBeTruthy();
    await act(async () => node!.click());
  };
  const input = () => holder.querySelector<HTMLTextAreaElement>('textarea[placeholder="描述数据库运维需求…"]')!;
  const type = async (text: string, send = false) => {
    const node = input();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(node, text);
      node.dispatchEvent(new Event("input", { bubbles: true }));
    });
    if (send) await act(async () => {
      node.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
  };
  try {
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.setState({ workspaces: [], workspaceId: null, railCollapsed: false });
    state().enter("srv-1", "ali", "ssh-1");
    state().ensureWorkspace();
    state().pushMessage({ id: "ssh-msg", role: "user", text: "查看服务" });
    state().setPaneView("hidden");
    state().addDatabaseWorkspace(db.id, db.name);
    const first = state().workspaceId;
    await act(async () => root.render(<ExtremeCoreView />));
    expect(holder.querySelector('[aria-label="在此数据库新建任务"]')?.parentElement?.textContent).toContain(db.name);
    expect(holder.querySelector("[data-extreme-composer] textarea")).toBe(input());
    await type("创建 HTML 测试自动化发布", true);
    expect(ai).not.toHaveBeenCalled();
    expect(query).not.toHaveBeenCalled();
    expect(state().draft).toBe("创建 HTML 测试自动化发布");
    expect(state().notice).toContain("请切换到目标服务器对话");
    await type("");
    const intro = holder.querySelector(".extreme-core-intro")!;
    expect(intro.textContent).toContain("订单库");
    expect(intro.querySelector("h1")?.textContent).toContain("下一步，交给超能。");
    expect(intro.querySelector("[data-db-engine]")).toBeTruthy();
    expect(Array.from(intro.querySelectorAll("button")).some(b => b.textContent?.includes("打开查询工作区（可选）"))).toBe(true);
    expect(holder.querySelector('aside[aria-label="查询工作区"]')).toBeNull();
    expect(holder.querySelector('[data-testid="rail-pane-terminal"]')).toBeNull();
    for (const tab of ["query", "objects", "history", "monitor", "connection"]) {
      expect(holder.querySelector('[data-testid="rail-pane-' + tab + '"]')?.getAttribute("aria-pressed")).toBe("false");
    }
    expect(holder.querySelector('.extreme-core-composer-meta [data-testid="sidebar-task-tools"]')).toBeNull();
    const tools = holder.querySelector<HTMLButtonElement>('[data-testid="sidebar-task-tools"]')!;
    await act(async () => tools.click());
    const dialog = document.body.querySelector('[role="dialog"]')!;
    expect(dialog.textContent).toContain("运维诊断");
    await act(async () => Array.from(dialog.querySelectorAll("button")).find(b => b.textContent === "查询历史")!.click());
    expect(holder.querySelector('[data-testid="rail-pane-history"]')?.getAttribute("aria-pressed")).toBe("true");
    await click('[data-testid="rail-pane-history"]');
    await click('.extreme-core-intro [aria-expanded="false"]');
    expect(holder.querySelector('aside[aria-label="查询工作区"]')?.textContent).toContain("订单库");
    expect(holder.querySelector('[data-testid="rail-pane-query"]')?.getAttribute("aria-pressed")).toBe("true");
    await click('[data-testid="rail-pane-history"]');
    expect(holder.querySelector('[data-testid="rail-pane-history"]')?.getAttribute("aria-pressed")).toBe("true");
    await click('[data-testid="rail-pane-history"]');
    expect(state().paneView).toBe("hidden");
    expect(query).not.toHaveBeenCalled();
    expect(holder.querySelector('[data-db-engine="sqlite"][aria-expanded] svg')).toBeTruthy();
    await click('[data-db-engine="sqlite"][aria-label*="查看连接信息"]');
    expect(holder.querySelector('aside[aria-label="查询工作区"]')?.textContent).toContain("运维诊断");
    await click('[aria-label="数据库权限"]');
    expect(document.body.querySelector('[role="dialog"]')?.textContent).toContain("监听");
    await act(async () => Array.from(document.body.querySelectorAll("button")).find(b => b.textContent === "完成")!.click());
    await type("列出表", true);
    await act(async () => { await new Promise(done => setTimeout(done, 300)); });
    expect(holder.querySelector('[data-testid="extreme-thinking"]')?.textContent).toContain("正在思考");
    const meter = () => holder.querySelector('[aria-label="上下文用量"]')?.textContent;
    expect(meter()).toContain("%");
    await act(async () => reply({ content: "已收到", model: "test" }));
    expect(holder.querySelector('[data-testid="extreme-thinking"]')).toBeNull();
    await type("草稿");
    const original = '[role="option"][aria-label*="列出表 · 订单库"]';
    await click('[role="option"][aria-label*="查看服务 · ali"]');
    expect(state().sessionId).toBe("ssh-1");
    expect(holder.querySelector('[data-testid="rail-pane-terminal"]')).toBeTruthy();
    expect(holder.querySelector('[data-testid="rail-pane-query"]')).toBeNull();
    await click(original);
    expect(state().sessionId).toBeNull();
    expect(input().value).toBe("草稿");
    expect(holder.textContent).toContain("已收到");
    const scroller = holder.querySelector<HTMLElement>(".extreme-core-chat")!;
    Object.defineProperties(scroller, {
      scrollHeight: { get: () => 2000 }, clientHeight: { get: () => 500 },
    });
    await act(async () => {
      scroller.dispatchEvent(new WheelEvent("wheel", { deltaY: -100, bubbles: true }));
      scroller.scrollTop = 100;
      scroller.dispatchEvent(new Event("scroll"));
    });
    await type("查询", true);
    await act(async () => { await new Promise(done => setTimeout(done, 80)); });
    expect(scroller.scrollTop).toBe(1500);
    expect(holder.textContent).toContain("确认只读查询");
    expect(holder.querySelector('[data-testid="agent-approval"] .language-sql')?.textContent).toBe("SELECT 1");
    expect(holder.querySelector('[data-testid="agent-approval"] .tok-keyword')?.textContent).toBe("SELECT");
    expect(holder.textContent).not.toContain("在右侧终端查看");
    expect(holder.textContent).not.toContain("可能修改或删除数据");
    expect(holder.textContent).not.toContain("将更改数据库");
    expect(ai.mock.calls[1][0]).toContainEqual({ role: "assistant", content: "已收到" });
    await click('[aria-label="在此数据库新建任务"]');
    expect(state().workspaceId).not.toBe(first);
    expect(holder.querySelector('aside[aria-label="查询工作区"]')).toBeNull();
    expect(holder.querySelector(".extreme-core-intro")).toBeTruthy();
    expect(state().messages).toEqual([]);
    expect(meter()).toBe("");
    expect(holder.querySelectorAll('[aria-label="在此数据库新建任务"]')).toHaveLength(1);
    await click(original);
    expect(meter()).toContain("%");
    expect(state().paneView).toBe("split");
    const reject = Array.from(holder.querySelectorAll("button")).find(b => b.textContent === "拒绝执行");
    await act(async () => reject!.click());
    expect(query).not.toHaveBeenCalled();
    expect(writeWorkspaces(state().workspaces)).toBeNull();
    const restored = readWorkspaces().filter(e => e.databaseProfileId === db.id);
    expect(restored).toHaveLength(2);
    expect(restored.find(e => e.id === first)?.messages[0].text).toBe("列出表");
    expect(restored.every(e => !e.serverId && !e.sessionId)).toBe(true);
    vi.spyOn(databaseApi, "invalidateMetadata").mockResolvedValue({} as Awaited<ReturnType<typeof databaseApi.invalidateMetadata>>);
    vi.mocked(databaseApi.databases).mockResolvedValue([{ name: "main", charset: null, collation: null, system: false }]);
    const tables = vi.spyOn(databaseApi, "tables").mockResolvedValue(Array.from({ length: 8 }, (_, i) => ({
      name: i === 0 ? 'order"items' : "table_" + i, kind: "table" as const, estimated_rows: i, engine: "sqlite", comment: "",
    })));
    const detail = vi.spyOn(databaseApi, "tableDetail").mockResolvedValue({
      database: "main", table: 'order"items', columns: [{ name: "order_id", data_type: "INTEGER", primary_key: true }],
      indexes: [{ name: "idx_orders", columns: [{ name: "order_id" }], unique: true }],
    } as Awaited<ReturnType<typeof databaseApi.tableDetail>>);
    ai.mockResolvedValueOnce({ content: '{"tool":"databases"}', model: "test" })
      .mockImplementationOnce(() => new Promise(done => { reply = done; }));
    await type("列出数据库", true);
    await act(async () => { await new Promise(done => setTimeout(done, 320)); });
    expect(holder.querySelector('[data-kind="databases"]')).toBeTruthy();
    expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toContain("正在思考");
    await act(async () => reply({ content: "已列出数据库。", model: "test" }));
    expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    const last = state().messages[state().messages.length - 1];
    expect(last.parts?.map(p => p.kind)).toEqual(["step", "tool-batch-end", "database-card", "text"]);
    expect(last.text).toBe("已列出数据库。");
    const card = (kind: string) => holder.querySelector<HTMLElement>(`[data-testid="database-list-card"][data-kind="${kind}"]`)!;
    const press = async (kind: string, text: string) => {
      const button = Array.from(card(kind).querySelectorAll("button")).find(b => b.textContent?.includes(text));
      expect(button, text).toBeTruthy();
      await act(async () => button!.click());
    };
    await press("databases", "查看表");
    expect(tables).toHaveBeenCalledWith(db.id, "main");
    expect(card("tables").querySelectorAll('[role="listitem"]')).toHaveLength(6);
    await press("tables", "展开全部");
    expect(card("tables").querySelectorAll('[role="listitem"]')).toHaveLength(8);
    await press("tables", "详情");
    expect(detail).toHaveBeenCalledWith(db.id, "main", 'order"items');
    expect(card("schema").textContent).toContain("idx_orders");
    expect(holder.querySelector('aside [data-kind="schema"]')).toBeTruthy();
    expect(holder.querySelector('aside[aria-label="查询工作区"]')?.textContent).toContain("order_id");
    await press("schema", "新建查询");
    expect(holder.querySelector<HTMLTextAreaElement>('textarea[aria-label="查询语句"]')?.value)
      .toBe('SELECT * FROM "main"."order""items" LIMIT 50');
    const pane = holder.querySelector('aside[aria-label="查询工作区"]')!;
    const choosePane = async (name: string) => {
      const tab = Array.from(pane.querySelectorAll<HTMLElement>('[role="tab"]')).find(node => node.textContent?.includes(name));
      expect(tab, name).toBeTruthy();
      await act(async () => tab!.click());
    };
    const paneAction = async (label: string) => {
      const button = Array.from(pane.querySelectorAll("button")).find(node => node.textContent?.includes(label));
      expect(button, label).toBeTruthy();
      await act(async () => button!.click());
    };
    await paneAction("执行计划");
    expect(pane.querySelector<HTMLTextAreaElement>("textarea")?.value).toContain("EXPLAIN QUERY PLAN");
    await choosePane("历史");
    expect(pane.textContent).toContain("未执行");
    await paneAction("打开草稿");
    expect(pane.querySelector<HTMLTextAreaElement>("textarea")?.value).toBe("SELECT 1");
    await choosePane("监听");
    expect(pane.textContent).toContain("只读查询监听");
    await choosePane("连接");
    await paneAction("对象统计");
    expect(pane.querySelector<HTMLTextAreaElement>("textarea")?.value).toContain("sqlite_schema");
    await choosePane("对象");
    expect(pane.textContent).toContain("order_id");
    await act(async () => pane.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
    await paneAction("生成查询");
    expect(pane.querySelector<HTMLTextAreaElement>("textarea")?.value).toBe('SELECT "order_id" FROM "main"."order""items" LIMIT 50');
    expect(query).not.toHaveBeenCalled();
    const calls = vi.mocked(databaseApi.getProfile).mock.calls.length;
    ai.mockResolvedValueOnce({ content: '{"tool":"databases"}', model: "test" });
    await paneAction("优化建议");
    await type("分析这条查询", true);
    expect(holder.textContent).toContain("仅分析，本轮未调用数据库工具。");
    expect(databaseApi.getProfile).toHaveBeenCalledTimes(calls);
    expect(query).not.toHaveBeenCalled();

    query.mockResolvedValue({ query_id: "local" } as Awaited<ReturnType<typeof databaseApi.chatQueryStart>>);
    vi.spyOn(databaseApi, "queryRelease").mockResolvedValue();
    const replyBatch = { state: "completed" as const, query_id: "local", generation: 1, in_flight: 0, in_flight_bytes: 0 };
    vi.spyOn(databaseApi, "queryNext").mockResolvedValueOnce({ ...replyBatch, batch: {
      kind: "result_set", columns: [{ name: "example" }], result_set_id: "r", index: 0, statement: "",
    } } as Awaited<ReturnType<typeof databaseApi.queryNext>>).mockResolvedValueOnce({ ...replyBatch, batch: {
      kind: "rows", result_set_id: "r", sequence: 0, bytes: 4, rows: [[{ kind: "int", value: "7132", unsigned: false }]],
    } }).mockResolvedValue({ ...replyBatch, batch: null });
    vi.spyOn(databaseApi, "sessionInfo").mockRejectedValue(new Error("IPC"));
    await paneAction("执行查询");
    expect(pane.textContent).toContain("无法确认数据库会话");
    expect(pane.querySelector("td")?.textContent).toBe("7132");
    // Old assistant replies must also render safely with no live profile.
    const leaked = '<｜｜DSML｜｜calls><｜｜DSML｜｜invoke name="tool">sql';
    await act(async () => state().pushMessage({ id: "old-call", role: "assistant", text: leaked }));
    expect(holder.textContent).not.toContain("DSML");
    expect(holder.textContent).toContain("这一步未执行");
    expect(query).toHaveBeenCalledOnce();
    await choosePane("历史");
    expect(pane.textContent).toContain("已完成");
    await choosePane("查询");
    expect(pane.querySelector<HTMLTextAreaElement>("textarea")?.value).toContain("order_id");
    await paneAction("连接");
    expect(query).toHaveBeenCalledOnce();
    expect(pane.querySelector("td")?.textContent).toBe("7132");
    await act(async () => state().removeWorkspace(first!));
    expect(state().workspaceId).toBe(restored.find(e => e.id !== first)?.id);
    expect(state().messages).toEqual([]);
    expect(state().sessionId).toBeNull();

    // The glyph comes from the actual engine, never the connection name.
    const mysql = { ...db, id: "db-brand", name: "业务库", engine: "mysql" as const };
    vi.mocked(databaseApi.getProfile).mockResolvedValue(mysql);
    await act(async () => { state().addDatabaseWorkspace(mysql.id, mysql.name); });
    const icon = holder.querySelector<HTMLElement>('[data-db-engine="mysql"][aria-label*="查看连接信息"]')!;
    expect(icon.querySelector("svg")).toBeTruthy();
    expect(icon.getAttribute("aria-label")).toContain("MySQL");
    expect(holder.querySelector('[data-db-engine="mysql"][aria-expanded]')?.textContent).toContain("业务库");
    await act(async () => icon.click());
    expect(holder.querySelector('aside[aria-label="查询工作区"]')?.textContent).toContain("慢查询计数");
    const count = vi.mocked(databaseApi.chatConnect).mock.calls.length;
    await act(async () => state().exit());
    await act(async () => useExtremeStore.setState({ active: true }));
    expect(databaseApi.chatConnect).toHaveBeenCalledTimes(count);
    expect(holder.querySelector('[data-db-engine="mysql"][aria-expanded] svg')).toBeTruthy();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before, true);
    await i18n.changeLanguage(lang);
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  }
});

it.each(["mac", "win"])("%s 服务器和数据库对话都只显示一个任务工具入口", async os => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(platform, "isMacOS").mockReturnValue(os === "mac");
  const state = useExtremeStore.getState;
  const before = state();
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const db = { id: "tools-db", name: "tools", engine: "sqlite", engine_options: { path: "tools.db" } } as DatabaseProfile;
  vi.spyOn(databaseApi, "getProfile").mockResolvedValue(db);
  vi.spyOn(databaseApi, "chatConnect").mockResolvedValue({ profile_id: db.id, session_id: "tools" } as DbSessionInfo);
  vi.spyOn(databaseApi, "disconnect").mockResolvedValue();
  vi.spyOn(databaseApi, "databases").mockResolvedValue([]);
  const checkPosition = () => {
    const buttons = holder.querySelectorAll<HTMLButtonElement>('[data-testid="sidebar-task-tools"]');
    expect(buttons).toHaveLength(1);
    if (os === "mac") expect(holder.querySelector("[data-prompt-effort]")?.nextElementSibling).toBe(buttons[0]);
    else expect(buttons[0].closest("[data-extreme-composer]")).toBeNull();
    return buttons[0];
  };
  try {
    useExtremeStore.setState({ workspaces: [], workspaceId: null });
    state().enter("tools-server", "tools", "tools-ssh");
    state().ensureWorkspace();
    await act(async () => root.render(<ExtremeCoreView />));
    checkPosition();
    await act(async () => state().pushMessage({ id: "tools-msg", role: "user", text: "logs" }));
    checkPosition();
    await act(async () => { state().addDatabaseWorkspace(db.id, db.name); });
    checkPosition();
    await act(async () => state().pushMessage({ id: "tools-query", role: "user", text: "tables" }));
    const button = checkPosition();
    await act(async () => button.click());
    expect(document.body.querySelector('[role="dialog"]')).toBeTruthy();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before, true);
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  }
});
