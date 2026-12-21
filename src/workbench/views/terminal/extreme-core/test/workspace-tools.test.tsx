import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { databaseApi, opsApi } from "@/api/ops-api";
import type { DatabaseProfile, DbSessionInfo, EngineDescriptor } from "@/api/types/database";
import type { DockerSnapshot } from "@/api/types/containers";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useDatabaseStore } from "@/stores/database-store";
import { setInspectionMode } from "@/stores/inspection-store";
import { setEngineCatalog } from "../../../database/db-engines";
import { WorkspaceSideChat, useSideChatMemory } from "../WorkspaceSideChat";
import { WorkspaceDocker } from "../WorkspaceDocker";
import { WorkspaceSql, useSqlLauncher } from "../WorkspaceSql";
import { useDatabaseConversations } from "../database-conversation";

const stream = vi.hoisted(() => ({ emit: (_taskId: string, _delta: string) => {} }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_event: string, receive: (event: { payload: { taskId: string; delta: string } }) => void) => {
    stream.emit = (taskId, delta) => receive({ payload: { taskId, delta } });
    return () => {};
  },
}));
let root: Root;
let host: HTMLDivElement;
const state = useExtremeStore.getState;
const previous = state();
const previousDb = useDatabaseStore.getState();
const permissions = useExtremePermissionsStore.getState();
const render = async (node: ReactNode) => act(async () => { root.render(node); });
const button = (name: string, parent: ParentNode = document) =>
  Array.from(parent.querySelectorAll("button")).find(b => b.textContent?.trim() === name || b.getAttribute("aria-label") === name)!;
async function click(name: string, parent?: ParentNode) {
  const item = button(name, parent);
  expect(item, name).toBeTruthy();
  await act(async () => item.click());
}

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.setState({
    active: true, workspaceId: "A", sessionId: "session-A", server: "host-A", serverId: "server-A",
    messages: [{ role: "user", id: "main", text: "DO NOT FORWARD" }],
    paneView: "split", paneTab: "sidechat", paneLists: { A: ["sidechat"], B: ["sidechat"] },
  });
  useExtremePermissionsStore.setState({ defaultMode: "ask", byWorkspace: {}, byServer: {} });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  setInspectionMode(false);
  useExtremeStore.setState(previous, true);
  useExtremePermissionsStore.setState(permissions, true);
  useDatabaseStore.setState(previousDb, true);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
});

async function typeDraft(text: string) {
  const input = host.querySelector("textarea")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function Chat() {
  const owner = useExtremeStore(s => s.workspaceId)!;
  const memory = useSideChatMemory();
  return <WorkspaceSideChat key={owner} owner={owner} memory={memory} visible
    selection={() => ({ providerId: "provider", model: "mock", effort: "auto", contextBudget: null })}/>;
}

it("侧边只发送自己的内容，切换会话隔离记录，停止后丢弃迟到回复", async () => {
  let finish!: (reply: { content: string; model: string }) => void;
  const request = vi.spyOn(opsApi, "aiChatStream").mockResolvedValueOnce({ content: "side answer", model: "mock" })
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const cancel = vi.spyOn(opsApi, "aiChatCancel").mockResolvedValue(true);
  const agent = vi.spyOn(opsApi, "aiAgentRun");
  await render(<Chat/>);
  expect(request).not.toHaveBeenCalled();
  const send = async (text: string) => {
    await typeDraft(text);
    await click("发送侧边消息");
  };
  await send("hello");
  expect(request.mock.calls[0][0]).toEqual([{ role: "user", content: "hello" }]);
  expect(host.textContent).toContain("side answer");
  act(() => useExtremeStore.setState({ workspaceId: "B" }));
  expect(host.textContent).not.toContain("side answer");
  act(() => useExtremeStore.setState({ workspaceId: "A" }));
  await send("next");
  expect(request.mock.calls[1][0]).toHaveLength(3);
  await click("停止回复");
  expect(cancel).toHaveBeenCalledWith(request.mock.calls[1][1]);
  await act(async () => finish({ content: "late", model: "mock" }));
  expect(host.textContent).not.toContain("late");
  expect(agent).not.toHaveBeenCalled();
  expect(state().messages[0].text).toBe("DO NOT FORWARD");
});

const container = { id: "abc123456789", short_id: "abc123456789", name: "demo", state: "running", image: "demo:v1", status: "Up", ports: "", created_at: "" };
const snapshot: DockerSnapshot = { available: true, containers: [container], images: [], stats: [], unavailable_reason: null };
async function docker() {
  useExtremeStore.setState({ paneTab: "docker" });
  const list = vi.spyOn(opsApi, "dockerSnapshot").mockResolvedValue(snapshot);
  const action = vi.spyOn(opsApi, "dockerContainerAction").mockResolvedValue("ok");
  await render(<WorkspaceDocker owner="A" sessionId="session-A" serverId="server-A" server="host-A"/>);
  expect(list).not.toHaveBeenCalled();
  await click("读取容器");
  return { list, action };
}

it("Docker 确认绑定当前会话和容器 ID，取消、只读和巡检不改变状态", async () => {
  const { action, list } = await docker();
  const logs = vi.spyOn(opsApi, "dockerLogs").mockResolvedValue("demo log");
  await click("日志");
  expect(logs).toHaveBeenCalledWith("session-A", container.id, 100);
  expect(host.textContent).toContain("demo log");
  await click("停止");
  await click("取消");
  expect(action).not.toHaveBeenCalled();
  act(() => setInspectionMode(true));
  expect(button("重启").disabled).toBe(true);
  act(() => { setInspectionMode(false); useExtremePermissionsStore.setState({ defaultMode: "readonly" }); });
  expect(button("停止").disabled).toBe(true);
  act(() => useExtremePermissionsStore.setState({ defaultMode: "ask" }));
  await click("重启");
  expect(action).not.toHaveBeenCalled();
  await click("重启", document.querySelector('[role="dialog"]')!);
  expect(action).toHaveBeenCalledExactlyOnceWith("session-A", "restart", container.id);
  expect(list).toHaveBeenCalledTimes(2);
});

it("原会话失效后不执行旧确认", async () => {
  const { action } = await docker();
  await click("重启");
  act(() => useExtremeStore.setState({ sessionId: "replacement" }));
  await click("重启", document.querySelector('[role="dialog"]')!);
  expect(action).not.toHaveBeenCalled();
});

function Sql() {
  const owner = useExtremeStore(s => s.workspaceId);
  const entries = useExtremeStore(s => s.workspaces);
  const { task } = useDatabaseConversations(entries, owner, true);
  const open = useSqlLauncher(task, owner);
  return entries.some(w => w.id === owner && w.databaseProfileId)
    ? <p>{task?.pane} · {task?.owner}</p> : <WorkspaceSql onOpen={open}/>;
}

it("SQL 选择器只列可用 SQL 连接，同一连接打开独立查询工作区，零执行", async () => {
  const profile = { id: "demo", name: "Demo SQL", engine: "sqlite", engine_options: { path: "synthetic.db" } } as DatabaseProfile;
  setEngineCatalog(["sqlite", "redis"].map(id => ({
    id, family: id, product: id, dialect: id === "redis" ? "none" : "sqlite", entry: { state: "listed" },
    implementation: "implemented", fields: { path: true }, requirements: {}, transport: "local_file",
  } as EngineDescriptor)));
  vi.spyOn(databaseApi, "listProfiles").mockResolvedValue([profile, { ...profile, id: "cache", name: "Demo Redis", engine: "redis" }]);
  vi.spyOn(databaseApi, "getProfile").mockResolvedValue(profile);
  vi.spyOn(databaseApi, "databases").mockResolvedValue([]);
  vi.spyOn(databaseApi, "disconnect").mockResolvedValue();
  const connect = vi.spyOn(databaseApi, "chatConnect").mockResolvedValue({ profile_id: "demo", session_id: "test", read_only: true } as DbSessionInfo);
  const execute = vi.spyOn(databaseApi, "chatQueryStart");
  useExtremeStore.setState({ paneTab: "sql:one", workspaceId: null, messages: [] });
  await render(<Sql/>);
  expect(host.textContent).not.toContain("Demo Redis");
  expect(connect).not.toHaveBeenCalled();
  const select = async () => {
    const row = Array.from(host.querySelectorAll("button")).find(b => b.textContent?.includes("Demo SQL"));
    expect(row).toBeTruthy();
    await act(async () => row!.click());
  };
  await select();
  const id = state().workspaceId;
  expect(id).toBeTruthy();
  expect(host.textContent).toContain("query");
  expect(state().paneView).toBe("split");
  await act(async () => useExtremeStore.setState({ paneTab: "sql:two", workspaceId: null }));
  await select();
  expect(state().workspaceId).not.toBe(id);
  expect(state().workspaces.filter(w => w.databaseProfileId === "demo")).toHaveLength(2);
  expect(connect).toHaveBeenCalledTimes(2);
  expect(execute).not.toHaveBeenCalled();
});

it.each(["切换会话", "停止回复", "响应失败"])("侧边中断保留两个问题且不自动重发 · %s", async mode => {
  let reject!: (reason: Error) => void;
  const send = vi.spyOn(opsApi, "aiChatStream")
    .mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }))
    .mockResolvedValue({ content: "ok", model: "mock" });
  const cancel = vi.spyOn(opsApi, "aiChatCancel").mockResolvedValue(true);
  await render(<Chat/>);
  await typeDraft("上一个问题");
  await click("发送侧边消息");
  await typeDraft("下一条草稿");
  if (mode === "切换会话") {
    act(() => useExtremeStore.setState({ workspaceId: "B" }));
    expect(host.querySelector("textarea")!.value).toBe("");
    expect(host.textContent).not.toContain("上一个问题");
    act(() => useExtremeStore.setState({ workspaceId: "A" }));
  } else if (mode === "停止回复") await click("停止回复");
  await act(async () => reject(new Error("offline")));
  expect(host.querySelector("textarea")!.value).toBe("下一条草稿");
  expect(host.textContent).toContain("上一个问题");
  expect(cancel).toHaveBeenCalledTimes(mode === "响应失败" ? 0 : 1);
  expect(send).toHaveBeenCalledTimes(1);
  await click("发送侧边消息");
  expect(send.mock.calls[1][0]).toEqual([{ role: "user", content: "下一条草稿" }]);
  await click("插入草稿");
  expect(host.querySelector("textarea")!.value).toBe("上一个问题");
  expect(send).toHaveBeenCalledTimes(2);
});

async function switchDocker(visible: boolean) {
  useExtremeStore.setState({ paneTab: visible ? "docker" : "files" });
  await render(<WorkspaceDocker owner="A" sessionId="session-A" serverId="server-A" server="host-A" visible={visible}/>);
}

it.each([true, false])("Docker 后台回执不复用操作前快照，成功=%s", async success => {
  const { action, list } = await docker();
  let finish!: () => void;
  action.mockImplementationOnce(() => new Promise((resolve, reject) => {
    finish = () => success ? resolve("ok") : reject(new Error("lost"));
  }));
  await click("重启");
  await click("重启", document.querySelector('[role="dialog"]')!);
  await switchDocker(false);
  await act(async () => finish());
  await switchDocker(true);
  expect(button("重启")).toBeUndefined();
  expect(host.textContent).toContain(success ? "命令已完成" : "未确认操作结果");
  expect(list).toHaveBeenCalledTimes(1);
  await click("读取容器");
  expect(button("重启")).toBeTruthy();
  expect(action).toHaveBeenCalledTimes(1);
});

it("Docker 切走再返回不展开迟到的日志", async () => {
  await docker();
  let finish!: (text: string) => void;
  vi.spyOn(opsApi, "dockerLogs").mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await click("日志");
  await switchDocker(false);
  await switchDocker(true);
  await act(async () => finish("stale log"));
  expect(host.textContent).not.toContain("stale log");
  expect(button("日志").disabled).toBe(false);
});

it.each(["旧成功", "旧失败"])("SQL 连接列表不被迟到响应覆盖 · %s", async mode => {
  const profile = { id: "fresh", name: "updated", engine: "sqlite" } as DatabaseProfile;
  let finish!: () => void;
  vi.spyOn(databaseApi, "listProfiles").mockImplementationOnce(() => new Promise((resolve, reject) => {
    finish = () => mode === "旧成功" ? resolve([]) : reject(new Error("stale"));
  })).mockResolvedValueOnce([profile]);
  const db = useDatabaseStore.getState;
  const earlier = db().refreshProfiles();
  await db().refreshProfiles();
  finish();
  await earlier;
  expect(db().profiles).toEqual([profile]);
  expect(db().profileError).toBeNull();
  expect(db().loadingProfiles).toBe(false);
});

it.each(["保存", "删除"])("SQL 连接列表刷新不可撤销期间的%s", async action => {
  const profile = { id: "example", name: "old", engine: "sqlite" } as DatabaseProfile;
  const saved = { ...profile, name: "updated" };
  const db = useDatabaseStore.getState;
  useDatabaseStore.setState({ profiles: [profile] });
  let finish!: () => void;
  vi.spyOn(databaseApi, "listProfiles").mockImplementationOnce(() => new Promise(resolve => {
    finish = () => resolve([profile]);
  })).mockResolvedValue(action === "保存" ? [saved] : []);
  vi.spyOn(databaseApi, "saveProfile").mockResolvedValue(saved);
  vi.spyOn(databaseApi, "profileClose").mockResolvedValue(undefined);
  vi.spyOn(databaseApi, "deleteProfile").mockResolvedValue(undefined);
  const earlier = db().refreshProfiles();
  if (action === "保存") await db().saveProfile(saved, null);
  else await db().deleteProfile(profile.id);
  finish();
  await earlier;
  expect(db().profiles).toEqual(action === "保存" ? [saved] : []);
  expect(db().loadingProfiles).toBe(false);
});

it("侧边中断后空输入框自动恢复原问题，切换不重发", async () => {
  const send = vi.spyOn(opsApi, "aiChatStream").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(opsApi, "aiChatCancel").mockResolvedValue(true);
  await render(<Chat/>);
  await typeDraft("待恢复的问题");
  await click("发送侧边消息");
  act(() => useExtremeStore.setState({ workspaceId: "B" }));
  act(() => useExtremeStore.setState({ workspaceId: "A" }));
  expect(host.querySelector("textarea")!.value).toBe("待恢复的问题");
  expect(send).toHaveBeenCalledTimes(1);
});
