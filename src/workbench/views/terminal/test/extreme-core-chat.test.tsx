import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { automationApi, type Automation } from "@/api/work-automation";
import { securityApi } from "@/api/security-center";
import { emptySpec } from "../extreme-core/automation/request";
import { attachmentFile } from "../extreme-core/attachments/payload";
import * as staging from "../extreme-core/attachments/staging";
import { strFromU8, unzipSync } from "fflate";
import type { AgentEvent, AgentSnapshot, AgentStep } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useSessionStore } from "@/stores/session-store";
import { AppTopBar } from "@/workbench/AppTopBar";
import { useGlobalShortcuts } from "@/hooks/use-global-shortcuts";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { ExtremeCoreView } from "../extreme-core/ExtremeCoreView";
import { remoteAttachment } from "../extreme-core/attachments";

// 超能顶部栏与主窗口共用窗口按钮（最小化 / 最大化 / 关闭），jsdom 里没有 Tauri 运行时。
const win = vi.hoisted(() => ({
  close: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  // 远端文件面板会读缩放比（物理像素 → CSS 像素），jsdom 里没有真实窗口。
  scaleFactor: vi.fn(async () => 1),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
// jsdom 里没有 Tauri 运行时：所有 invoke 都返回空，调用方各自的兜底才有意义。
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => null),
  Channel: class {},
}));

/**
 * Tauri 事件总线的替身。
 *
 * 页面通过 `listen("agent-event")` 订阅步骤增量、通过 `listen("ai-chat-delta")`
 * 订阅流式正文；jsdom 里没有总线，这里收集回调，测试自己按 `taskId` 触发。
 */
const channels = vi.hoisted(() => {
  const handlers = new Map<string, ((event: { payload: unknown }) => void)[]>();
  return {
    handlers,
    add(name: string, handler: (event: { payload: unknown }) => void) {
      const list = handlers.get(name) ?? [];
      list.push(handler);
      handlers.set(name, list);
    },
    emit(name: string, payload: unknown) {
      for (const handler of handlers.get(name) ?? []) handler({ payload });
    },
    clear() {
      handlers.clear();
    },
  };
});
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: (event: unknown) => void) => {
    channels.add(name, handler as never);
    return () => undefined;
  },
}));

// 远端文件面板订阅窗口拖放事件；jsdom 里没有 WebView，给一个空订阅。
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));

// WebGL / WebGPU 在 jsdom 里不存在；只验证主题各自挂哪个官方背景。
vi.mock("@/components/backgrounds/galaxy", () => ({
  default: () => <div data-testid="galaxy" />,
}));
vi.mock("@/components/backgrounds/aero-shards", () => ({
  default: () => <div data-testid="aero-shards" />,
}));
vi.mock("@/components/reactbits/ElectricLogo", () => ({
  default: () => <div data-testid="mock-electric-logo" />,
}));
vi.mock("@/hooks/use-theme", () => ({
  getThemeMode: () => "dark",
  setThemeMode: () => undefined,
  /** 顶栏的主题选择框（跟随系统 / 浅色 / 深色）也要能渲染。 */
  useThemeMode: () => ["dark", () => undefined],
  useIsDarkTheme: () => true,
}));
vi.mock("../extreme-core/preflight", () => ({
  runPreflight: () => Promise.reject(new Error("Preflight unavailable in test")),
}));
/** 真实终端尾部读取：默认空；模型快照用例里手动挂起，模拟"还在等终端输出"。 */
const manualShell = vi.hoisted(() => ({ tail: vi.fn(async () => "") }));
vi.mock("../extreme-core/manual-shell", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../extreme-core/manual-shell")>();
  return { ...actual, manualShellTail: manualShell.tail };
});

/** 后端快照的测试替身。 */
function snapshot(overrides: Partial<AgentSnapshot> = {}): AgentSnapshot {
  return {
    taskId: "task-test",
    status: "success",
    model: "test-model",
    content: "",
    error: null,
    cwd: "/root",
    server: "server",
    sessionId: "extreme-chat-test",
    steps: [],
    updatedAt: Date.now(),
    ...overrides,
  };
}

/** 触发一次 `agent-event`。 */
async function emitAgent(event: Partial<AgentEvent> & { taskId: string; kind: string }) {
  await act(async () => {
    channels.emit("agent-event", event);
  });
}

/** 每个用例独立：队列 / 草稿 / 附件不跨用例残留。 */
beforeEach(() => {
  useExtremeStore.setState({ queuedSends: [], draft: "" });
});

/** 把输入框改成待发送文本，并回车提交。 */
async function submit(holder: HTMLElement, text: string) {
  const textarea = holder.querySelector("textarea")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(textarea, text);
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => {
    textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    textarea.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", bubbles: true }));
  });
}

/**
 * 左栏按任务记开合，新建任务默认收起：要先展开，才能按文字找会话行 / 新建入口。
 */
async function expandRail(holder: HTMLElement) {
  const expand = holder.querySelector<HTMLButtonElement>('[aria-label="展开会话列表"]');
  if (expand) await act(async () => expand.click());
}

/** 让 `waitForAgentRun` 的第一次快照查询与后续渲染跑完。 */
async function flushAgent() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 30));
  });
}

it("Work 顶栏搜索对话和消息，键盘打开原消息时保留草稿及右栏", async () => {
  const previous = useExtremeStore.getState();
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  function Shell() {
    useGlobalShortcuts();
    return <><AppTopBar /><ExtremeCoreView /></>;
  }
  const store = useExtremeStore.getState;
  const key = async (key: string, options: KeyboardEventInit = {}) => act(async () => {
    document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...options }));
  });
  try {
    useExtremeStore.setState({ workspaces: [], workspaceId: null, historyOpen: false, chatSearchOpen: false });
    store().enter("search-test", "prod-web", "search-session", "10.0.0.8");
    const older = store().ensureWorkspace();
    store().pushMessage({ id: "search-old", role: "user", text: "检查服务" });
    store().pushMessage({ id: "search-hit", role: "assistant", text: "查看 Docker 容器" });
    store().setPaneView("hidden");
    store().addWorkspace([]);
    const current = store().workspaceId;
    store().pushMessage({ id: "search-new", role: "user", text: "Docker 日志" });
    store().setDraftText("还未发送的草稿");
    await act(async () => root.render(<Shell />));
    const open = holder.querySelector<HTMLButtonElement>('header [aria-label="搜索对话"]')!;
    await act(async () => open.click());
    const dialog = () => document.querySelector('[role="dialog"][aria-label="搜索对话"]');
    expect(dialog()?.textContent).toContain("最近的对话");
    expect(useWorkbenchStore.getState().commandPaletteOpen).toBe(false);
    const input = dialog()!.querySelector("input")!;
    const search = async (value: string) => act(async () => {
      input.focus();
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await search("还未发送");
    expect(dialog()?.textContent).toContain("没有找到匹配的对话");
    await search("prod-web");
    expect(dialog()?.querySelectorAll('[role="option"]')).toHaveLength(2);
    await search("docker");
    expect(dialog()?.querySelectorAll("mark")).toHaveLength(2);
    expect(dialog()?.querySelector('[aria-selected="true"]')?.textContent).toContain("Docker 日志");
    await key("ArrowDown");
    await key("Enter", { isComposing: true });
    expect(store().workspaceId).toBe(current);
    await key("Enter");
    await flushAgent();
    expect(dialog()).toBeNull();
    expect(store().active).toBe(true);
    expect(store().workspaceId).toBe(older);
    expect(store().paneView).toBe("hidden");
    expect(holder.querySelector("#extreme-message-search-hit")?.classList.contains("extreme-core-locate-flash")).toBe(true);
    expect(store().workspaces.find((entry) => entry.id === current)?.draft).toBe("还未发送的草稿");
    await key("k", { ctrlKey: true });
    expect(dialog()).toBeTruthy();
    await key("Escape");
    expect(dialog()).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(previous, true);
    await i18n.changeLanguage(language);
    vi.unstubAllGlobals();
  }
});

it("shows structured chat errors and retries the original message once", async () => {
  const run = vi
    .spyOn(opsApi, "aiAgentRun")
    .mockRejectedValueOnce({ stage: "ai", message: "API Key 无效" })
    .mockResolvedValue(snapshot());
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockImplementation(async (taskId) => snapshot({ taskId, content: "你好，我是超能助手。" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-chat-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.42");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "你是谁");
    expect(holder.textContent).toContain("API Key 无效");

    expect([...holder.querySelectorAll("button")].some((button) => button.textContent?.trim() === "重试")).toBe(true);
    await submit(holder, "你是谁");
    await flushAgent();
    expect(holder.textContent).toContain("你好，我是超能助手。");
    expect(useExtremeStore.getState().tasks[run.mock.calls[1][0].taskId]?.status).toBe("done");

    /*
     * 手动重新提交同一句时保留两个气泡，并分别使用独立的任务 ID。
     */
    expect(useExtremeStore.getState().messages.filter((message) => message.role === "user")).toHaveLength(2);
    const first = run.mock.calls[0][0].taskId;
    const second = run.mock.calls[1][0].taskId;
    expect(first).not.toBe(second);
    expect(run.mock.calls[1][0].messages.some((message) => message.content.includes("你是谁"))).toBe(true);
    expect(snap).toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("同一服务器上命令失败后改法成功，下一次请求在执行前带上经验，关闭后不再携带", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot({ status: "running" }));
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async taskId => snapshot({ taskId, status: "running" }));
  const save = vi.spyOn(opsApi, "extremeMemorySave").mockResolvedValue(undefined);
  const read = vi.spyOn(opsApi, "extremeMemoryContext").mockImplementation(async () =>
    save.mock.calls.map(([item]) => item));
  const mcp = vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([]);
  const initial = useExtremeSettingsStore.getState();
  useExtremeSettingsStore.setState({ memoryEnabled: true, recoveryMemoryEnabled: true });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  channels.clear();
  useExtremeStore.getState().enter("recovery-host", "server", "recovery-session", "203.0.113.69");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "查看 atlas-worker 状态");
    await flushAgent();
    const taskId = run.mock.calls[0][0].taskId;
    for (const [stepIndex, command] of ["systemctl status atlas-worker", "service atlas-worker status"].entries()) {
      const data = { taskId, stepIndex, command, tool: "run_shell", risk: "read" as const, cwd: "/", category: "executed" as const };
      await emitAgent({ ...data, kind: "tool_started", state: "running" });
      await emitAgent({ ...data, kind: "tool_finished", state: stepIndex ? "success" : "failed",
        exitCode: stepIndex ? 0 : 1, stdout: stepIndex ? "active" : "" });
    }
    await emitAgent({ taskId, kind: "finished", content: "服务正常。",
      outcome: { level: "verified", reason: "已核对", evidence: [] } });
    await flushAgent();
    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0][0]).toMatchObject({ serverId: "recovery-host", scope: "server", workspaceId: null });
    for (const enabled of [true, false]) {
      await act(async () => useExtremeSettingsStore.setState({ recoveryMemoryEnabled: enabled }));
      await submit(holder, "帮我查一下 atlas-worker 状态");
      await flushAgent();
      const next = run.mock.calls[enabled ? 1 : 2][0];
      expect(next.messages.some((m) => m.context?.includes("service <…> status"))).toBe(enabled);
      await emitAgent({ taskId: next.taskId, kind: "finished", content: "已检查" });
      await flushAgent();
    }
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeSettingsStore.setState(initial);
    for (const spy of [run, snap, read, save, mcp]) spy.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
  }
});

it("对话重试安全值守覆盖不足只重采当前服务器的缺口", async () => {
  const store = useExtremeStore.getState;
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  store().enter("watch-server", "server", "watch-session", "demo");
  store().ensureWorkspace();
  const row = { id: "missing", revision: "r", serverId: "watch-server", enabled: 1, ai: 0, mail: 0,
    source: "access" as const, threshold: 20, path: "/var/log/access.log", lastRead: 0, lastEvent: 0, issue: "" };
  const snapshot = vi.spyOn(securityApi, "snapshot").mockResolvedValue({
    watches: [row, { ...row, id: "other", serverId: "other" }, { ...row, id: "paused", enabled: 0 }],
    incidents: [], history: [], model: null, mail: null,
  });
  const retry = vi.spyOn(securityApi, "retryWatch").mockResolvedValue();
  const agent = vi.spyOn(opsApi, "aiAgentRun");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重试安全值守覆盖不足的任务");
    expect(retry).toHaveBeenCalledExactlyOnceWith("missing", "r");
    expect(holder.textContent).toContain("已提交 1 项重试");
    expect(agent).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    store().exit();
    for (const spy of [snapshot, retry, agent]) spy.mockRestore();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("暂停和恢复走应用内确认，旧版本的确认不再可用", async () => {
  const store = useExtremeStore.getState;
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  channels.clear();
  store().enter("server-pause", "server", "extreme-chat-test", "demo");
  const workspaceId = store().ensureWorkspace()!;
  let job: Automation = {
    id: "inspection", status: "scheduled", revision: 1, updatedAt: Date.now(), dueAt: Date.now() + 600_000, result: "",
    spec: { ...emptySpec(workspaceId, "server-pause", "zh-CN"), title: "检查站点", prompt: "检查站点状态" },
  };
  const list = vi.spyOn(automationApi, "list").mockImplementation(async () => [job]);
  const change = vi.spyOn(automationApi, "change").mockImplementation(async () => {
    job = { ...job, status: "paused", revision: job.revision + 1 };
  });
  const save = vi.spyOn(automationApi, "save").mockImplementation(async (spec, dueAt) => {
    job = { ...job, status: "scheduled", revision: job.revision + 1, spec, dueAt };
    return job;
  });
  const execute = vi.spyOn(automationApi, "run").mockResolvedValue(null);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const btn = (label: string) => [...document.querySelectorAll("button")].find(b => b.textContent?.trim() === label);
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "暂停自动化任务「检查站点」");
    expect(change).not.toHaveBeenCalled();
    expect(btn("确认暂停")).toBeTruthy();
    job = { ...job, revision: 2 };
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(btn("确认暂停")).toBeUndefined();
    expect(holder.textContent).toContain("任务状态已变化");
    await submit(holder, "暂停自动化任务「检查站点」");
    await act(async () => btn("确认暂停")!.click());
    expect(change).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: job.id, revision: 2 }), "pause");
    expect(holder.textContent).toContain("已暂停");
    await submit(holder, "恢复这个任务，改成 30 分钟后");
    expect(save).not.toHaveBeenCalled();
    await act(async () => btn("核对并恢复")!.click());
    expect(save).not.toHaveBeenCalled();
    await act(async () => btn("确认并定时巡检")!.click());
    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0][2]).toBe(true);
    expect(save.mock.calls[0][4]).toMatchObject({ id: job.id, revision: 3 });
    expect(job.dueAt).toBeGreaterThan(Date.now() + 1_740_000);
    expect(holder.textContent).toContain("已计划");
    expect(btn("编辑并确认")).toBeUndefined();
    await act(async () => btn("任务详情")!.click());
    expect(holder.querySelector("h1")?.textContent).toContain("检查站点");
    expect(save).toHaveBeenCalledTimes(1);
    expect(run).not.toHaveBeenCalled();
    expect(execute).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    store().exit();
    for (const mock of [run, save, execute, change, list]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("自动化任务发布 → 提交吧保留 HTML 和十五分钟时间，草稿确认目录后才进入调度", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const rows: Automation[] = [];
  const list = vi.spyOn(automationApi, "list").mockImplementation(async () => [...rows]);
  const stage = vi.spyOn(staging, "stageWorkspaceAttachment").mockImplementation(async ({attachment}) =>
    ({ ...attachment, stagedPath: "/tmp/test-staging/index.html.zip" }));
  const verify = vi.spyOn(staging, "verifyStagedAttachment").mockResolvedValue({ok: true, integrity: "verified", sha256: "a".repeat(64)});
  const save = vi.spyOn(automationApi, "save").mockImplementation(async (spec, dueAt, schedule, _, original) => {
    rows[0] = { id: "release", spec, dueAt, revision: (original?.revision ?? 0) + 1,
      status: schedule ? "scheduled" : "draft", result: "", updatedAt: Date.now() };
    return rows[0];
  });
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const before = useExtremeStore.getState();
  const click = async (label: string) => {
    const button = Array.from(document.querySelectorAll("button")).find(b => b.textContent?.trim() === label);
    expect(button, label).toBeTruthy();
    await act(async () => button!.click());
  };
  channels.clear();
  useExtremeStore.getState().enter("server-release", "demo", "session-release", "demo");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const start = Date.now();
    await submit(holder, "帮我创建一个 HTML 测试页面，加入自动化任务，15分钟后发布。发布前检查页面完整性，验证通过后再替换，失败则保留原版本。");
    await flushAgent();
    const latest = Date.now();
    expect(rows[0]?.status).toBe("draft");
    expect(save.mock.calls[0][2]).toBe(false);
    const history = useExtremeStore.getState().messages;
    expect(history[history.length - 1]?.automation?.jobId).toBe("release");
    await submit(holder, "自动化任务还是 Shell 脚本，确认发布");
    expect(holder.textContent).toContain("你想用 Work 自动化任务，还是只生成 Shell 脚本？");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(save).toHaveBeenCalledTimes(1);
    expect(run).not.toHaveBeenCalled();
    await click("使用 Work 自动化任务");
    expect(holder.querySelector('section[aria-label="自动化任务预览"]')?.textContent).toContain("index.html");
    await submit(holder, "确认发布 目录你随便弄一个即可，域名放到test.xlcig.cn");
    await flushAgent();
    expect(rows[0].spec).toMatchObject({ title: "发布 test.xlcig.cn", target: "", health: "" });
    expect(holder.textContent).toContain("请回复 test.xlcig.cn 对应的站点目录");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await submit(holder, "我讲的创建自动化任务 而不是你写的这个脚本啊");
    expect(run).not.toHaveBeenCalled();
    await submit(holder, "自动化任务发布");
    const cards = holder.querySelectorAll('section[aria-label="自动化任务预览"]');
    expect(cards).toHaveLength(1);
    expect(cards[0].textContent).toContain("index.html");
    expect(cards[0].textContent).toContain("待设置目录");
    await submit(holder, "提交吧");
    const dialog = () => document.querySelector('[role="dialog"]');
    expect(dialog()?.textContent).toContain("请填写要替换的站点目录");
    expect(dialog()?.querySelector("textarea")?.value).toContain("自动化发布测试");
    expect(stage).not.toHaveBeenCalled();
    expect(save.mock.calls.every(call => !call[2])).toBe(true);
    await click("取消");
    await submit(holder, "/opt/test-site/dist");
    await submit(holder, "确认提交");
    expect(dialog()?.textContent).toContain("/opt/test-site/dist");
    await click("确认并定时发布");
    expect(save.mock.calls.every(call => !call[2])).toBe(true);
    const checkbox = Array.from(dialog()!.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'))
      .find(input => input.closest("label")?.textContent?.includes("替换整个目录"))!;
    await act(async () => checkbox.click());
    await click("确认并定时发布");
    const scheduled = save.mock.calls.filter(call => call[2]);
    expect(scheduled).toHaveLength(1);
    expect(scheduled[0][4]?.id).toBe("release");
    expect(scheduled[0][0]).toMatchObject({ kind: "deploy", serverId: "server-release",
      target: "/opt/test-site/dist", fileName: "index.html.zip" });
    expect(scheduled[0][1]).toBeGreaterThanOrEqual(start + 900_000);
    expect(scheduled[0][1]).toBeLessThanOrEqual(latest + 900_000);
    await submit(holder, "提交吧");
    expect(save.mock.calls.filter(call => call[2])).toHaveLength(1);
    expect(stage).toHaveBeenCalledTimes(1);
    expect(run).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before);
    for (const mock of [run, stage, verify, save, list]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("自动化发布测试文件先澄清，通过对话预览、修改、保存并删除同一草稿", async () => {
  const stage = vi.spyOn(staging, "stageWorkspaceAttachment");
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async taskId =>
    snapshot({ taskId, content: "可以准备测试页面。" }));
  let rows: Automation[] = [];
  const list = vi.spyOn(automationApi, "list").mockImplementation(async () => [...rows]);
  const change = vi.spyOn(automationApi, "change").mockImplementation(async () => { rows = []; });
  const save = vi.spyOn(automationApi, "save").mockImplementation(async (spec, dueAt, _, __, original) => {
    rows = [{ id: "draft", spec, dueAt, revision: (original?.revision ?? 0) + 1,
      status: "draft", result: "", updatedAt: Date.now() }];
    return rows[0];
  });
  const execute = vi.spyOn(automationApi, "run");
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  channels.clear();
  useExtremeStore.getState().enter("server-auto", "server", "extreme-chat-test", "demo");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const text = "帮我建立一个 html文件 来测试自动化任务发布的  建立好了后 给我路径";
    await submit(holder, text);
    await flushAgent();
    expect(save).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
    expect(holder.textContent).toContain("要用自动化任务发布，还是只准备文件？");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    const card = () => holder.querySelector<HTMLElement>('section[aria-label="自动化任务预览"]')!;
    const click = async (label: string) => {
      const btn = [...document.querySelectorAll("button")].find(b => b.textContent?.trim() === label);
      expect(btn, label).toBeTruthy();
      await act(async () => btn!.click());
    };
    const start = Date.now();
    await submit(holder, "然后这个帮我建立一个自动化任务发布的，发布到 test.example.cn这个域名上，十分钟后自动发布");
    expect(card()?.textContent).toContain("test.example.cn");
    expect(card().textContent).toContain("待设置目录");
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(save).not.toHaveBeenCalled();
    await submit(holder, "我说的是 在自动化任务里面发布 你写哪去了，自动化任务你不是添加了一个任务了吗 然后你在设置好时间和要求就好了啊");
    expect(card()?.textContent).toContain("test.example.cn");
    await submit(holder, "发布目录改成 /opt/demo/dist");
    expect(card().textContent).toContain("/opt/demo/dist");
    await click("编辑并确认");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("确认并定时发布");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("使用测试页");
    await click("取消");
    expect(save).not.toHaveBeenCalled();
    await click("编辑并确认");
    await click("使用测试页");
    await click("保存草稿");
    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0][0]).toMatchObject({ kind: "deploy", title: "发布 test.example.cn", target: "/opt/demo/dist", repo: "", health: "", fileName: "index.html.zip" });
    const file = attachmentFile(save.mock.calls[0][0].attachmentId)!;
    const zip = unzipSync(new Uint8Array(await file.arrayBuffer()));
    expect(Object.keys(zip)).toEqual(["index.html"]);
    expect(strFromU8(zip["index.html"])).toContain("自动化发布测试");
    expect(stage).not.toHaveBeenCalled();
    expect(save.mock.calls[0][1]).toBeGreaterThanOrEqual(start + 600_000);
    expect(save.mock.calls[0][1]).toBeLessThanOrEqual(Date.now() + 600_000);
    expect(save.mock.calls[0][2]).toBe(false);
    expect(card().textContent).toContain("待确认");
    await submit(holder, "改成 20 分钟后，名称改为首页发布");
    expect(card().textContent).toContain("首页发布");
    await click("编辑并确认");
    await click("保存草稿");
    expect(save).toHaveBeenCalledTimes(2);
    expect(save.mock.calls[1][4]).toMatchObject({ id: "draft", revision: 1 });
    expect(save.mock.calls[1][1]).toBeGreaterThanOrEqual(start + 1_200_000);
    await submit(holder, "删除这个任务");
    expect(change).not.toHaveBeenCalled();
    await click("确认删除任务");
    expect(change).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: "draft", revision: 2 }), "delete");
    expect(holder.textContent).toContain("自动化任务已删除");
    expect(run).not.toHaveBeenCalled();
    expect(execute).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    for (const mock of [run, snap, save, execute, change, list, stage]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("查看所有服务：连续批次同一行交接，反馈和输出不串任务", async () => {
  let finish!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>((resolve) => {
      finish = resolve;
    }),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-agent-card-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  // 换一台「主机」：工作区按服务器复用，同一台会把上一个用例的对话带进来。
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.99");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "查看所有服务");
    expect(run.mock.calls[0][0].messages.some((turn) =>
      turn.role === "system" && turn.content.includes("parallel_readonly_agents"),
    )).toBe(false);
    expect(holder.querySelector('[data-testid="operation-feedback"]')?.textContent).toBe("已发送");
    const taskId = run.mock.calls[0][0].taskId;

    // 只读命令：开始 → 增量输出 → 结束。
    await emitAgent({
      taskId,
      kind: "tool_started",
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "uname -a",
      risk: "read",
      state: "running",
      cwd: "/root",
    });
    await emitAgent({ taskId, kind: "tool_output", stepIndex: 0, stdout: "Linux web-01 6.8\n" });
    await emitAgent({
      taskId,
      kind: "tool_finished",
      stepIndex: 0,
      state: "success",
      exitCode: 0,
      stdout: "Linux web-01 6.8\n",
      cwd: "/srv/app",
    });

    const card = useExtremeStore.getState().tasks[taskId];
    expect(card.steps).toHaveLength(1);
    expect(card.steps[0].state).toBe("success");
    expect(card.steps[0].stdout).toContain("Linux web-01");
    expect(card.cwd).toBe("/srv/app");

    // 命令紧跟正文、默认保持单行不跳动：点击步骤组展开后，再点单步看命令与输出。
    const groupHead = holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head");
    expect(groupHead).toBeTruthy();
    expect(groupHead?.getAttribute("aria-expanded")).toBe("false");
    expect(groupHead?.textContent).toContain("uname -a");
    await act(async () => groupHead!.click());
    expect(groupHead?.getAttribute("aria-expanded")).toBe("true");
    const expand = holder.querySelector<HTMLButtonElement>("[data-step-part] button[aria-expanded]");
    expect(expand).toBeTruthy();
    expect(expand?.getAttribute("aria-expanded")).toBe("false");
    await act(async () => expand!.click());
    expect(expand?.getAttribute("aria-expanded")).toBe("true");
    await act(async () => expand!.click());
    expect(expand?.getAttribute("aria-expanded")).toBe("false");
    await act(async () => groupHead!.click());
    expect(groupHead?.getAttribute("aria-expanded")).toBe("false");
    expect(holder.textContent).toContain("uname -a");
    // 输出在步骤的折叠内容里（默认收起），store 里已有完整值。
    expect(card.steps[0].stdout).toContain("Linux web-01");

    await emitAgent({ taskId, kind: "tool_batch_finished" });
    const reply = useExtremeStore.getState().messages.find(
      (message) => message.role === "assistant" && message.taskId === taskId,
    );
    expect(reply?.parts?.slice(-1)[0]).toMatchObject({ kind: "tool-batch-end", taskId });
    expect(holder.querySelector(".extreme-core-step-group-head")?.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector("[data-step-part]")).toBeNull();

    /*
     * 归属不明的事件（既没有卡、也没有任何消息引用这个 taskId）**不建卡**：
     * 以前会凭空多出一张卡挂在当前对话里，正是串服务器的根源。
     */
    await emitAgent({
      taskId: "task-other",
      kind: "tool_started",
      stepIndex: 0,
      tool: "run_shell",
      command: "rm -rf /tmp/x",
      risk: "write",
      state: "running",
      cwd: "/root",
    });
    expect(useExtremeStore.getState().tasks[taskId].steps).toHaveLength(1);
    expect(useExtremeStore.getState().tasks["task-other"]).toBeUndefined();

    // 不等动画结束就发来下一批事件，模拟快速完成的独立检查。
    await emitAgent({
      taskId, kind: "tool_started", stepIndex: 1, tool: "run_shell",
      skillId: "apps", summary: "查看进程", command: "ps -e", risk: "read", state: "running",
    });
    expect(holder.querySelector(".extreme-core-step-group-head")).toBe(groupHead);
    const groups = holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group-head");
    expect(groups).toHaveLength(1);
    expect(groupHead!.textContent).not.toContain("项成功");
    const currentBatch = groups[0];
    expect(currentBatch.textContent).toContain("正在执行 2 条命令");
    expect(currentBatch.title).toContain("查看进程");
    expect(currentBatch.getAttribute("data-live-line")).toBe("true");
    expect(holder.querySelector(".extreme-core-elapsed")).toBeNull();
    expect(holder.textContent).not.toContain("已完成 0");
    expect(holder.textContent).not.toContain("最近检查");
    expect(currentBatch.querySelector('[data-testid="step-skill"]')).toBeNull();
    const title = currentBatch.querySelector(".extreme-core-step-group-title");
    const output = "atlas-worker\n".repeat(800);
    await emitAgent({ taskId, kind: "tool_output", stepIndex: 1, stdout: output });
    await emitAgent({ taskId, kind: "tool_finished", stepIndex: 1, state: "success", exitCode: 0, stdout: output });
    expect(currentBatch.querySelector(".extreme-core-step-group-title")).toBe(title);
    await emitAgent({
      taskId, kind: "tool_started", stepIndex: 2, tool: "run_shell",
      skillId: "inspect", summary: "核对监听端口", command: "ss -lnt", risk: "read", state: "running",
    });
    expect(currentBatch.querySelector(".extreme-core-step-group-title")).toBe(title);
    expect(currentBatch.textContent).toContain("正在执行 3 条命令");
    expect(currentBatch.textContent).not.toContain("核对监听端口");
    await emitAgent({ taskId, kind: "tool_finished", stepIndex: 2, state: "failed", exitCode: 1, stderr: "port check unavailable" });
    await emitAgent({ taskId, kind: "tool_batch_finished" });
    expect(currentBatch.getAttribute("data-step-indices")).toBe("0 1 2");
    expect(currentBatch.textContent).not.toMatch(/项成功|项失败/);
    expect(currentBatch.title).not.toMatch(/项成功|项失败/);
    expect(currentBatch.querySelector(".thought-line__glyph")).toBeTruthy();
    expect(currentBatch.textContent).toContain("执行了 3 条命令");
    expect(currentBatch.textContent).not.toContain("执行中");
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 230)); });
    expect(currentBatch.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    expect(currentBatch.parentElement?.nextElementSibling?.textContent).toContain("正在整理结果");
    const group = currentBatch.parentElement!;
    expect(group.textContent).not.toContain("atlas-worker");
    await act(async () => currentBatch.click());
    expect(group.querySelector('[role="status"]:not([data-testid])')?.textContent).toBe("最近检查 · atlas-worker");
    expect(group.textContent?.match(/atlas-worker/g)).toHaveLength(1);
    const rows = group.querySelectorAll("[data-step-part]");
    expect(Array.from(rows, row => row.getAttribute("data-state"))).toEqual(["success", "success", "failed"]);
    expect(rows[0].textContent).toContain("uname -a");
    expect(Array.from(rows, row => row.querySelector('[data-testid="step-skill"]')?.textContent)).toEqual(["命令执行", "应用诊断", "服务器巡检"]);
    expect(rows[2].textContent).toContain("核对监听端口");
    expect(rows[2].textContent).not.toContain("port check unavailable");
    await act(async () => rows[2].querySelector<HTMLButtonElement>(".extreme-core-step-head")!.click());
    expect(rows[2].textContent).toContain("port check unavailable");
    expect(rows[1].textContent).not.toContain("atlas-worker");
    await act(async () => rows[1].querySelector<HTMLButtonElement>(".extreme-core-step-head")!.click());
    expect(rows[0].textContent).not.toContain("atlas-worker");
    expect(rows[1].textContent).toContain("atlas-worker");
    expect(rows[2].textContent).not.toContain("atlas-worker");
    expect(useExtremeStore.getState().tasks[taskId].steps[1].stdout).toBe(output);

    // 收尾：让等待中的请求结束，避免留下轮询定时器。
    await emitAgent({
      taskId,
      kind: "finished",
      content: "发现 atlas-worker，端口未核实。",
      model: "test-model",
      cwd: "/srv/app",
    });
    await act(async () => finish(snapshot({ taskId, content: "发现 atlas-worker，端口未核实。", cwd: "/srv/app" })));
    await flushAgent();
    expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    expect(holder.textContent).toContain("端口未核实");
    expect(holder.querySelector('[aria-label="执行与验证"]')).toBeNull();
    expect(holder.textContent).not.toContain("操作记录与报告");
    expect(holder.querySelector('[data-testid="operation-feedback"]')?.textContent).toBe("待核实");
    expect(currentBatch.textContent).toContain("1 项失败");
    expect(groupHead).toBe(currentBatch);
    expect(groupHead!.textContent).toContain("2 项成功");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("AI 提问：卡片内联显示，提交后原地变成已回答", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  let resolveAnswer!: (accepted: boolean) => void;
  const answer = vi.spyOn(opsApi, "aiAgentAnswer").mockReturnValue(
    new Promise<boolean>((resolve) => { resolveAnswer = resolve; }),
  );
  const mcp = vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([]);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-question-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.88");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "去查一下");
    // MCP 勾选按归属异步读取；等任务卡落库后再送结构化事件。
    await flushAgent();
    const taskId = run.mock.calls[0][0].taskId;
    for (let i = 0; i < 20 && !useExtremeStore.getState().tasks[taskId]; i += 1) {
      await flushAgent();
    }
    expect(useExtremeStore.getState().tasks[taskId]).toBeTruthy();
    const question = {
      questionId: "q-1",
      taskId,
      workspaceId: useExtremeStore.getState().workspaceId!,
      serverId: null,
      question: "查哪个环境？",
      kind: "single" as const,
      options: [
        { id: "prod", label: "生产" },
        { id: "test", label: "测试" },
      ],
      allowCustom: true,
      deadline: Date.now() + 60_000,
    };
    await emitAgent({ taskId, kind: "question_required", question });
    await flushAgent();
    expect(holder.textContent).toContain("查哪个环境？");
    expect(holder.querySelector('[data-testid="operation-feedback"]')?.textContent).toBe("等待回答");
    expect(holder.textContent).toContain("生产");

    await act(async () =>
      holder
        .querySelector<HTMLButtonElement>('[data-testid="question-option-prod"]')!
        .click(),
    );
    await act(async () =>
      holder
        .querySelector<HTMLButtonElement>('[data-testid="question-submit"]')!
        .click(),
    );
    expect(answer).toHaveBeenCalledWith(taskId, "q-1", ["prod"], null);
    await emitAgent({
      taskId,
      kind: "question_answered",
      question,
      answer: { selected: ["prod"] },
    });
    // 服务端回执已到，稍后提交接口返回 false 不应使卡片退回失败状态。
    await act(async () => resolveAnswer(false));
    expect(holder.querySelector('[data-testid="question-submit"]')).toBeNull();
    expect(holder.textContent).toContain("已回答");
    expect(holder.textContent).toContain("生产");

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    answer.mockRestore();
    mcp.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("写操作先挂起：确认前不发命令，点「允许执行」才回后端", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-approval-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.77");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;

    const approval = {
      taskId,
      kind: "approval_required",
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "systemctl restart nginx",
      script: "if ! cd /root; then exit 98; fi\nsystemctl restart nginx\n__bls_rc=$?",
      summary: "重启服务 nginx",
      risk: "write",
      state: "waiting",
      impact: "停止系统服务，访问会短暂中断",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval });

    expect(holder.querySelectorAll('[data-testid="agent-approval"]')).toHaveLength(1);
    expect(holder.querySelector('.extreme-core-step-approval [data-testid="agent-approval"]')).not.toBeNull();
    expect(holder.textContent).toContain("跳到待确认操作");

    // 首屏：操作 · 服务器 + 一行真实影响 + 单行命令预览；脚本包装仍在「查看命令与影响」里。
    expect(holder.textContent).toContain("重启服务 nginx");
    expect(holder.textContent).toContain("停止系统服务，访问会短暂中断");
    expect(holder.querySelector("[data-approval-command]")?.textContent).toContain("systemctl restart nginx");
    expect(approve).not.toHaveBeenCalled();

    const details = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("查看命令与影响"),
    );
    expect(details).toBeTruthy();
    await act(async () => details!.click());
    expect(holder.textContent).toContain("systemctl restart nginx");
    // cd 包装与内部标记在「实际执行脚本」里，默认收起。
    const debug = holder.querySelector<HTMLDetailsElement>('[data-testid="agent-approval"] details');
    expect(debug).toBeTruthy();
    expect(debug!.open).toBe(false);

    const allow = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("允许本次"),
    );
    expect(allow).toBeTruthy();
    await act(async () => allow!.click());
    expect(approve).toHaveBeenCalledWith(taskId, "call-0-0", true);
    // 确认送达后**确认条原地消失**：先显示「已批准」，真实执行事件到了才是「运行中」。
    expect(holder.querySelector('[data-testid="agent-approval"]')).toBeNull();
    expect(holder.textContent).toContain("已批准");
    await emitAgent({ ...approval, kind: "tool_started", state: "running" });
    expect(holder.textContent).toContain("运行中");
    expect(holder.textContent).not.toContain("已允许执行：重启服务 nginx · 正在执行");

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("执行中补一句交给正在跑的任务，不再被挡回", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-steer-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.90");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "查一下 nginx");
    const taskId = run.mock.calls[0][0].taskId;

    // 排队后改为立即补充也要保留引用，不能只发输入框的正文。
    const reference = "待核对的服务配置".repeat(40);
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: { getData: () => reference } });
    await act(async () => { holder.querySelector("textarea")!.dispatchEvent(paste); });
    expect(holder.querySelector(".extreme-draft-text-reference")).toBeTruthy();
    // 运行中再发一条：先进队列（不打断当前任务）。
    await submit(holder, "只看容器里的");
    await flushAgent();
    const queued = holder.querySelector<HTMLElement>("[data-queue-id]");
    expect(queued, "queued message").toBeTruthy();
    // 点队列项右侧的「补充并发送」才真正送进正在跑的任务。
    const steerItem = queued!.querySelector<HTMLButtonElement>(
      'button[aria-label="立即补充给当前任务"]',
    );
    expect(steerItem).toBeTruthy();
    const assistantsBefore = holder.querySelectorAll('[data-role="assistant"]').length;
    await act(async () => steerItem!.click());
    await flushAgent();
    expect(steer).toHaveBeenCalledWith(taskId, reference + "\n\n只看容器里的");
    expect(useExtremeStore.getState().messages.find(m => m.text === "只看容器里的")?.contextCards?.[0].text).toBe(reference);
    // 气泡立刻上屏；不再有"已更新当前任务"这类盖在对话末尾的系统提示条。
    expect(holder.textContent).toContain("只看容器里的");
    expect(holder.textContent).not.toContain("已更新当前任务：下一步开始前生效。");
    /*
     * 不等后端 `steer_applied`：点击那一刻就多出一条**占位**回复位，并明确显示
     * 「已补充给当前任务，等待当前步骤结束」——旧回合还可能在输出。
     */
    expect(holder.querySelectorAll('[data-role="assistant"]').length).toBe(assistantsBefore + 1);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(holder.textContent).toContain("已补充给当前任务，等待当前步骤结束");

    /*
     * 关键顺序：补充已发出但后端还没应用，旧回合的正文必须继续写进**原来的**
     * 气泡，绝不能跑到补充消息下面。
     */
    await emitAgent({ taskId, kind: "text_delta", content: "旧回合仍在输出" });
    await flushAgent();
    const bubbles = Array.from(holder.querySelectorAll('[data-role="assistant"]'));
    expect(bubbles[bubbles.length - 1].textContent).not.toContain("旧回合仍在输出");
    expect(bubbles[0].textContent).toContain("旧回合仍在输出");

    // 后端确认补充后才切换流目标：占位气泡显示「已应用，正在处理」。
    await emitAgent({ taskId, kind: "steer_applied", content: "只看容器里的" });
    await flushAgent();
    expect(holder.querySelectorAll('[data-role="assistant"]').length).toBe(assistantsBefore + 1);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(holder.textContent).toContain("已应用，正在处理");

    // 重复的 `steer_applied` 不能再造一条空气泡。
    await emitAgent({ taskId, kind: "steer_applied", content: "只看容器里的" });
    await flushAgent();
    expect(holder.querySelectorAll('[data-role="assistant"]').length).toBe(assistantsBefore + 1);

    // 收尾：后端确认终态，避免测试结束时还有运行中的卡片。
    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    steer.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("补充发送失败：占位气泡收回，旧回复继续按原顺序输出", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(false);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-steer-fail";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.91");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "查一下 nginx");
    const taskId = run.mock.calls[0][0].taskId;

    await submit(holder, "只看容器里的");
    await flushAgent();
    const queued = holder.querySelector<HTMLElement>("[data-queue-id]")!;
    const steerItem = queued.querySelector<HTMLButtonElement>(
      'button[aria-label="立即补充给当前任务"]',
    )!;
    const assistantsBefore = holder.querySelectorAll('[data-role="assistant"]').length;
    await act(async () => steerItem!.click());
    await flushAgent();

    // 后端拒绝（任务已结束）：占位回复被收回，用户气泡标出失败并可重新发送。
    expect(holder.querySelectorAll('[data-role="assistant"]').length).toBe(assistantsBefore);
    expect(holder.textContent).toContain("请检查当前任务状态后重发");
    const userBubble = Array.from(holder.querySelectorAll('[data-role="user"]')).find((node) =>
      node.textContent?.includes("只看容器里的"),
    );
    expect(userBubble?.textContent).toContain("重试");

    // 旧的流目标没有被切走：后续正文仍然写回原回复。
    await emitAgent({ taskId, kind: "text_delta", content: "失败后继续输出" });
    await flushAgent();
    const bubbles = Array.from(holder.querySelectorAll('[data-role="assistant"]'));
    expect(bubbles[bubbles.length - 1].textContent).toContain("失败后继续输出");

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    steer.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("等待确认时带附件的补充走队列，不会只把文字发给当前任务", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-approval-attach";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.92");
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().setAttachments(() => [
    {
      ...remoteAttachment(
        { name: "nginx.conf", path: "/etc/nginx/nginx.conf", size: 1200, kind: "file" },
        sessionId,
      ),
      state: "ready",
      text: "server { listen 80; }",
    },
  ]);
  const select = () =>
    holder.querySelector<HTMLInputElement>('input[aria-label="选择 nginx.conf"]')!;
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await act(async () => useExtremeStore.getState().openPane("attachments"));

    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;
    // 第一条消息不带附件；待确认期间再勾选，验证补充分支不会把附件丢掉。
    await act(async () => select().click());
    const approval = {
      taskId,
      kind: "approval_required",
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "systemctl restart nginx",
      script: "systemctl restart nginx",
      summary: "重启服务 nginx",
      risk: "write",
      state: "waiting",
      impact: "停止系统服务，访问会短暂中断",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval });

    expect(holder.querySelector("[data-send-mode]")).toBeNull();
    // 待确认期间输入带附件的补充：按普通运行分支的规则进队列，不能只发文字。
    await submit(holder, "先看看这个文件");
    await flushAgent();

    expect(steer).not.toHaveBeenCalled();
    expect(approve).not.toHaveBeenCalled();
    // 审批仍挂着（排队不会撤回待确认操作）。
    expect(holder.querySelector('[data-testid="agent-approval"]')).toBeTruthy();
    // 队列项保留文字与附件快照。
    const queued = useExtremeStore.getState().queuedSends;
    expect(queued).toHaveLength(1);
    expect(queued[0].text).toBe("先看看这个文件");
    expect(queued[0].attachments.map((item) => item.name)).toEqual(["nginx.conf"]);

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    // 队列是全局的：这条用例故意留了一条，必须清掉，别让下一条用例自动派发。
    useExtremeStore.setState({ queuedSends: [] });
    run.mockRestore();
    snap.mockRestore();
    steer.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("补充已接收但任务先结束：明确告知未生效，不留下无限等待的气泡", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-steer-ended";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.93");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "查一下 nginx");
    const taskId = run.mock.calls[0][0].taskId;
    await submit(holder, "只看容器里的");
    await flushAgent();
    const steerItem = holder
      .querySelector<HTMLElement>("[data-queue-id]")!
      .querySelector<HTMLButtonElement>('button[aria-label="立即补充给当前任务"]')!;
    const assistantsBefore = holder.querySelectorAll('[data-role="assistant"]').length;
    await act(async () => steerItem.click());
    await flushAgent();
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 240));
    });
    expect(holder.textContent).toContain("已补充给当前任务，等待当前步骤结束");

    // 任务在补充被消费前结束：气泡不能一直挂"等待"，要说明未生效。
    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
    expect(holder.textContent).not.toContain("已补充给当前任务，等待当前步骤结束");
    expect(holder.textContent).toContain("这条补充没有生效");
    expect(holder.querySelectorAll('[data-role="assistant"]').length).toBe(assistantsBefore + 1);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeStore.setState({ queuedSends: [] });
    run.mockRestore();
    snap.mockRestore();
    steer.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("状态查询失败时保留运行中的任务和待发送草稿", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-snapshot-error";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.90");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "检查服务");
    const taskId = run.mock.calls[0][0].taskId;
    snap.mockRejectedValue(new Error("snapshot unavailable"));
    await submit(holder, "继续检查");
    expect(run).toHaveBeenCalledTimes(1);
    expect(steer).not.toHaveBeenCalled();
    // 任务运行中再次发送：进入当前对话的补充队列，不丢内容也不起第二个任务。
    expect(useExtremeStore.getState().queuedSends.map((item) => item.text)).toEqual(["继续检查"]);
    expect(useExtremeStore.getState().draft).toBe("");
    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    steer.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("message timeline: one tick per user turn, hover preview, click jumps inside the chat", async () => {
  const store = useExtremeStore;
  const sessionId = "extreme-timeline-test";
  store.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.91");
  store.getState().ensureWorkspace();
  const messages = [
    { id: "u1", role: "user" as const, text: "第一问：查服务" },
    { id: "a1", role: "assistant" as const, text: "第一答：nginx 在跑。" },
    { id: "u2", role: "user" as const, text: "第二问：看磁盘" },
    { id: "a2", role: "assistant" as const, text: "第二答：磁盘还有 40%。" },
    { id: "u3", role: "user" as const, text: "第三问：看内存" },
    { id: "a3", role: "assistant" as const, text: "第三答：内存占用 62%。" },
  ];
  store.setState({ messages, draft: "" });

  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const scrollTo = vi.fn();
  const originalScrollTo = HTMLElement.prototype.scrollTo;
  HTMLElement.prototype.scrollTo = scrollTo as never;
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const ticks = Array.from(holder.querySelectorAll<HTMLButtonElement>('button[aria-label^="跳到第"]'));
    expect(ticks).toHaveLength(3);
    expect(ticks.map((tick) => tick.getAttribute("aria-label"))).toEqual([
      "跳到第 1 轮：第一问：查服务",
      "跳到第 2 轮：第二问：看磁盘",
      "跳到第 3 轮：第三问：看内存",
    ]);

    // 键盘聚焦立即出预览：问题 + 本轮回复摘要。
    await act(async () => ticks[2].focus());
    const preview = document.body.textContent ?? "";
    expect(preview).toContain("第三问：看内存");
    expect(preview).toContain("第三答：内存占用 62%。");

    // 点击只滚聊天容器（第三条 = 最后一轮，滚到底并恢复跟随）。
    await act(async () => ticks[2].click());
    expect(scrollTo).toHaveBeenCalled();
    expect(ticks[2].getAttribute("aria-current")).toBe("true");

    // 跳到历史轮次同样在聊天容器里滚，并把高亮切过去。
    await act(async () => ticks[0].click());
    expect(ticks[0].getAttribute("aria-current")).toBe("true");
    expect(ticks[2].getAttribute("aria-current")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    if (originalScrollTo) HTMLElement.prototype.scrollTo = originalScrollTo;
    else delete (HTMLElement.prototype as { scrollTo?: unknown }).scrollTo;
    store.getState().exit();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("shows the latest request context and the task totals in the usage popover", async () => {
  let finish!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () =>
      new Promise<AgentSnapshot>((resolve) => {
        finish = resolve;
      }),
  );
  const usage = {
    budget: 32768,
    used: 12500,
    report: { beforeTokens: 16000, afterTokens: 12500, slimmed: 2, folded: 1, droppedUnits: 1 },
    cumulative: { requests: 3, inputTokens: 40000, outputTokens: 1800 },
    breakdown: { system: 1500, history: 9000, tools: 2000 },
    goal: "查一下当前跑了哪些服务",
    toolCalls: 4,
  };
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(null);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-usage-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.90");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    expect(holder.querySelector('button[aria-label="上下文用量"]')).toBeTruthy();
    await submit(holder, "查一下当前跑了哪些服务");
    const taskId = run.mock.calls[0][0].taskId;
    await emitAgent({ taskId, kind: "context_usage", context: usage });
    await flushAgent();

    const trigger = holder.querySelector<HTMLButtonElement>('button[aria-label="上下文用量"]');
    expect(trigger).toBeTruthy();
    await act(async () => trigger!.click());

    // 菜单走 portal，挂在 document.body 上。
    const text = document.body.textContent ?? "";
    /*
     * 未压缩时圆环与明细总量取裁剪前的 16000，未发送部分单列一行（16000 - 12500 = 3500）。
     */
    expect(text).toContain("≈ 16,000 / 32,768 Token");
    expect(document.querySelectorAll(".context-meter__row")).toHaveLength(4);
    expect(text).toContain("本轮未发送3,500");
    expect(text).toContain("用户目标");
    expect(text).toContain("查一下当前跑了哪些服务");
    expect(text).toContain("本次材料");
    expect(text).toContain("工具调用 4 次");
    expect(text).toContain("上下文裁剪");
    expect(text).not.toContain("L1 瘦身");
    expect(text).toContain("本任务累计");
    expect(text).toContain("3 次请求");
    expect(text).toContain("输入 39K");

    const finalUsage = { ...usage, cumulative: {
      requests: 4, inputTokens: 40100, outputTokens: 1808,
      byModel: [
        { ...usage.cumulative, model: "test-model", estimated: true },
        { requests: 1, inputTokens: 100, outputTokens: 8, model: "test-model", estimated: false },
      ],
    } };
    const phase = useExtremeStore.getState().tasks[taskId]?.runtimePhase;
    await emitAgent({ taskId, kind: "model_usage", context: finalUsage });
    await flushAgent();
    expect(useExtremeStore.getState().taskUsage[taskId]).toEqual(finalUsage);
    expect(useExtremeStore.getState().tasks[taskId]?.runtimePhase).toBe(phase);
    await act(async () => finish(snapshot({ taskId, status: "success", content: "ok" })));
    await emitAgent({ taskId, kind: "finished", content: "ok", model: "test-model", context: finalUsage });
    await flushAgent();
    // 结束后仍保留最终用量。
    expect(useExtremeStore.getState().taskUsage[taskId]).toEqual(finalUsage);
    await act(async () => trigger!.click());
    const clickTool = async (label: string) => {
      const button = Array.from(document.querySelectorAll("button")).find(b => b.textContent?.trim() === label || b.getAttribute("aria-label") === label);
      expect(button, label).toBeTruthy();
      await act(async () => button!.click());
    };
    await clickTool("任务工具");
    await clickTool("模型用量");
    const panel = document.querySelector('[role="dialog"]')!;
    expect(panel.textContent).toContain("接口 Token 合计108");
    expect(panel.textContent).toContain("1 / 4 次回复");
    expect(panel.textContent).toContain("本地估算");
    expect(panel.querySelectorAll("article")).toHaveLength(1);
    expect(run).toHaveBeenCalledTimes(1);
  } finally {
    // 无论断言在哪一步失败，都让挂起的运行收尾并停掉 waitForAgentRun 轮询，避免跨用例泄漏。
    if (run.mock.calls.length > 0) {
      const pendingTaskId = run.mock.calls[0][0].taskId;
      await act(async () => finish(snapshot({ taskId: pendingTaskId, status: "success", content: "ok" })));
      await emitAgent({ taskId: pendingTaskId, kind: "finished", content: "ok", model: "test-model" });
      await flushAgent();
    }
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("批准后不追加停在「正在执行」的气泡，结论直接写入当前回复", async () => {
  let finish!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () =>
      new Promise<AgentSnapshot>((resolve) => {
        finish = resolve;
      }),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-approval-order";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.88");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;
    const approval = {
      taskId,
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "systemctl restart nginx",
      summary: "重启服务 nginx",
      risk: "write",
      state: "waiting",
      impact: "停止系统服务",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval, kind: "approval_required" });

    const allow = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("允许本次"),
    );
    expect(allow).toBeTruthy();
    await act(async () => allow!.click());
    await flushAgent();

    // 不再额外生成一条「已允许执行 · 正在执行」气泡。
    expect(
      useExtremeStore
        .getState()
        .messages.some((message) => message.text.includes("已允许执行")),
    ).toBe(false);

    // 后端开始执行（步骤转 running），正文直接写入当前回复。
    await emitAgent({ ...approval, kind: "tool_started", state: "running" });
    await emitAgent({ taskId, kind: "text_delta", content: "服务已重启。" });
    await flushAgent();

    const after = useExtremeStore.getState().messages;
    const conclusionAt = after.findIndex((message) => message.text.includes("服务已重启"));
    expect(conclusionAt).toBeGreaterThan(-1);
    expect(after[conclusionAt].text).toContain("服务已重启");

    await act(async () => finish(snapshot({ taskId, status: "success", content: "服务已重启。" })));
    await emitAgent({ taskId, kind: "finished", content: "服务已重启。", model: "test-model" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("拒绝执行：原地显示已拒绝，计划里的那一步同步标记，记录折成一行", async () => {
  // `aiAgentRun` 只负责"启动"：结束由 `finished` 事件驱动（否则流程卡在启动上）。
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-approval-deny-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.79");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "给 nginx 加一段访问日志");
    const taskId = run.mock.calls[0][0].taskId;

    const approval = {
      taskId,
      stepIndex: 0,
      callId: "call-0-0",
      tool: "write_file",
      path: "/etc/nginx/conf.d/ops-access.log.conf",
      command: "写入 /etc/nginx/conf.d/ops-access.log.conf",
      summary: "更新 Nginx 配置 ops-access.log.conf",
      risk: "danger",
      state: "waiting",
      impact: "新增 OPS 访问日志配置，校验通过后重载 Nginx",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval, kind: "approval_required" });

    const deny = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("拒绝执行"),
    );
    expect(deny).toBeTruthy();
    await act(async () => deny!.click());
    await flushAgent();

    expect(approve).toHaveBeenCalledWith(taskId, "call-0-0", false);
    // 拒绝送达后确认条原地消失，这一步标成「未执行」。
    expect(holder.querySelector('[data-testid="agent-approval"]')).toBeNull();
    expect(holder.textContent).toContain("未执行");
    expect(holder.textContent).not.toContain("已拒绝执行：更新 Nginx 配置 ops-access.log.conf · 此步骤未执行");

    // 后端把这步标成失败（拒绝 → fail_step），计划里同步。
    await emitAgent({
      ...approval,
      kind: "tool_finished",
      state: "failed",
      stderr: "用户拒绝执行这条命令",
    });
    const card = useExtremeStore.getState().tasks[taskId];
    expect(card.steps.find((step) => step.id === "agent-0")?.state).toBe("failed");

    // 这一轮结束：确认条折成一行记录（不再挂在输入框上方）。
    await emitAgent({ taskId, kind: "finished", content: "那我改成只检查配置。", model: "test-model" });
    await flushAgent();
    expect(holder.textContent).not.toContain("已拒绝执行：更新 Nginx 配置 ops-access.log.conf · 此步骤未执行");
    expect(
      holder.querySelector('[data-testid="agent-approval"]'),
    ).toBeNull();

    // 接着说话：用户气泡只有他自己打的字。
    await submit(holder, "改为只检查配置");
    await flushAgent();
    const userTexts = useExtremeStore
      .getState()
      .messages.filter((message) => message.role === "user")
      .map((message) => message.text);
    expect(userTexts).toEqual(["给 nginx 加一段访问日志", "改为只检查配置"]);

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("待确认时可以直接回「按你说的改 / 会影响什么 / 先别动」，由原任务处理", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-approval-reply-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.78");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "给 nginx 加一段访问日志");
    const taskId = run.mock.calls[0][0].taskId;

    const approval = {
      taskId,
      kind: "approval_required",
      stepIndex: 0,
      callId: "call-0-0",
      tool: "write_file",
      path: "/etc/nginx/conf.d/ops-access.log.conf",
      command: "写入 /etc/nginx/conf.d/ops-access.log.conf",
      summary: "更新 Nginx 配置 ops-access.log.conf",
      risk: "danger",
      state: "waiting",
      impact: "新增 OPS 访问日志配置，校验通过后重载 Nginx",
      backupPath: "/etc/nginx/conf.d/ops-access.log.conf.bls-bak.1",
      rollback:
        "cp -a '/etc/nginx/conf.d/ops-access.log.conf.bls-bak.1' '/etc/nginx/conf.d/ops-access.log.conf'",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval });

    // 首屏就两行：摘要 · 服务器、具体影响。
    expect(holder.textContent).toContain("更新 Nginx 配置 ops-access.log.conf");
    expect(holder.textContent).toContain("新增 OPS 访问日志配置，校验通过后重载 Nginx");

    // 「会影响什么」：待确认时发送进入补充队列，不新起一次运行，也不动审批。
    const runs = run.mock.calls.length;
    await submit(holder, "会影响什么");
    await flushAgent();
    expect(useExtremeStore.getState().queuedSends.map((item) => item.text)).toEqual([
      "会影响什么",
    ]);
    expect(approve).not.toHaveBeenCalled();
    expect(run.mock.calls.length).toBe(runs);
    // 这一步仍然挂着：卡片还在，等用户真正表态。
    expect(holder.querySelector('[data-testid="agent-approval"]')).not.toBeNull();

    // 「按你说的改」：同样进补充队列，是否批准仍由审批卡上的按钮表态。
    await submit(holder, "按你说的改");
    expect(useExtremeStore.getState().queuedSends.map((item) => item.text)).toEqual([
      "会影响什么",
      "按你说的改",
    ]);
    expect(approve).not.toHaveBeenCalled();

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

/** 快照里的一步（只写关心的字段，其余给默认值）。 */
function agentStep(overrides: Partial<AgentStep> = {}): AgentStep {
  return {
    index: 0,
    callId: "call-0-0",
    tool: "run_shell",
    path: null,
    risk: "read",
    state: "success",
    command: "uname -a",
    stdout: "",
    stderr: "",
    exitCode: 0,
    cwd: "/srv/app",
    truncated: false,
    backupPath: null,
    rollback: null,
    impact: null,
    elapsedMs: 12,
    ...overrides,
  };
}

it("Work 运行中归零时保留甲的历史详情和完成回执，返回全部仍在甲对话", async () => {
  const state = useExtremeStore.getState;
  const previous = state();
  const language = i18n.language;
  const taskId = "history-live-a";
  const sessionId = "history-session-a";
  const step = agentStep({ state: "running", exitCode: null, command: "fixture-a", summary: "甲的检查步骤" });
  const run = vi.spyOn(opsApi, "aiAgentRun").mockRejectedValue(new Error("unexpected run"));
  const resume = vi.spyOn(opsApi, "aiAgentResume").mockRejectedValue(new Error("unexpected resume"));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(false);
  vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(
    snapshot({ taskId, sessionId, server: "server-a", status: "running", steps: [step] }),
  );
  vi.spyOn(opsApi, "extremeTaskList").mockResolvedValue([]);
  vi.spyOn(opsApi, "aiAgentOperationList").mockResolvedValue([]);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const filter = (id: string) => holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-' + id + '"]')!;
  const history = () => document.querySelector<HTMLElement>('[role="dialog"][aria-label="任务历史"]')!;
  const openHistory = () => act(async () => holder.querySelector<HTMLButtonElement>('header [aria-label="任务历史"]')!.click());
  try {
    channels.clear();
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.setState({ tasks: {}, workspaces: [], workspaceId: null, historyOpen: false, railCollapsed: false });
    state().enter("srv-b", "server-b", "history-session-b");
    const ownerB = state().ensureWorkspace()!;
    state().pushMessage({ id: "user-b", role: "user", text: "检查乙任务" });
    state().upsertTask({
      id: "history-done-b", workspaceId: ownerB, serverId: "srv-b", server: "server-b", sessionId: "history-session-b",
      kind: "probe", title: "检查乙任务", goal: "检查乙任务", status: "done", result: "乙的完成回执",
      createdAt: 1, updatedAt: 2, steps: [], artifacts: [],
    });
    state().enter("srv-a", "server-a", sessionId);
    const ownerA = state().ensureWorkspace()!;
    state().pushMessage({ id: "user-a", role: "user", text: "检查甲任务", taskId });
    state().pushMessage({ id: "reply-a", role: "assistant", text: "" });
    await act(async () => root.render(<><AppTopBar/><ExtremeCoreView/></>));
    await flushAgent();
    expect(filter("active").textContent).toBe("运行中1");
    await act(async () => filter("active").click());
    await openHistory();
    const itemA = [...history().querySelectorAll<HTMLButtonElement>("ul li button")]
      .find(button => button.textContent?.includes("server-a"))!;
    expect(history().textContent).toContain("乙的完成回执");
    await act(async () => itemA.click());
    const detail = () => history().querySelector("section")!.textContent;
    expect(detail()).toContain("甲的检查步骤");
    expect(detail()).toContain("执行中");

    await emitAgent({ taskId, kind: "tool_finished", stepIndex: 0, callId: step.callId,
      state: "success", category: "executed", exitCode: 0, stdout: "sample-a" });
    await emitAgent({ taskId, kind: "finished", content: "甲的完成回执", model: "test-model",
      outcome: { level: "verified", reason: "已核对", evidence: ["#1 甲的完成依据"] } });
    await flushAgent();
    expect(filter("active").textContent).toBe("运行中0");
    expect(filter("active").getAttribute("aria-pressed")).toBe("true");
    expect(holder.textContent).toContain("暂无运行中的任务");
    expect(detail()).toContain("甲的检查步骤");
    expect(detail()).toContain("甲的完成依据");
    expect(detail()).not.toContain("乙的完成回执");
    expect(state().tasks[taskId]).toMatchObject({ status: "done", workspaceId: ownerA,
      steps: [{ state: "success", stdout: "sample-a" }] });

    await act(async () => history().querySelector<HTMLButtonElement>('[aria-label="关闭"]')!.click());
    await act(async () => filter("all").click());
    expect(state().workspaceId).toBe(ownerA);
    expect(holder.querySelector('[role="option"][aria-selected="true"]')?.textContent).toContain("检查甲任务");
    expect(holder.querySelector(".extreme-core-chat")?.textContent).toContain("甲的完成回执");
    expect(state().tasks["history-done-b"]).toMatchObject({ status: "done", workspaceId: ownerB, result: "乙的完成回执" });
    for (const spy of [run, resume, approve]) expect(spy).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(previous, true);
    channels.clear();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("重进时接回运行中的任务：进度、待确认都能恢复", async () => {
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(
    snapshot({
      taskId: "task-live",
      status: "running",
      sessionId: "extreme-reattach-live",
      cwd: "/srv/app",
      steps: [
        agentStep({ stdout: "Linux web-01 6.8\n" }),
        agentStep({
          index: 1,
          callId: "call-0-1",
          risk: "write",
          state: "waiting",
          command: "systemctl restart nginx",
          summary: "重启服务 nginx",
          impact: "停止系统服务",
          exitCode: null,
        }),
      ],
      pendingApproval: {
        callId: "call-0-1",
        stepIndex: 1,
        tool: "run_shell",
        risk: "write",
        command: "systemctl restart nginx",
        script: "if ! cd /srv/app; then exit 98; fi\nsystemctl restart nginx\n__bls_rc=$?",
        summary: "重启服务 nginx",
        impact: "停止系统服务",
        cwd: "/srv/app",
      },
    }),
  );
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-reattach-live";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.62");
  // 进入是欢迎态（懒创建）：先落一条对话，再模拟"上次留下的消息"。
  useExtremeStore.getState().ensureWorkspace();
  const store = useExtremeStore.getState();
  store.pushMessage({ id: "m-user", role: "user", text: "重启 nginx", taskId: "task-live" });
  store.pushMessage({ id: "m-reply", role: "assistant", text: "" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await flushAgent();

    const card = useExtremeStore.getState().tasks["task-live"];
    expect(card).toBeTruthy();
    expect(card.steps).toHaveLength(2);
    // 有一部在等确认：卡片必须是"等你确认"，不能显示成还在跑。
    expect(card.status).toBe("confirming");
    // 首屏有「摘要 · 服务器 + 影响」与命令预览，完整脚本仍在详情里。
    expect(holder.textContent).toContain("重启服务 nginx");
    expect(holder.textContent).toContain("停止系统服务");
    expect(holder.querySelector("[data-approval-command]")?.textContent).toContain("systemctl restart nginx");

    const allow = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("允许本次"),
    );
    expect(allow).toBeTruthy();
    await act(async () => allow!.click());
    expect(approve).toHaveBeenCalledWith("task-live", "call-0-1", true);

    await emitAgent({ taskId: "task-live", kind: "cancelled", message: "已停止" });
    await flushAgent();
    // 收尾后气泡有结论，不再停在"正在回答…"。
    expect(holder.textContent).toContain("已停止");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it.each(["重进", "继续执行", "更换连接", "并发恢复"])("%s 时按实际快照接回检查点，保留进度并恢复停止入口", async (scenario) => {
  const previous = useExtremeStore.getState();
  const taskId = "task-checkpoint-live";
  const sessionId = "ssh-new";
  const live = snapshot({
    taskId, status: "running", sessionId: scenario === "更换连接" ? "ssh-old" : sessionId,
    runtimePhase: "model_requesting",
    steps: [agentStep(), agentStep({ index: 1, callId: "second", command: "pwd" })],
  });
  const click = scenario === "继续执行" || scenario === "并发恢复";
  let pendingNulls = scenario === "并发恢复" ? 2 : click ? 1 : 0;
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async (id: string) => {
    if (id !== taskId) return null;
    if (pendingNulls > 0) {
      pendingNulls -= 1;
      return null;
    }
    return live;
  });
  const ssh = vi.spyOn(opsApi, "sshStatus").mockResolvedValue(true);
  const resume = vi.spyOn(opsApi, "aiAgentResume").mockRejectedValue(new Error("这条任务还在执行"));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  const state = useExtremeStore.getState;
  try {
    channels.clear();
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.setState({ tasks: {}, workspaces: [], workspaceId: null });
    state().enter("srv-recover", "server", sessionId);
    const workspaceId = state().ensureWorkspace()!;
    state().pushMessage({ id: "original", role: "user", text: "检查目录", taskId });
    state().pushMessage({ id: "recovered", role: "assistant", text: "", taskId,
      parts: [{ kind: "step", id: "first", taskId, stepIndex: 0 }] });
    state().upsertTask({
      id: taskId, workspaceId, serverId: "srv-recover", server: "server", sessionId, source: "agent",
      kind: "probe", title: "检查目录", goal: "检查目录", status: "interrupted", result: "",
      createdAt: 1, updatedAt: 2, artifacts: [],
      steps: [{ id: "agent-0", kind: "tool", title: "检查", detail: "", sourceTool: "run_shell", state: "success" }],
    });
    await act(async () => root.render(<ExtremeCoreView />));
    await flushAgent();
    const button = () => [...holder.querySelectorAll("button")].find(item => item.textContent?.trim() === "继续执行");
    if (click) {
      expect(button()).toBeTruthy();
      await act(async () => button()!.click());
      await flushAgent();
    }
    expect(resume).toHaveBeenCalledTimes(scenario === "并发恢复" ? 1 : 0);
    expect(state().tasks[taskId].status).toBe("running");
    expect(button()).toBeUndefined();
    expect(holder.querySelector('button[aria-label="停止"]')).toBeTruthy();
    expect(holder.textContent).not.toContain("这条任务还在执行");
    expect(state().messages.filter(m => m.role === "assistant")).toHaveLength(1);
    expect(state().messages.find(m => m.id === "recovered")?.parts?.filter(p => p.kind === "step")).toHaveLength(2);
    if (scenario === "更换连接") expect(holder.textContent).toContain("任务仍在原连接上运行");
    await emitAgent({ taskId, kind: "finished", content: "目录已核对" });
    await flushAgent();
    expect(state().tasks[taskId].status).toBe("done");
    expect(holder.querySelector('button[aria-label="停止"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(previous);
    snap.mockRestore(); resume.mockRestore(); ssh.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("重进时实时完成早于旧快照返回，卡片不会重新变成执行中", async () => {
  const taskId = "task-reattach-race";
  const sessionId = "extreme-reattach-race";
  let resolveSnapshot!: (value: AgentSnapshot) => void;
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockReturnValue(
    new Promise<AgentSnapshot>((resolve) => { resolveSnapshot = resolve; }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  channels.clear();
  useExtremeStore.getState().enter("server-race", "server", sessionId, "203.0.113.63");
  useExtremeStore.getState().ensureWorkspace();
  const store = useExtremeStore.getState();
  store.pushMessage({ id: "race-user", role: "user", text: "查看所有服务", taskId });
  store.pushMessage({ id: "race-reply", role: "assistant", text: "" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await flushAgent();
    expect(snap).toHaveBeenCalledWith(taskId);
    await emitAgent({ taskId, kind: "finished", content: "服务正常。", model: "test-model" });
    expect(useExtremeStore.getState().tasks[taskId]?.status).toBe("done");
    await act(async () => resolveSnapshot(snapshot({ taskId, sessionId, status: "running", steps: [] })));
    await flushAgent();
    expect(useExtremeStore.getState().tasks[taskId]?.status).toBe("done");
    expect(useExtremeStore.getState().messages.find((m) => m.id === "race-reply")?.text).toContain("服务正常");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
  }
});

it("重进时发现任务已结束：补上结论与卡片", async () => {
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(
    snapshot({
      taskId: "task-done",
      status: "success",
      sessionId: "extreme-reattach-done",
      model: "test-model",
      content: "机器正常，nginx 在跑。",
      cwd: "/srv/app",
      steps: [agentStep({ stdout: "Linux web-01 6.8\n" })],
    }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-reattach-done";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.63");
  useExtremeStore.getState().ensureWorkspace();
  const store = useExtremeStore.getState();
  store.pushMessage({ id: "m-user", role: "user", text: "看看这台机器", taskId: "task-done" });
  store.pushMessage({ id: "m-reply", role: "assistant", text: "" });
  store.pushMessage({ id: "m-later-user", role: "user", text: "后来问的问题" });
  store.pushMessage({ id: "m-later-reply", role: "assistant", text: "后来问题的回答" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await flushAgent();

    const card = useExtremeStore.getState().tasks["task-done"];
    expect(card.status).toBe("done");
    expect(card.steps).toHaveLength(1);
    // 重进后恢复结论和已完成的工具记录。
    expect(holder.textContent).toContain("机器正常，nginx 在跑。");
    expect(useExtremeStore.getState().messages.find((message) => message.id === "m-reply")?.text).toContain("机器正常");
    expect(useExtremeStore.getState().messages.find((message) => message.id === "m-later-reply")?.text).toBe("后来问题的回答");
    expect(holder.querySelector("[data-turn-receipt]")?.textContent).toContain("处理过程");
    const activity = holder.querySelector<HTMLButtonElement>("[data-turn-receipt] button")!;
    expect(activity.textContent).toContain("1 个操作");
    await act(async () => activity.click());
    expect(activity.textContent).toContain("1 项成功");
    expect(holder.textContent).not.toContain("工具调用 ·");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("新建任务选择服务器后创建空白对话", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-new-task";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  const previousServers = useDomainStore.getState().servers;
  useDomainStore.setState({ servers: [{ ...emptyServer(), id: `server-${sessionId}`, name: "server", host: "203.0.113.71" }] });
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.71");
  /*
   * 新建任务现在"先连接、成功后才进入"：给这条服务器一条**真实存活**的会话，
   * 复用路径才会直接进入，而不是尝试真的建连（jsdom 里没有 SSH）。
   */
  useSessionStore.getState().register({
    sessionId,
    tabId: `extreme:${sessionId}`,
    title: "server",
    subtitle: "203.0.113.71:22",
    serverId: `server-${sessionId}`,
  });
  useSessionStore.getState().setStatus(sessionId, "connected");
  const liveSession = vi.spyOn(opsApi, "sshStatus").mockResolvedValue(true);
  // 先有一条消息，才不是"本来就在欢迎态"。
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().pushMessage({ id: "m-1", role: "user", text: "看看这台机器" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const before = useExtremeStore.getState().workspaceId;
    expect(holder.textContent).not.toContain("选择本机文件夹（可选）");

    await expandRail(holder);
    const create = Array.from(holder.querySelectorAll<HTMLButtonElement>(".extreme-core-task-rail button")).find((button) =>
      button.textContent?.trim() === "新聊天",
    );
    expect(create).toBeTruthy();
    await act(async () => create!.click());

    expect(useExtremeStore.getState().workspaceId).toBe(before);
    const page = holder.querySelector<HTMLElement>('[role="region"][aria-label="新建任务"]')!;
    const list = page.querySelector<HTMLElement>('aside[aria-label="选择服务器"]')!;
    const details = page.querySelector<HTMLElement>('section')!;
    expect(list.classList.contains("settings-navigation")).toBe(true);
    expect(page.querySelector('button[aria-label="返回对话"]')).toBeNull();
    const serverOption = Array.from(list.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("root@203.0.113.71:22"),
    );
    expect(serverOption).toBeTruthy();
    const addServer = Array.from(list.querySelectorAll("button")).find((button) =>
      button.textContent?.trim() === i18n.t("Add server"),
    );
    await act(async () => addServer!.click());
    expect(details.querySelector("form")).not.toBeNull();
    await act(async () => serverOption!.click());
    expect(useExtremeStore.getState().workspaceId).toBe(before);
    expect(details.textContent).toContain("203.0.113.71");
    const confirm = Array.from(details.querySelectorAll("button")).find((button) =>
      button.textContent?.trim() === "新建任务",
    );
    await act(async () => confirm!.click());

    const after = useExtremeStore.getState();
    // 新任务当场分配 id、对话清空、进入欢迎态。
    expect(after.workspaceId).not.toBe(before);
    expect(after.messages).toHaveLength(0);
    expect(holder.textContent).toContain("选择本机文件夹（可选）");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useSessionStore.getState().remove(sessionId);
    useDomainStore.setState({ servers: previousServers });
    liveSession.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("点击错误条的重试会先恢复断开的 SSH，再用新会话提交原问题", async () => {
  const server = { ...emptyServer(), id: "retry-server", name: "retry", host: "203.0.113.82", port: 22 };
  const oldSession = "retry-disconnected";
  const previousServers = useDomainStore.getState().servers;
  const language = i18n.language;
  const run = vi.spyOn(opsApi, "aiAgentRun")
    .mockRejectedValueOnce({ stage: "ai", message: "SSH 会话已断开" })
    .mockImplementation(async ({ taskId }) => snapshot({ taskId, status: "success", content: "检查完成" }));
  const status = vi.spyOn(opsApi, "sshStatus").mockImplementation(async (id) => id !== oldSession);
  const connect = vi.spyOn(opsApi, "sshConnectMonitor")
    .mockRejectedValueOnce(new Error("暂时无法连接"))
    .mockImplementation(async ({ sessionId }) => ({
      status: "connected", session_id: sessionId, host: server.host, port: server.port,
      fingerprint: "SHA256:test", fingerprint_type: "ssh-ed25519",
    }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  await i18n.changeLanguage("zh-CN");
  useDomainStore.setState({ servers: [server] });
  useExtremeStore.getState().enter(server.id, server.name, oldSession, server.host);
  const retryButton = () => Array.from(holder.querySelectorAll("button")).find(
    (button) => button.textContent?.trim() === "重试",
  )!;
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看看这台机器");
    await flushAgent();
    const owner = useExtremeStore.getState().workspaceId;
    const input = holder.querySelector<HTMLTextAreaElement>("[data-extreme-composer] textarea")!;
    expect(input.disabled).toBe(true);
    expect(holder.querySelector('[data-server-status="reconnecting"]')).toBeTruthy();
    expect(holder.querySelector('[role="switch"][aria-label="自动重连"]')).toBeNull();
    const cancel = Array.from(holder.querySelectorAll("button")).find(button => button.textContent === "取消重连")!;
    await act(async () => cancel.click());
    expect(holder.querySelector('[data-server-status="reconnecting"]')).toBeNull();
    expect(input.disabled).toBe(false);
    expect(connect).not.toHaveBeenCalled();
    expect(retryButton()).toBeTruthy();
    const disconnected = holder.querySelector('[data-testid="server-connection-popover"]');
    expect(disconnected?.getAttribute("data-state")).toBe("disconnected");
    expect(disconnected?.textContent).toContain("重新连接");

    await act(async () => retryButton().click());
    expect(holder.textContent).toContain("暂时无法连接");
    expect(run).toHaveBeenCalledTimes(1);

    await act(async () => retryButton().click());
    await flushAgent();
    expect(connect).toHaveBeenCalledTimes(2);
    expect(run).toHaveBeenCalledTimes(2);
    const retried = run.mock.calls[1][0];
    expect(retried).toMatchObject({
      workspaceId: owner, serverId: server.id, sessionId: connect.mock.calls[1][0].sessionId,
    });
    expect(retried.sessionId).not.toBe(oldSession);
    const retriedMessages = retried.messages;
    expect(retriedMessages[retriedMessages.length - 1]).toMatchObject({ role: "user", content: "看看这台机器" });
    expect(useExtremeStore.getState().messages.filter((message) => message.role === "user")).toHaveLength(1);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    for (const [request] of connect.mock.calls) useSessionStore.getState().remove(request.sessionId);
    useDomainStore.setState({ servers: previousServers });
    run.mockRestore();
    connect.mockRestore();
    status.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("中断只显示一个重试入口，点击及输入继续都沿用原计划并接收提前到达的事件", async () => {
  const previous = useExtremeStore.getState();
  const language = i18n.language;
  const sessionId = "resume-session";
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(async ({ taskId }) =>
    snapshot({ taskId, sessionId, status: "running" }));
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async (taskId) =>
    snapshot({ taskId, sessionId, status: "running" }));
  const ssh = vi.spyOn(opsApi, "sshStatus").mockResolvedValue(true);
  const plan = {
    understanding: "检查自定义服务", summary: "核对后汇总", prerequisites: [],
    revision: 1, createdAt: 1, updatedAt: 1,
    steps: [
      { id: "s1", title: "读取状态", action: "读取", verify: "已读取", kind: "probe", state: "done" },
      { id: "s2", title: "检查运行目录", action: "核对", verify: "已核对", kind: "probe", state: "pending" },
    ],
  };
  const resume = vi.spyOn(opsApi, "aiAgentResume")
    .mockImplementationOnce(async ({ taskId }) => {
      channels.emit("agent-event", { taskId, kind: "tool_started", stepIndex: 1, callId: "next",
        planStepId: "s2", tool: "run_shell", command: "pwd", risk: "read", state: "running" });
      return snapshot({ taskId, sessionId, status: "running", steps: [agentStep({ planStepId: "s1" })] });
    })
    .mockImplementationOnce(async ({ taskId }) => snapshot({ taskId, sessionId, content: "已核对运行目录",
      plan: { ...plan, updatedAt: 3, steps: plan.steps.map((step) => ({ ...step, state: "done" })) } }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    channels.clear();
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.setState({ tasks: {}, workspaces: [], workspaceId: null });
    useExtremeStore.getState().enter("srv-resume", "server", sessionId);
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "检查自定义服务");
    const taskId = run.mock.calls[0][0].taskId;
    await emitAgent({ taskId, kind: "plan_updated", plan });
    await emitAgent({ taskId, kind: "tool_started", stepIndex: 0, callId: "call-0-0",
      planStepId: "s1", tool: "run_shell", command: "uname -a", risk: "read", state: "success" });
    await emitAgent({ taskId, kind: "failed", message: "无法连接到模型服务：error sending request for url (https://test.invalid)" });
    await flushAgent();
    const retry = () => holder.querySelector<HTMLButtonElement>('[data-testid="extreme-message-interrupted"] button')!;
    expect(retry().textContent).toBe("重试");
    expect(holder.textContent).not.toContain("test.invalid");
    expect(holder.textContent).toContain("还有 1 步未完成");
    expect(holder.querySelector('[data-testid="extreme-plan-incomplete"]')).toBeNull();
    snap.mockResolvedValueOnce(snapshot({ taskId, sessionId, status: "failed" }));
    await act(async () => { retry().click(); retry().click(); });
    await flushAgent();
    expect(resume).toHaveBeenCalledTimes(1);
    expect(resume.mock.calls[0][0]).toMatchObject({ taskId, sessionId, serverId: "srv-resume", planRequired: true, plan });
    expect(useExtremeStore.getState().tasks[taskId].status).toBe("running");
    expect(useExtremeStore.getState().tasks[taskId].steps).toHaveLength(2);
    await emitAgent({ taskId, kind: "failed", message: "HTTP 402: Insufficient Balance" });
    await flushAgent();
    expect(holder.textContent).toContain("余额不足");
    expect(holder.querySelectorAll('[data-testid="extreme-message-interrupted"]')).toHaveLength(1);
    snap.mockResolvedValueOnce(snapshot({ taskId, sessionId, status: "failed" }));
    await submit(holder, "继续我未完成任务");
    await flushAgent();
    expect(resume).toHaveBeenCalledTimes(2);
    expect(run).toHaveBeenCalledTimes(1);
    expect(useExtremeStore.getState().tasks[taskId].status).toBe("done");
    expect(holder.textContent).toContain("已核对运行目录");
    expect(holder.textContent).not.toContain("从检查点继续：");
    expect(holder.querySelector('[data-testid="extreme-message-interrupted"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(previous);
    run.mockRestore(); snap.mockRestore(); resume.mockRestore(); ssh.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it.each(["重试", "再试一次", "retry"])("输入 %s 原样发送，不重放旧请求", async (text) => {
  let finishSecond!: (value: AgentSnapshot) => void;
  const run = vi
    .spyOn(opsApi, "aiAgentRun")
    .mockRejectedValueOnce({ stage: "ai", message: "模型超时" })
    .mockImplementationOnce(
      () =>
        new Promise<AgentSnapshot>((resolve) => {
          finishSecond = resolve;
        }),
    );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = `extreme-retry-test-${text}`;
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.81");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看看这台机器");
    await flushAgent();
    expect(
      useExtremeStore.getState().messages.filter((message) => message.role === "user"),
    ).toHaveLength(1);
    expect(holder.textContent).toContain("模型超时");

    await submit(holder, text);
    await flushAgent();

    const users = useExtremeStore.getState().messages.filter((message) => message.role === "user");
    // 「重试」自己上屏；原提问不再重复出现一条。
    expect(users).toHaveLength(2);
    expect(users[1].text).toBe(text);
    // 输入框清空。
    expect(holder.querySelector("textarea")!.value).toBe("");
    // 新消息保留当前会话，原文作为新一轮请求。
    expect(run).toHaveBeenCalledTimes(2);
    const second = run.mock.calls[1][0];
    const sent = second.messages;
    expect(sent[sent.length - 1]).toMatchObject({ role: "user", content: text });
    expect(second.sessionId).toBe(sessionId);
    expect(second.server).toBe("server");
    const retryTaskId = users[1].taskId;
    expect(retryTaskId).toBeTruthy();
    const retrying = useExtremeStore.getState().tasks[retryTaskId!];
    expect(retrying?.status).toBe("running");
    expect(retrying?.result).not.toContain("正在重试");

    // 收尾：让第二次运行正常结束，复位 in-flight 标记。
    const taskId = second.taskId;
    await act(async () =>
      finishSecond(snapshot({ taskId, status: "success", content: "好了" })),
    );
    await emitAgent({ taskId, kind: "finished", content: "好了", model: "test-model" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("执行中重复提交「重试」：同一 tick 第二次被同步锁拦截，只重试一次并提示稍候", async () => {
  let finishRetry!: (value: AgentSnapshot) => void;
  const run = vi
    .spyOn(opsApi, "aiAgentRun")
    // 先失败一次，让「重试」有明确目标。
    .mockRejectedValueOnce({ stage: "ai", message: "模型超时" })
    .mockImplementationOnce(
      () =>
        new Promise<AgentSnapshot>((resolve) => {
          finishRetry = resolve;
        }),
    );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-retry-busy";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.82");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看看这台机器");
    await flushAgent();
    expect(run).toHaveBeenCalledTimes(1);

    const textarea = holder.querySelector("textarea")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        textarea,
        "重试",
      );
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    /*
     * 同一 tick 连按两次回车：第一次受理，第二次必须被挡掉
     * （`asking` 的 state 还没更新，靠同步的 in-flight 标记兜住）。
     */
    await act(async () => {
      textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    await flushAgent();

    // 失败那次 + 一次重试 = 2；同一 tick 的第二次提交被同步锁直接拦下，不重入也不入队。
    expect(run).toHaveBeenCalledTimes(2);
    // 「重试」只出现一条气泡（被挡下的那次不重复上屏）。
    const retryBubbles = useExtremeStore.getState().messages.filter(
      (message) => message.role === "user" && message.text === "重试",
    );
    expect(retryBubbles).toHaveLength(1);
    expect(
      useExtremeStore.getState().queuedSends.filter((item) => item.text === "重试"),
    ).toHaveLength(0);
    expect(useExtremeStore.getState().notice).toContain("上一条消息正在发送：请稍候。");

    // 收尾。
    const taskId = run.mock.calls[1][0].taskId;
    await act(async () => finishRetry(snapshot({ taskId, status: "success", content: "完成" })));
    await emitAgent({ taskId, kind: "finished", content: "完成", model: "test-model" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("A 执行中切到 B：B 是空白对话，A 的事件不会画到 B", async () => {
  let finishA!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () =>
      new Promise<AgentSnapshot>((resolve) => {
        finishA = resolve;
      }),
  );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore
    .getState()
    .enter("srv-a", "生产", "extreme-switch-a", "root@10.0.0.1:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看看 A");
    const taskA = run.mock.calls[0][0].taskId;
    const workspaceA = useExtremeStore.getState().workspaceId!;

    // 切到另一台服务器：应当是一条**空白**对话，看不到 A 的内容。
    await act(async () => {
      useExtremeStore.getState().enter("srv-b", "测试", "extreme-switch-b", "root@10.0.0.2:22");
    });
    expect(useExtremeStore.getState().messages).toHaveLength(0);
    // 左栏会列出所有服务器的对话（这是要的），所以只看**对话区**。
    const thread = () => holder.querySelector(".extreme-core-main")!;
    expect(thread().textContent).not.toContain("看看 A");
    expect(useExtremeStore.getState().workspaceId).not.toBe(workspaceA);

    // A 的任务继续在后台推进：事件只能落到 A。
    await emitAgent({
      taskId: taskA,
      kind: "tool_started",
      stepIndex: 0,
      tool: "run_shell",
      command: "uname -a",
      risk: "read",
      state: "running",
      cwd: "/root",
    });
    await emitAgent({
      taskId: taskA,
      kind: "tool_finished",
      stepIndex: 0,
      state: "success",
      stdout: "Linux web-a 6.8\n",
      exitCode: 0,
      cwd: "/srv",
    });
    await emitAgent({
      taskId: taskA,
      kind: "finished",
      content: "A 完成了",
      model: "test-model",
      cwd: "/srv",
    });

    // B 的对话区里不能出现 A 的任何东西。
    expect(thread().textContent).not.toContain("uname -a");
    expect(thread().textContent).not.toContain("A 完成了");
    const entryA = useExtremeStore.getState().workspaces.find((entry) => entry.id === workspaceA)!;
    expect(entryA.messages.some((message) => message.text === "A 完成了")).toBe(true);
    expect(useExtremeStore.getState().tasks[taskA].workspaceId).toBe(workspaceA);

    // 切回 A：对话、结论、任务卡都回来了。
    await act(async () => {
      useExtremeStore.getState().openWorkspace(workspaceA);
    });
    expect(useExtremeStore.getState().workspaceId).toBe(workspaceA);
    expect(thread().textContent).toContain("看看 A");
    expect(thread().textContent).toContain("A 完成了");
    expect(useExtremeStore.getState().tasks[taskA].workspaceId).toBe(workspaceA);

    await act(async () =>
      finishA(snapshot({ taskId: taskA, status: "success", content: "A 完成了" })),
    );
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("重试只重跑当前对话的失败任务，不会去重跑另一台服务器的", async () => {
  let finish!: (value: AgentSnapshot) => void;
  const run = vi
    .spyOn(opsApi, "aiAgentRun")
    // A 与 B 各失败一次，第三次（重试）挂起以便断言。
    .mockRejectedValueOnce({ stage: "ai", message: "模型超时" })
    .mockRejectedValueOnce({ stage: "ai", message: "模型超时" })
    .mockImplementationOnce(
      () =>
        new Promise<AgentSnapshot>((resolve) => {
          finish = resolve;
        }),
    );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  const ssh = vi.spyOn(opsApi, "sshStatus").mockResolvedValue(true);
  const previousServers = useDomainStore.getState().servers;
  useDomainStore.setState({
    servers: [
      { ...emptyServer(), id: "srv-a", name: "生产", host: "10.0.0.1" },
      { ...emptyServer(), id: "srv-b", name: "测试", host: "10.0.0.2" },
    ],
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-a", "生产", "retry-scope-a", "root@10.0.0.1:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "A 的问题");
    await flushAgent();

    // 切到另一台，也失败一次。
    await act(async () => {
      useExtremeStore.getState().enter("srv-b", "测试", "retry-scope-b", "root@10.0.0.2:22");
    });
    await submit(holder, "B 的问题");
    await flushAgent();
    expect(run).toHaveBeenCalledTimes(2);

    const retry = Array.from(holder.querySelectorAll("button")).find(button => button.textContent?.trim() === "重试");
    expect(retry).toBeTruthy();
    await act(async () => retry!.click());
    await flushAgent();

    // 第三次请求发的是 **B 的问题**，不是 A 的。
    expect(run).toHaveBeenCalledTimes(3);
    const third = run.mock.calls[2][0];
    const sent = third.messages;
    expect(sent[sent.length - 1]).toMatchObject({ role: "user", content: "B 的问题" });
    expect(third.sessionId).toBe("retry-scope-b");

    const taskId = third.taskId;
    await act(async () => finish(snapshot({ taskId, status: "success", content: "完成" })));
    await emitAgent({ taskId, kind: "finished", content: "完成", model: "test-model" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useDomainStore.setState({ servers: previousServers });
    ssh.mockRestore();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("审批时问「会影响什么」：先回答，不代替用户确认", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi.spyOn(opsApi, "aiAgentApprove").mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-ask", "生产", "extreme-ask", "root@10.0.0.9:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;
    const approvalEvent = {
      taskId,
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "systemctl restart nginx",
      summary: "重启 nginx",
      risk: "write",
      state: "waiting",
      impact: "停止系统服务",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approvalEvent, kind: "tool_started" });
    await emitAgent({ ...approvalEvent, kind: "approval_required" });

    await submit(holder, "会影响什么");
    await flushAgent();

    // 用卡片上的事实回答；确认条还在，也没替用户点允许。
    expect(holder.textContent).toContain("停止系统服务");
    expect(holder.textContent).toContain("等待你的确认");
    expect(approve).not.toHaveBeenCalled();
    expect(run).toHaveBeenCalledTimes(1);

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("审批请求发送失败：确认条保留，用户还能再处理", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  const approve = vi
    .spyOn(opsApi, "aiAgentApprove")
    .mockRejectedValue({ stage: "io", message: "连接断开" });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-approve-fail", "生产", "extreme-af", "root@10.0.0.10:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;
    const approvalEvent = {
      taskId,
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      command: "systemctl restart nginx",
      summary: "重启 nginx",
      risk: "write",
      state: "waiting",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approvalEvent, kind: "tool_started" });
    await emitAgent({ ...approvalEvent, kind: "approval_required" });

    const allow = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("允许本次"),
    );
    await act(async () => allow!.click());
    await flushAgent();

    // 送达失败：确认条**还在**、按钮还能再点，原因写在条上。
    expect(approve).toHaveBeenCalledTimes(1);
    expect(holder.textContent).toContain("没有送达服务器");
    expect(holder.textContent).toContain("可以再试一次");
    expect(holder.querySelector('[data-testid="agent-approval"]')?.getAttribute("data-phase")).toBe(
      "failed",
    );
    const retryAllow = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("允许本次"),
    );
    expect(retryAllow).toBeTruthy();

    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    approve.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("停止是两阶段：先「正在停止」，后端确认后才「已停止」；停止中发消息不动执行", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  const cancel = vi
    .spyOn(opsApi, "aiChatCancel")
    .mockRejectedValueOnce(new Error("IPC unavailable"))
    .mockResolvedValue(true);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-stop", "生产", "extreme-stop", "root@10.0.0.11:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看看这台机器");
    const taskId = run.mock.calls[0][0].taskId;
    await emitAgent({
      taskId,
      kind: "tool_started",
      stepIndex: 0,
      tool: "run_shell",
      command: "uname -a",
      risk: "read",
      state: "running",
      cwd: "/root",
    });

    /*
     * 全页只有 Prompt Bar 右下角一个停止键（发送键的执行态）。
     * 状态行不再摆按钮 —— 那里只说明进度。
     */
    expect(
      Array.from(holder.querySelectorAll("button")).filter(
        (button) => button.textContent?.trim() === "停止",
      ),
    ).toHaveLength(0);
    const stop = () =>
      holder
        .querySelector<HTMLButtonElement>('button[aria-label="停止"], button[aria-label="Stop"]')!
        .click();
    await act(async () => stop());
    expect(holder.textContent).toContain("停止请求未能确认");
    expect(holder.textContent).not.toContain("正在停止…");
    await act(async () => stop());
    await flushAgent();
    expect(cancel).toHaveBeenCalledTimes(2);
    expect(cancel).toHaveBeenCalledWith(taskId);
    expect(holder.textContent).toContain("正在停止…");
    expect(holder.textContent).not.toContain("已停止");

    // 停止过程中继续输入：消息不受理、草稿留着、不重复启动。
    const textarea = holder.querySelector("textarea")!;
    const setValue = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!
      .set!;
    await act(async () => {
      setValue.call(textarea, "再补一句");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    await flushAgent();
    expect(textarea.value).toBe("再补一句");
    expect(run).toHaveBeenCalledTimes(1);
    expect(holder.textContent).toContain("停止完成后这条消息才能发送");

    // 后端确认终态：这时才显示"已停止"。
    await emitAgent({ taskId, kind: "cancelled", message: "已停止" });
    await flushAgent();
    expect(holder.textContent).toContain("已停止");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    cancel.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("部署计划执行中：停止入口同样只有 Prompt Bar 一个，状态行只说进度", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-plan-stop", "生产", "extreme-plan-stop", "root@10.0.0.31:22");
  const workspaceId = useExtremeStore.getState().ensureWorkspace()!;
  useExtremeStore.getState().pushMessage({ id: "m-plan", role: "user", text: "部署一下" });
  // 计划在跑：这是本地循环，没有任务卡，只有 `executing`。
  useExtremeStore.getState().setExecutingFor(workspaceId, true);
  try {
    await act(async () => root.render(<ExtremeCoreView />));

    // 状态行说进度，不放按钮。
    expect(holder.textContent).toContain("正在执行部署计划");
    expect(
      Array.from(holder.querySelectorAll("button")).filter(
        (button) => button.textContent?.trim() === "停止",
      ),
    ).toHaveLength(0);

    // 整个页面只有 Prompt Bar 那一个停止键。
    const stops = holder.querySelectorAll<HTMLButtonElement>(
      'button[aria-label="停止"], button[aria-label="Stop"]',
    );
    expect(stops).toHaveLength(1);
    await act(async () => stops[0].click());
    // 点了之后：状态行改为"正在停止"，按钮不再重复提交（连点无害）。
    expect(holder.textContent).toContain("正在停止");
    await act(async () => stops[0].click());
    expect(holder.textContent).toContain("当前步骤结束后不会再继续");
  } finally {
    useExtremeStore.getState().setExecutingFor(workspaceId, false);
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("已有草稿时编辑旧消息：不覆盖草稿，并说明原因", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-edit", "生产", "extreme-edit", "root@10.0.0.12:22");
  const store = useExtremeStore.getState();
  store.pushMessage({ id: "m-old", role: "user", text: "旧的问题" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const textarea = holder.querySelector("textarea")!;
    const setValue = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!
      .set!;
    await act(async () => {
      setValue.call(textarea, "写到一半的草稿");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });

    // 消息操作条：自己的气泡下有「复制 / 编辑」两个图标按钮。
    const edit = holder.querySelector<HTMLButtonElement>(
      '[data-role="user"] button[aria-label="编辑"]',
    );
    expect(edit).toBeTruthy();
    await act(async () => edit!.click());

    // 草稿没被 "旧的问题" 顶掉，并且说清了为什么。
    expect(textarea.value).toBe("写到一半的草稿");
    expect(holder.textContent).toContain("还有未发送的草稿");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("右栏按标签页工作：固定入口开标签，收起再开复原，换会话记住各自的标签", async () => {
  /*
   * 窗口尺寸一律不许改：以前打开右栏会把外框往右扩一段，用户看到的是
   * "窗口自己变宽"，收起再开还会和实际宽度对不上。现在宽度在窗口内自适应。
   */
  const widen = vi
    .spyOn(opsApi, "extremePanelWiden")
    .mockResolvedValue({ widened: false, added: 0, reason: "内部按分栏显示" });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-panel", "生产", "extreme-panel", "root@10.0.0.20:22");
  const firstWorkspace = useExtremeStore.getState().ensureWorkspace()!;
  // 这个用例验证“从固定入口打开”：先确保右栏是收起的初始状态。
  useExtremeStore.getState().setPaneView("hidden");
  useExtremeStore.getState().pushMessage({ id: "m-1", role: "user", text: "看看日志" });
  try {
    await act(async () =>
      root.render(
        <>
          <AppTopBar />
          <ExtremeCoreView />
        </>,
      ),
    );
    const open = () => holder.querySelector<HTMLButtonElement>('button[aria-label="远程工作区"]')!;
    expect(open()).toBeTruthy();
    await act(async () => open().click());
    expect(widen).not.toHaveBeenCalled();

    // 浏览器式标签：打开时只显示当前对话已有/按需打开的标签。
    const tab = (label: string) =>
      Array.from(holder.querySelectorAll<HTMLElement>('[role="tab"]')).find(
        (node) => node.textContent?.trim() === label,
      );
    const terminalTab = (label: string) =>
      Array.from(holder.querySelectorAll<HTMLElement>('[aria-label="终端内容"] [role="tab"]')).find(
        (node) => node.textContent?.trim() === label,
      );
    expect(tab("远程文件"), "远程文件").toBeTruthy();
    expect(tab("远程文件")!.getAttribute("aria-selected")).toBe("true");

    const addTab = () => holder.querySelector<HTMLButtonElement>('.extreme-core-pane-tabs [aria-label="新建标签页"]')!;
    const search = () => holder.querySelector<HTMLInputElement>('[data-pane-view] input[aria-label^="搜索工具"]')!;
    const type = async (value: string) => act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search(), value);
      search().dispatchEvent(new Event("input", { bubbles: true }));
    });
    const state = useExtremeStore.getState;
    await act(async () => addTab().click());
    const firstBlank = state().paneTab;
    expect(firstBlank).toMatch(/^new:/);
    // A slow path lookup must not replace the draft after navigating away and back.
    let release!: () => void;
    const stat = vi.spyOn(opsApi, "sftpStat").mockImplementationOnce(async (_session, path) => {
      await new Promise<void>(resolve => { release = resolve; });
      return { kind: "directory", name: "demo", path, size: 0, hidden: false };
    });
    try {
      await type("/demo");
      await act(async () => { search().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
      expect(stat).toHaveBeenCalledTimes(1);
      await act(async () => tab("远程文件")!.click());
      await act(async () => tab("新建标签页")!.click());
      expect(search().value).toBe("/demo");
      await type("新的草稿");
      await act(async () => release());
      expect(state().paneTab).toBe(firstBlank);
      expect(search().value).toBe("新的草稿");
    } finally { stat.mockRestore(); }
    await type("文件");
    await act(async () => addTab().click());
    const secondBlank = state().paneTab;
    expect(secondBlank).not.toEqual(firstBlank);
    expect(search().value).toBe("");
    expect(state().paneLists[firstWorkspace]).toEqual(["files", firstBlank, secondBlank]);
    await act(async () => tab("新建标签页")!.click());
    expect(search().value).toBe("文件");
    await act(async () => { search().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    const duplicateFiles = firstBlank.replace("new:", "files:");
    expect(state().paneLists[firstWorkspace]).toEqual(["files", duplicateFiles, secondBlank]);
    expect(state().paneTab).toBe(duplicateFiles);
    expect(tab("远程文件 2")!.getAttribute("aria-selected")).toBe("true");
    await act(async () => tab("新建标签页")!.click());
    await type("计划");
    await act(async () => { search().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    expect(state().paneLists[firstWorkspace]).toEqual(["files", duplicateFiles, secondBlank.replace("new:", "plan:")]);
    await act(async () => tab("计划")!.querySelector<HTMLButtonElement>('button[aria-label="关闭标签"]')!.click());
    expect(state().paneTab).toBe(duplicateFiles);
    await act(async () => tab("远程文件 2")!.querySelector<HTMLButtonElement>('button[aria-label="关闭标签"]')!.click());
    expect(state().paneTab).toBe("files");

    // Two instances from the same launcher keep separate drafts; closing one preserves its sibling.
    const openChat = async () => {
      await act(async () => addTab().click());
      await type("侧边聊天");
      await act(async () => { search().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    };
    const sideDraft = () => holder.querySelector<HTMLTextAreaElement>('section:not([hidden]) > form textarea[aria-label="侧边聊天输入"]')!;
    await openChat();
    const firstChat = state().paneTab;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(sideDraft(), "first draft");
      sideDraft().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await openChat();
    expect(state().paneTab).not.toBe(firstChat);
    expect(sideDraft().value).toBe("");
    await act(async () => tab("侧边聊天 2")!.querySelector<HTMLButtonElement>('button[aria-label="关闭标签"]')!.click());
    expect(state().paneTab).toBe(firstChat);
    expect(sideDraft().value).toBe("first draft");
    await act(async () => tab("侧边聊天")!.querySelector<HTMLButtonElement>('button[aria-label="关闭标签"]')!.click());
    expect(state().paneLists[firstWorkspace]).toEqual(["files"]);

    // 快捷入口在顶栏（服务器名右侧、展开左边），标签行整行留给标签。
    const shortcut = holder.querySelector<HTMLButtonElement>(
      '[data-pane-view] .extreme-core-pane-toolbar button[aria-label="服务器终端"]',
    );
    expect(shortcut).toBeTruthy();
    expect(
      holder.querySelector('.extreme-core-pane-tabs button[aria-label="服务器终端"]'),
    ).toBeNull();
    await act(async () => shortcut!.click());
    expect(widen).not.toHaveBeenCalled();
    expect(tab("终端")!.getAttribute("aria-selected")).toBe("true");
    expect(tab("远程文件")).toBeTruthy();
    // 「终端」内部的两段（子标签不带业务状态，标题固定）。
    for (const label of ["输出", "终端"]) {
      expect(terminalTab(label), label).toBeTruthy();
    }
    await act(async () => terminalTab("输出")!.click());
    expect(terminalTab("输出")!.getAttribute("aria-selected")).toBe("true");

    const closeTerminal = tab("终端")!.querySelector<HTMLButtonElement>('button[aria-label="关闭标签"]')!;
    await act(async () => closeTerminal.click());
    expect(tab("终端")).toBeUndefined();
    await act(async () => shortcut!.click());
    expect(tab("终端")!.getAttribute("aria-selected")).toBe("true");

    // 收起 → 再打开：回到「终端 › 执行输出」，窗口尺寸始终不动。
    const close = holder.querySelector<HTMLButtonElement>('[data-pane-view] button[aria-label="收起右栏"]')!;
    await act(async () => close.click());
    expect(widen).not.toHaveBeenCalled();
    await act(async () => open().click());
    expect(widen).not.toHaveBeenCalled();
    expect(tab("终端")!.getAttribute("aria-selected")).toBe("true");
    expect(terminalTab("输出")!.getAttribute("aria-selected")).toBe("true");

    /*
     * 展开是**全屏**：从左侧任务栏右缘铺到窗口右缘，不再是带 16px 空隙的浮窗。
     */
    const expand = holder.querySelector<HTMLButtonElement>(
      '[data-pane-view] button[aria-label="展开视图"]',
    )!;
    await act(async () => expand.click());
    const expanded = holder.querySelector<HTMLElement>('[data-pane-view="expanded"]')!;
    expect(expanded.className).toContain("extreme-core-pane-expanded");
    expect(expanded.className).not.toContain("rounded-xl");
    expect(holder.querySelector(".extreme-core-row")).toBeTruthy();
    const restore = Array.from(holder.querySelectorAll<HTMLButtonElement>("button")).find((button) =>
      button.textContent?.includes("退出全屏"),
    )!;
    await act(async () => restore.click());
    expect(holder.querySelector('[data-pane-view="expanded"]')).toBeNull();

    // 换一条会话：新任务默认收起右栏，不继承上一条的展开状态。
    await act(async () => {
      useExtremeStore.getState().addWorkspace([]);
    });
    await act(async () => root.render(<ExtremeCoreView />));
    expect(holder.querySelector("[data-pane-view]")).toBeNull();

    // 切回第一条：恢复「终端」。
    await act(async () => {
      useExtremeStore.getState().openWorkspace(firstWorkspace);
    });
    await act(async () => root.render(<ExtremeCoreView />));
    expect(tab("终端")!.getAttribute("aria-selected")).toBe("true");

    await act(async () => {
      useExtremeStore.getState().pushMessage({
        id: "panel-website",
        role: "assistant",
        text: "查看 http://example.org/ops",
      });
    });
    const link = holder.querySelector<HTMLAnchorElement>('a[href="http://example.org/ops"]');
    expect(link).toBeTruthy();
    await act(async () => link!.click());
    expect(tab("浏览器")!.getAttribute("aria-selected")).toBe("true");
    expect(useExtremeStore.getState().browserByWorkspace[firstWorkspace]).toBe("http://example.org/ops");
    await act(async () => {
      useExtremeStore.getState().pushMessage({
        id: "user-website", role: "user", text: "请查看 https://example.org/docs?a=1。"
      });
    });
    const userLink = holder.querySelector<HTMLAnchorElement>('#extreme-message-user-website a')!;
    await act(async () => userLink.click());
    expect(useExtremeStore.getState().browserByWorkspace[firstWorkspace]).toBe("https://example.org/docs?a=1");

    /*
     * 显式外拖：窗口目标宽度变大，新增宽度全部给右栏；聊天容器本身的宽度
     * 在 jsdom 里没有布局，只能断言“窗口请求 + 右栏变宽”这条契约。
     */
    const resize = vi
      .spyOn(opsApi, "extremePanelResize")
      .mockResolvedValue({ widened: true, added: 80, reason: null });
    const outer = holder.querySelector<HTMLElement>('[aria-label="向外拖宽右栏"]')!;
    expect(outer).toBeTruthy();
    const before = useExtremeStore.getState().paneWidth;
    const pointer = (type: string, clientX: number) =>
      new MouseEvent(type, { bubbles: true, clientX, button: 0 });
    await act(async () => {
      outer.dispatchEvent(pointer("pointerdown", 600));
      window.dispatchEvent(pointer("pointermove", 680));
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await act(async () => {
      window.dispatchEvent(pointer("pointerup", 680));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(resize).toHaveBeenCalled();
    // 绝对目标宽度：基准窗口 + 拖动位移（80），不是每帧叠加。
    expect(resize.mock.calls[0][0]).toBeGreaterThan(window.innerWidth);
    expect(useExtremeStore.getState().paneWidth).toBeGreaterThan(before);
    resize.mockRestore();

    await act(async () => {
      useExtremeStore.getState().setPaneView("hidden");
      useExtremeStore.getState().pushMessage({
        id: "panel-shell-shortcut",
        role: "assistant",
        text: "```bash\npwd\n```\n\n```json\n{}\n```",
      });
    });
    expect(holder.querySelector("[data-pane-view]")).toBeNull();
    const terminalButtons = holder.querySelectorAll<HTMLButtonElement>(
      '.extreme-core-reply-code button[aria-label="打开终端"]',
    );
    expect(terminalButtons).toHaveLength(1);
    expect(terminalButtons[0].closest(".extreme-core-reply-code")?.querySelector("pre")?.textContent?.trim()).toBe("pwd");
    const input = vi.spyOn(opsApi, "sshShellInput").mockResolvedValue(undefined);
    try {
      await act(async () => terminalButtons[0].click());
      expect(terminalTab("终端")?.getAttribute("aria-selected")).toBe("true");
      expect(input).not.toHaveBeenCalled();
    } finally {
      input.mockRestore();
    }
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    widen.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("左侧会话右键可重命名（Enter 保存）并删除；删完回到欢迎态", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-menu", "aliyun", "extreme-menu", "root@10.0.0.40:22");
  const id = useExtremeStore.getState().ensureWorkspace()!;
  useExtremeStore
    .getState()
    .pushMessage({ id: "m-1", role: "user", text: "看看这台机器" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    // 新任务默认收起左栏：展开后才按文字找得到这一行。
    await expandRail(holder);
    const item = () =>
      Array.from(holder.querySelectorAll("button")).find((button) =>
        button.textContent?.includes("看看这台机器"),
      )!;
    expect(item()).toBeTruthy();

    // 右键 → 菜单（portal 到 body）。
    await act(async () => {
      item().dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, clientX: 80, clientY: 120 }),
      );
    });
    const renameItem = Array.from(document.querySelectorAll("button")).find(
      (button) => button.textContent?.trim() === "重命名",
    );
    expect(renameItem).toBeTruthy();
    expect(
      Array.from(document.querySelectorAll("button")).some(
        (button) => button.textContent?.trim() === "删除对话",
      ),
    ).toBe(true);

    // 重命名：输入框预填当前标题，Enter 保存后列表立即更新。
    await act(async () => renameItem!.click());
    const input = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]');
    expect(input?.value).toBe("看看这台机器");
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input!, "巡检 aliyun");
      input!.dispatchEvent(new Event("input", { bubbles: true }));
      input!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(holder.textContent).toContain("巡检 aliyun");
    expect(
      useExtremeStore.getState().workspaces.find((entry) => entry.id === id)?.title,
    ).toBe("巡检 aliyun");

    // Esc 取消：改到一半按 Esc 不保存。
    await act(async () => {
      Array.from(holder.querySelectorAll("button"))
        .find((button) => button.textContent?.includes("巡检 aliyun"))!
        .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, clientX: 80, clientY: 120 }));
    });
    await act(async () => {
      Array.from(document.querySelectorAll("button"))
        .find((button) => button.textContent?.trim() === "重命名")!
        .click();
    });
    const again = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(again, "不要保存");
      again.dispatchEvent(new Event("input", { bubbles: true }));
      again.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(
      useExtremeStore.getState().workspaces.find((entry) => entry.id === id)?.title,
    ).toBe("巡检 aliyun");
    expect(holder.textContent).not.toContain("不要保存");

    // 删除：弹窗写明标题与服务器，取消时保留会话。
    const renamed = Array.from(holder.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("巡检 aliyun"),
    )!;
    const openDeleteDialog = async () => {
      await act(async () => {
        renamed.dispatchEvent(
          new MouseEvent("contextmenu", { bubbles: true, clientX: 80, clientY: 120 }),
        );
      });
      const deleteItem = Array.from(document.querySelectorAll("button")).find(
        (button) => button.textContent?.trim() === "删除对话",
      )!;
      await act(async () => deleteItem.click());
      return document.querySelector('[role="dialog"][aria-modal="true"]')!;
    };

    const dialog = await openDeleteDialog();
    expect(dialog.textContent).toContain("删除「巡检 aliyun」？（aliyun）");
    const cancel = Array.from(dialog.querySelectorAll("button")).find(
      (button) => button.textContent?.trim() === "取消",
    )!;
    await act(async () => cancel.click());
    expect(document.querySelector('[role="dialog"][aria-modal="true"]')).toBeNull();
    expect(useExtremeStore.getState().workspaces.some((entry) => entry.id === id)).toBe(true);

    const reopened = await openDeleteDialog();
    const confirmDelete = Array.from(reopened.querySelectorAll("button")).find(
      (button) => button.textContent?.trim() === "删除",
    )!;
    await act(async () => confirmDelete.click());
    // 只删掉了这一条；同一台服务器没有别的对话 → 回到欢迎态。
    expect(useExtremeStore.getState().workspaces.some((entry) => entry.id === id)).toBe(false);
    expect(useExtremeStore.getState().workspaceId).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("保留模型加载前的输入焦点，并在返回同一对话时恢复光标", async () => {
  type Providers = Awaited<ReturnType<typeof opsApi.aiProviderList>>;
  let resolveProviders!: (providers: Providers) => void;
  const providerList = vi.spyOn(opsApi, "aiProviderList").mockImplementation(
    () => new Promise((resolve) => { resolveProviders = resolve; }),
  );
  const memories = vi.spyOn(opsApi, "extremeMemoryList").mockResolvedValue([]);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.getState().enter("srv-focus", "测试", "extreme-focus", "root@127.0.0.1:22");
  useExtremeStore.getState().ensureWorkspace();
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const composer = holder.querySelector("[data-extreme-composer]")!;
    const input = composer.querySelector("textarea")!;
    await act(async () => {
      input.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(input, "保留草稿");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.setSelectionRange(2, 2);
      resolveProviders([{ id: "p1", name: "Test", model: "test-model", enabled: true, is_default: true }] as Providers);
    });
    expect(composer.querySelector("textarea")).toBe(input);
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(2);
    expect(composer.textContent).toContain("Test-Model");

    const rail = holder.querySelector('nav[aria-label="管理"]')!;
    const taskSidebar = holder.querySelector('aside[aria-label="任务"]')!;
    const workspace = holder.querySelector(".extreme-core-workspace")!;
    expect(taskSidebar.parentElement).toBe(workspace);
    expect(rail.closest(".extreme-core-row")).toBe(workspace.parentElement);
    expect([...rail.querySelectorAll("button:not([aria-expanded])")].map((button) => button.getAttribute("aria-label")))
      .toEqual(["首页", "记忆", "设置", "权限", "MCP"]);
    const toggle = rail.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
    expect(rail.querySelectorAll("button").item(5)).toBe(toggle);
    expect(taskSidebar.querySelector('[aria-label="收起侧栏"]')).toBeNull();
    const home = rail.querySelector<HTMLButtonElement>('button[aria-label="首页"]')!;
    expect(home.getAttribute("aria-current")).toBe("page");
    const memory = rail.querySelector<HTMLButtonElement>('button[aria-label="记忆"]')!;
    const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    await act(async () => memory.dispatchEvent(down));
    expect(down.defaultPrevented).toBe(true);
    await act(async () => memory.click());
    expect(memory.getAttribute("aria-current")).toBe("page");
    expect(rail.querySelector("button[aria-expanded]")).toBeNull();
    expect(taskSidebar.hasAttribute("hidden")).toBe(true);
    expect(holder.querySelector('button[aria-label="返回对话"]')).toBeNull();
    home.focus();
    await act(async () => home.click());
    expect(memory.hasAttribute("aria-current")).toBe(false);
    expect(taskSidebar.hasAttribute("hidden")).toBe(useExtremeStore.getState().railCollapsed);
    expect(document.activeElement).toBe(input);
    expect(input.value).toBe("保留草稿");
    expect(input.selectionStart).toBe(2);

    memory.focus();
    await act(async () => memory.click());
    await act(async () => home.click());
    expect(home.getAttribute("aria-current")).toBe("page");
    expect(document.activeElement).toBe(memory);
    const sidebarToggle = rail.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
    if (useExtremeStore.getState().railCollapsed) await act(async () => sidebarToggle.click());
    expect(sidebarToggle.getAttribute("aria-label")).toBe("收起侧栏");
    const collapseIcon = sidebarToggle.querySelector("svg")!.innerHTML;
    await act(async () => sidebarToggle.click());
    expect(taskSidebar.hasAttribute("hidden")).toBe(true);
    expect(sidebarToggle.getAttribute("aria-label")).toBe("展开会话列表");
    expect(sidebarToggle.getAttribute("aria-expanded")).toBe("false");
    expect(sidebarToggle.querySelector("svg")!.innerHTML).not.toBe(collapseIcon);
    await act(async () => home.dispatchEvent(new MouseEvent("pointerover", { bubbles: true })));
    expect(taskSidebar.getAttribute("data-floating")).toBe("true");
    expect(taskSidebar.hasAttribute("hidden")).toBe(false);
    await act(async () => sidebarToggle.click());
    expect(useExtremeStore.getState().railCollapsed).toBe(false);
    expect(sidebarToggle.getAttribute("aria-expanded")).toBe("true");
    expect(sidebarToggle.querySelector("svg")!.innerHTML).toBe(collapseIcon);
    expect(taskSidebar.hasAttribute("data-floating")).toBe(false);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    providerList.mockRestore();
    memories.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("输入区是官方 Prompt Bar：模型 / 思考强度 / 上下文都在组件里选，并按模型记住", async () => {
  const providers = vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([
    {
      id: "p1",
      name: "DeepSeek",
      base_url: "https://api.deepseek.com/v1",
      model: "deepseek-chat",
      enabled: true,
      is_default: true,
      updated_at: 1,
      context_window: 1024 * 1024,
      context_budgets: [300 * 1024, 600 * 1024, 1024 * 1024],
      reasoning_efforts: ["low", "high", "max"],
    },
    {
      id: "p2",
      name: "备份",
      model: "qwen-max",
      enabled: true,
      context_window: 0,
      reasoning_efforts: [],
    },
    {
      id: "p3",
      name: "停用的",
      model: "old",
      enabled: false,
      context_window: 0,
      reasoning_efforts: [],
    },
  ] as never);
  let finish!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () =>
      new Promise<AgentSnapshot>((resolve) => {
        finish = resolve;
      }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  localStorage.removeItem("bls-ops.extreme-model-settings.v1");
  useExtremeStore.setState({ modelSettings: {} });
  useExtremeStore.getState().enter("srv-prefs", "生产", "extreme-prefs", "root@10.0.0.31:22");
  useExtremeStore.getState().ensureWorkspace();
  try {
    await act(async () => root.render(<ExtremeCoreView />));

    // 旧底栏的下拉 / 模型入口全部移除；输入区就是 Prompt Bar。
    expect(holder.querySelector('select[aria-label="上下文范围"]')).toBeNull();
    expect(holder.querySelector('select[aria-label="输出形态"]')).toBeNull();
    expect(holder.querySelector('select[aria-label="模型"]')).toBeNull();
    const composer = holder.querySelector("[data-extreme-composer]")!;
    const textarea = composer.querySelector("textarea")!;
    expect(textarea.getAttribute("aria-label")).toBe("提示词");
    const sendButton = () =>
      composer.querySelector<HTMLButtonElement>('button[aria-label="发送"], button[aria-label="停止"]')!;
    expect(sendButton().getAttribute("aria-label")).toBe("发送");
    expect(composer.querySelector('button[aria-label="添加文件与引用来源"]')).toBeTruthy();
    expect(composer.querySelector('button[aria-label="权限"]')).toBeTruthy();
    expect(composer.querySelector('button[aria-label="选择思考强度"]')).toBeTruthy();

    // 模型：默认打开 QuickModelPicker 快捷列表，进入「全部模型与配置…」后是 ChatModelMenu。
    const modelButton = () => composer.querySelector<HTMLButtonElement>('button[aria-label="选择模型"]')!;
    const options = () => Array.from(composer.querySelectorAll<HTMLElement>('[role="option"]'));
    const openAllModels = async () => {
      await act(async () => {
        if (!composer.querySelector('[data-kind="model"]')) modelButton().click();
      });
      if (!composer.querySelector("[data-model-picker]")) {
        const more = Array.from(composer.querySelectorAll("button")).find(
          (node) => node.textContent?.includes("全部模型与配置"),
        );
        expect(more).toBeTruthy();
        await act(async () => more!.click());
      }
    };
    expect(modelButton().textContent).toContain("DeepSeek-Chat");
    await openAllModels();
    // DOM click() 会绕过鼠标命中测试，需另查弹层是否把点击穿透到下方输入框。
    const menu = composer.querySelector<HTMLElement>('[data-kind="model"]')!;
    expect(getComputedStyle(menu).pointerEvents).not.toBe("none");
    const chooseProvider = async (id: string) => act(async () => {
      composer.querySelector<HTMLButtonElement>(`button[data-provider="${id}"]`)!.click();
    });
    expect(composer.querySelector('[role="radio"][aria-label="已接入"]')?.getAttribute("aria-checked")).toBe("true");
    expect(options().some((option) => option.getAttribute("title") === "deepseek-chat")).toBe(true);
    await chooseProvider("p1");
    expect(options().some((option) => option.textContent?.includes("DeepSeek-Chat"))).toBe(true);
    expect(options().some((option) => option.textContent?.includes("DeepSeek-V4-Pro"))).toBe(true);
    await chooseProvider("p2");
    expect(modelButton().textContent).toContain("DeepSeek-Chat");
    expect(options().some((option) => option.textContent?.includes("Qwen-Max"))).toBe(true);
    expect(composer.textContent).not.toContain("old");

    // 换到 qwen-max：外部 store 立刻同步，强度 / 预算按这个模型重新算。
    await act(async () => options().find((option) => option.textContent?.includes("Qwen-Max"))!.click());
    expect(useExtremeStore.getState().chatPrefs.providerId).toBe("p2");
    expect(modelButton().textContent).toContain("Qwen-Max");

    // 没有声明思考强度的模型：弹层说明原因，不再显示一根动不了的滑杆。
    const qwenEffortButton = composer.querySelector<HTMLButtonElement>('button[aria-label="选择思考强度"]')!;
    await act(async () => qwenEffortButton.click());
    expect(
      composer.querySelector('[role="dialog"][aria-label="思考强度"]')?.textContent,
    ).toContain("没有可调的思考强度");
    expect(composer.querySelector('[role="slider"]')).toBeNull();
    await act(async () => qwenEffortButton.click());

    // 发一条：请求锁定 p2；qwen-max 不支持思考强度，发 null。
    const setValue = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
    await act(async () => {
      setValue.call(textarea, "看看这台机器");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => sendButton().click());
    expect(run).toHaveBeenCalledTimes(1);
    const first = run.mock.calls[0][0];
    expect(first.providerId).toBe("p2");
    expect(first.reasoningEffort).toBeNull();
    // 发送后组件切到「停止」。
    expect(sendButton().getAttribute("aria-label")).toBe("停止");

    await act(async () => finish(snapshot({ taskId: first.taskId, status: "success", content: "好了" })));
    await emitAgent({ taskId: first.taskId, kind: "finished", content: "好了", model: "test-model" });
    await flushAgent();

    // 切回 DeepSeek：自己带 300K / 600K / 1M 档位。
    await openAllModels();
    await chooseProvider("p1");
    await act(async () =>
      options().find((option) => option.textContent?.includes("DeepSeek-Chat"))!.click(),
    );
    expect(useExtremeStore.getState().chatPrefs.providerId).toBe("p1");

    // 仅从上下文圆环管理范围与长度。
    const budgetButton = composer.querySelector<HTMLButtonElement>('button[aria-label="上下文用量"]')!;
    await act(async () => budgetButton.click());
    const budgetMenu = document.querySelector<HTMLElement>('[role="group"][aria-label="上下文长度"]')!;
    const budgetOption = (label: string) =>
      Array.from(budgetMenu.querySelectorAll<HTMLButtonElement>('button')).find((node) =>
        node.textContent?.includes(label),
      )!;
    await act(async () => budgetOption("600K").click());
    const workspaceNow = useExtremeStore.getState().workspaceId!;
    expect(
      useExtremeStore.getState().modelSettingsByWorkspace[workspaceNow]?.["p:p1"],
    ).toMatchObject({ budget: 600 * 1024 });

    // 思考强度：组件里的滑杆选到最高档（MAX），发送时按模型记住。
    const effortButton = composer.querySelector<HTMLButtonElement>('button[aria-label="选择思考强度"]')!;
    await act(async () => effortButton.click());
    const slider = composer.querySelector<HTMLElement>('[role="slider"]')!;
    await act(async () => {
      slider.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true }));
    });
    expect(effortButton.textContent).toContain("MAX");
    expect(
      useExtremeStore.getState().modelSettingsByWorkspace[workspaceNow]?.["p:p1"]?.effort,
    ).toBe("max");

    await act(async () => {
      setValue.call(textarea, "再看一次");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => sendButton().click());
    const second = run.mock.calls[1][0];
    expect(second.providerId).toBe("p1");
    expect(second.reasoningEffort).toBe("max");
    expect(second.contextBudget).toBe(600 * 1024);
    await act(async () => finish(snapshot({ taskId: second.taskId, status: "success", content: "好了" })));
    await emitAgent({ taskId: second.taskId, kind: "finished", content: "好了", model: "deepseek-chat" });
    await flushAgent();
    const variant = vi.spyOn(opsApi, "aiProviderGet").mockResolvedValue({
      id: "p1", model: "deepseek-v4-pro", enabled: true, updated_at: 1,
      context_budgets: [300 * 1024], reasoning_efforts: ["high","max"],
    } as never);
    try {
      await openAllModels();
      await chooseProvider("p1");
      await act(async () => options().find((option) => option.textContent?.includes("DeepSeek-V4-Pro"))!.click());
      expect(modelButton().textContent).toContain("DeepSeek-V4-Pro");
      expect(variant).toHaveBeenCalledWith("p1", "deepseek-v4-pro");
      await act(async () => {
        setValue.call(textarea, "换型号");
        textarea.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await act(async () => sendButton().click());
      expect(run.mock.calls[2][0]).toMatchObject({ providerId: "p1", model: "deepseek-v4-pro" });
      expect(run.mock.calls[2][0].contextBudget).not.toBe(600 * 1024);
    } finally {
      variant.mockRestore();
    }
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeStore.setState({ modelSettings: {} });
    localStorage.removeItem("bls-ops.extreme-model-settings.v1");
    providers.mockRestore();
    run.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("发送即锁定模型：A 等终端输出时切到 B，A 的请求仍用 A 的模型", async () => {
  const providers = vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([
    {
      id: "pa",
      name: "A",
      model: "model-a",
      enabled: true,
      is_default: true,
      updated_at: 2,
      context_window: 1024 * 1024,
      context_budgets: [300 * 1024, 600 * 1024],
      reasoning_efforts: ["low", "high"],
    },
    {
      id: "pb",
      name: "B",
      model: "model-b",
      enabled: true,
      context_window: 1024 * 1024,
      reasoning_efforts: [],
    },
  ] as never);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.setState({ modelSettings: {} });
  useExtremeSettingsStore.getState().update({ replyLanguage: "en" });
  useExtremeStore.getState().enter("srv-select", "生产", "extreme-select", "root@10.0.0.41:22");
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().setProviderId("pa");
  // 普通档（不是最高档）：这一轮保持原流程，不开启强制计划。
  useExtremeStore.getState().setModelSetting("p:pa", { effort: "low", budget: 600 * 1024 });

  let release!: (value: string) => void;
  const tail = new Promise<string>((resolve) => {
    release = resolve;
  });
  manualShell.tail.mockReturnValueOnce(tail);

  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    // 打开普通终端标签，让「当前会话」自动附带 pending 的 manualShell.tail。
    await act(async () => useExtremeStore.getState().openPane("terminal", "manual"));

    // A 发送：请求会卡在“读取终端输出”上。
    await submit(holder, "A 的问题");
    expect(run).not.toHaveBeenCalled();

    // 等 A 的终端输出时切到 B，并给 B 选另一个模型。
    await act(async () => {
      useExtremeStore.getState().addWorkspace([]);
    });
    await act(async () => {
      useExtremeStore.getState().setProviderId("pb");
    });
    await act(async () => {
      release("");
      await tail;
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    expect(run).toHaveBeenCalledTimes(1);
    const request = run.mock.calls[0][0];
    expect(request.providerId).toBe("pa");
    expect(request.reasoningEffort).toBe("low");
    expect(request.planRequired).toBe(false);
    expect(request.contextBudget).toBe(600 * 1024);
    // 回复语言是独立偏好：设置为英文时请求带 en，而不是只跟界面语言。
    expect(request.replyLanguage).toBe("en");
    // 测试环境默认开放"连接即用"的内置技能；外部 MCP 未连接时不带工具。
    expect(request.enabledBuiltins).toEqual(
      expect.arrayContaining(["inspect", "logs", "files"]),
    );
    expect(request.enabledMcpTools).toEqual([]);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeStore.setState({ modelSettings: {} });
    useExtremeSettingsStore.getState().reset();
    manualShell.tail.mockReset();
    manualShell.tail.mockImplementation(async () => "");
    providers.mockRestore();
    run.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("计划页展开执行器给的步骤与证据，点一步跳到终端", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-plan", "生产", "extreme-plan", "root@10.0.0.40:22");
  const workspaceId = useExtremeStore.getState().ensureWorkspace()!;
  useExtremeStore.getState().pushMessage({
    id: "m-plan",
    role: "user",
    text: "更新 OPS 前端并检查证书",
    taskId: "task-plan",
  });
  useExtremeStore.getState().upsertTask({
    id: "task-plan",
    kind: "deploy",
    title: "更新 OPS",
    goal: "更新 OPS 前端并检查证书",
    workspaceId,
    serverId: "srv-plan",
    server: "生产",
    sessionId: "extreme-plan",
    status: "running",
    result: "",
    createdAt: 1,
    updatedAt: 2,
    steps: [
      { id: "s1", title: "定位服务", command: "systemctl status ops", state: "done", stdout: "active (running)" },
      { id: "s2", title: "备份旧版本", command: "cp -r /opt/app /opt/app.bak", state: "running" },
      { id: "s3", title: "发布", command: "rsync -a dist/ /opt/app/", state: "pending" },
    ],
    artifacts: [],
  } as never);
  /*
   * 进入页面会向后端要一次运行快照（防止僵尸任务一直占着"执行中"）。
   * 这条用例只关心计划页渲染，必须让后端"承认"这次运行还在跑，否则卡片
   * 会被正确收敛成「已中断」，步骤就只剩中断提示了。
   */
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async (taskId) =>
    snapshot({
      taskId,
      status: "running",
      sessionId: "extreme-plan",
      server: "生产",
      cwd: "/opt/app",
      steps: [
        agentStep({
          index: 0,
          callId: "call-plan-0",
          state: "success",
          command: "systemctl status ops",
          summary: "定位服务",
          stdout: "active (running)",
        }),
        agentStep({
          index: 1,
          callId: "call-plan-1",
          state: "running",
          risk: "write",
          command: "cp -r /opt/app /opt/app.bak",
          summary: "备份旧版本",
          exitCode: null,
        }),
        agentStep({
          index: 2,
          callId: "call-plan-2",
          state: "pending",
          risk: "write",
          command: "rsync -a dist/ /opt/app/",
          summary: "发布",
          exitCode: null,
        }),
      ],
    }),
  );
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    /*
     * 直接置为「分栏 + 计划」：这条用例只关心计划页渲染，
     * 不依赖上一个用例留下的右栏开合状态。
     */
    await act(async () => {
      useExtremeStore.getState().setPaneView("split");
      useExtremeStore.getState().setPaneTab("plan");
    });
    await act(async () => root.render(<ExtremeCoreView />));
    // 标签上带步骤计数，用 includes 匹配（textContent 会是「计划3」）。
    const planTab = Array.from(holder.querySelectorAll<HTMLElement>('[role="tab"]')).find(
      (node) => node.textContent?.includes("计划"),
    )!;
    expect(planTab.getAttribute("aria-selected")).toBe("true");

    // 复杂任务：展开步骤，带执行器证据，并显示一行进展。
    expect(holder.textContent).toContain("1. 定位服务");
    expect(holder.textContent).toContain("active (running)");
    expect(holder.textContent).toContain("正在执行：备份旧版本");

    // 点步骤：跳到「终端 → 执行输出」。
    const step = Array.from(holder.querySelectorAll<HTMLButtonElement>("[data-run-step-id] > button")).find((button) =>
      button.textContent?.includes("定位服务"),
    )!;
    await act(async () => step.click());
    const terminalTab = Array.from(holder.querySelectorAll<HTMLElement>('[role="tab"]')).find(
      (node) => node.textContent?.includes("终端"),
    )!;
    expect(terminalTab.getAttribute("aria-selected")).toBe("true");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("运行记录保留发起时的上下文 / 输出 / 模型（改选不影响已发起的）", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>(() => undefined),
  );
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockResolvedValue(snapshot({ status: "running" }));
  const providers = vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([
    { id: "p1", name: "DeepSeek", model: "deepseek-v3", enabled: true },
  ] as never);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-run-meta", "生产", "extreme-run-meta", "root@10.0.0.41:22");
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().setContextMode("only");
  useExtremeStore.getState().setOutputStyle("brief");
  useExtremeStore.getState().setProviderId("p1");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "更新 OPS 前端并检查证书");
    await flushAgent();

    // 发起后把下拉改回默认：运行记录仍显示发起时的选择。
    await act(async () => {
      useExtremeStore.getState().setContextMode("session");
      useExtremeStore.getState().setProviderId(null);
      useExtremeStore.getState().setPaneView("split");
      useExtremeStore.getState().setPaneTab("plan");
    });
    await act(async () => root.render(<ExtremeCoreView />));
    expect(holder.textContent).toContain("仅本条 · 简洁结论 · DeepSeek");

    await emitAgent({ taskId: run.mock.calls[0][0].taskId, kind: "cancelled" });
    await flushAgent();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    providers.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("统一顶栏只渲染一套标题栏与窗口按钮，模式下拉切回普通模式时保留会话与上下文", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-chrome-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.42");
  useExtremeStore.getState().setDraftText("未发送草稿");
  try {
    await act(async () =>
      root.render(
        <div className="flex h-full flex-col">
          <AppTopBar />
          <div className="relative flex-1">
            <ExtremeCoreView />
          </div>
        </div>,
      ),
    );
    // 全窗口只渲染一套标题栏与一组窗口控制按钮。
    const toolbars = holder.querySelectorAll("header.page-toolbar");
    expect(toolbars).toHaveLength(1);
    const toolbar = toolbars[0]!;
    expect(toolbar.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(holder.querySelectorAll('button[aria-label*="返回"]')).toHaveLength(0);

    const buttons = Array.from(toolbar.querySelectorAll("button"));
    // 主窗口同款三个窗口按钮在最右，关闭是最后一个。
    win.close.mockClear();
    await act(async () => buttons[buttons.length - 1].click());
    expect(win.close).toHaveBeenCalledTimes(1);

    // 通过左上角模式下拉切到普通模式：保留会话、工作区与草稿。
    const modeSelect = toolbar.querySelector<HTMLButtonElement>('[data-testid="app-mode-select"]')!;
    expect(modeSelect).not.toBeNull();
    await act(async () => modeSelect.click());
    const modeList = document.getElementById(modeSelect.getAttribute("aria-controls")!)!;
    const normalOption = Array.from(
      modeList.querySelectorAll<HTMLButtonElement>('[role="option"]'),
    ).find((el) => el.textContent?.trim() === "OPS")!;
    expect(normalOption).toBeTruthy();
    await act(async () => normalOption.click());

    expect(useExtremeStore.getState().active).toBe(false);
    expect(useExtremeStore.getState().sessionId).toBe(sessionId);
    expect(useExtremeStore.getState().draft).toBe("未发送草稿");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("无历史无 SSH 冷启动直接显示超能欢迎页与新建任务按钮，且不弹断连告警", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.setState({
    active: false,
    serverId: null,
    server: null,
    serverHost: null,
    sessionId: null,
    workspaceId: null,
    workspaces: [],
    messages: [],
    draft: "",
    tasks: {},
  });
  useExtremeStore.getState().openExtremeMode();
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const newTaskBtn = holder.querySelector<HTMLButtonElement>('[data-testid="welcome-new-task"]');
    expect(newTaskBtn).not.toBeNull();
    expect(newTaskBtn?.textContent).toContain("新建任务");
    expect(holder.textContent).not.toContain("服务器未连接：发送与执行都不可用");
    expect(holder.textContent).not.toContain("这条对话所属的服务器当前未连接");
    expect(useExtremeStore.getState().sessionId).toBeNull();
    expect(useExtremeStore.getState().workspaces).toHaveLength(0);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("任务等待审批时切到普通模式再切回超能，原任务与审批状态完整保留且不重复订阅事件", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(() => new Promise(() => undefined));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-mode-switch-approval";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "prod-app", sessionId, "10.0.0.8:22");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    const listenerCountBefore = channels.handlers.get("agent-event")?.length ?? 0;
    expect(listenerCountBefore).toBe(1);

    await submit(holder, "重启 nginx");
    const wsId = useExtremeStore.getState().workspaceId!;
    const taskId = run.mock.calls[0][0].taskId;

    // 切到普通模式
    await act(async () => {
      useExtremeStore.getState().exit();
    });
    expect(useExtremeStore.getState().active).toBe(false);

    // 后台任务在普通模式期间产生审批请求
    const approval = {
      taskId,
      kind: "approval_required",
      stepIndex: 0,
      callId: "call-restart-1",
      tool: "run_shell",
      command: "systemctl reload nginx",
      script: "systemctl reload nginx",
      summary: "重载 Nginx 配置",
      risk: "write",
      state: "waiting",
      impact: "重载服务配置",
      cwd: "/root",
    } as const;
    await emitAgent({ ...approval, kind: "tool_started" });
    await emitAgent({ ...approval });

    // 切回超能模式
    await act(async () => {
      useExtremeStore.getState().openExtremeMode(() => sessionId);
    });

    // 没有重复注册 agent-event 监听
    expect(channels.handlers.get("agent-event")?.length ?? 0).toBe(listenerCountBefore);
    // 仍回到原对话，且审批卡片完整呈现、任务状态保持 confirming
    expect(useExtremeStore.getState().workspaceId).toBe(wsId);
    expect(useExtremeStore.getState().tasks[taskId]?.status).toBe("confirming");
    expect(holder.textContent).toContain("重载 Nginx 配置");
    expect(holder.textContent).toContain("重载服务配置");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    run.mockRestore();
    await i18n.changeLanguage(language);
  }
});

it("只在浅色欢迎页挂载 Aero Shards，进入对话后卸载背景", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const rootElement = document.documentElement;
  const previousTheme = rootElement.dataset.theme;
  rootElement.dataset.theme = "light";
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore
    .getState()
    .enter("welcome-server-id", "welcome server", "extreme-light-bg", "203.0.113.120");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    // 浅色走官方 Aero Shards（深色才用 Galaxy）。
    expect(holder.querySelector('[data-testid="aero-shards"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="galaxy"]')).toBeNull();
    await act(async () => {
      useExtremeStore.getState().pushMessage({ id: "welcome-to-chat", role: "user", text: "检查服务状态" });
    });
    expect(holder.querySelector('.extreme-core[data-welcome="false"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="aero-shards"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    if (previousTheme) rootElement.dataset.theme = previousTheme;
    else delete rootElement.dataset.theme;
    await i18n.changeLanguage(language);
  }
});

it("深色欢迎页挂载 Galaxy，进入对话后卸载背景", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const rootElement = document.documentElement;
  const previousTheme = rootElement.dataset.theme;
  rootElement.dataset.theme = "dark";
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore
    .getState()
    .enter("welcome-dark-server-id", "dark welcome server", "extreme-dark-bg", "203.0.113.121");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    // 深色 + 新建任务（欢迎态）：官方 Galaxy；不挂浅色那套。
    expect(holder.querySelector('[data-testid="galaxy"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="aero-shards"]')).toBeNull();
    await act(async () => {
      useExtremeStore.getState().pushMessage({ id: "welcome-dark-to-chat", role: "user", text: "检查服务状态" });
    });
    expect(holder.querySelector('[data-testid="galaxy"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    vi.unstubAllGlobals();
    if (previousTheme) rootElement.dataset.theme = previousTheme;
    else delete rootElement.dataset.theme;
    await i18n.changeLanguage(language);
  }
});

it("气泡下有复制 / 引用 / 编辑，编辑与引用把文本送回输入框并聚焦末尾", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const replyText = `第一行\n第二行\n第三行\n第四行\n第五行\n${"引用内容".repeat(60)}\n引用结尾`;
  const pastedText = `每天五点巡检服务器\n${"粘贴内容\n".repeat(45)}粘贴结尾`;
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    .mockImplementation(async (taskId) => snapshot({ taskId, content: replyText }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-actions-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  // 换一台「主机」：工作区按服务器复用，同一台会把上一个用例的对话带进来。
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "198.51.100.7");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "看这段日志");
    await flushAgent();

    const textarea = holder.querySelector("textarea")!;
    const userRows = holder.querySelectorAll('[data-role="user"]');
    const replyRows = holder.querySelectorAll('[data-role="assistant"]');
    // 自己的两句动作、回复的两句动作（项目 Tooltip + 图标按钮）。
    const own = userRows[userRows.length - 1].querySelectorAll<HTMLButtonElement>(
      'button[aria-label="复制"], button[aria-label="编辑"]',
    );
    const reply = replyRows[replyRows.length - 1].querySelectorAll<HTMLButtonElement>(
      'button[aria-label="复制"], button[aria-label="引用"]',
    );
    expect(own).toHaveLength(2);
    expect(reply).toHaveLength(2);

    // 编辑（自己那句的第二项）：原文回填，光标在末尾。
    await act(async () => own[1].click());
    expect(textarea.value).toBe("看这段日志");
    expect(textarea.selectionStart).toBe(textarea.value.length);

    // 引用显示在输入框内部，草稿和发送仍保留完整原文。
    await act(async () => reply[1].click());
    expect(textarea.value).toBe("看这段日志");
    expect(textarea.selectionStart).toBe(textarea.value.length);
    const card = holder.querySelector('[role="presentation"] .extreme-draft-text-reference')!;
    expect(card.textContent).toContain("引用文本");
    expect(card.querySelector(".extreme-draft-text-original")?.textContent).toBe(replyText);
    expect(card.querySelector("details")?.open).toBe(false);
    // 引用单独成卡片：草稿只保留用户正文，发送时再由卡片拼成引用块。
    expect(useExtremeStore.getState().draft).toBe("看这段日志");
    await act(async () => card.querySelector<HTMLButtonElement>('button[aria-label="移除引用"]')!.click());
    expect(holder.querySelector(".extreme-draft-text-reference")).toBeNull();
    expect(textarea.value).toBe("看这段日志");
    await act(async () => reply[1].click());
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: { getData: () => pastedText } });
    await act(async () => textarea.dispatchEvent(paste));
    expect(paste.defaultPrevented).toBe(true);
    expect(holder.querySelector("[data-extreme-composer]")?.textContent).toContain("粘贴文本");
    expect(useExtremeStore.getState().attachments).toHaveLength(0);
    await submit(holder, "继续分析");
    await flushAgent();
    // 引用随发送一起带给后端（结构化卡片，不再拼进草稿正文）。
    const request = JSON.stringify(run.mock.calls[1]);
    expect(request).toContain("引用结尾");
    expect(request).toContain("粘贴结尾");
    expect(request).not.toMatch(/(?:pasted-text|quoted-reply)\.txt/);
    expect(request).not.toContain("【引用文本】");
    expect(request).not.toContain("【粘贴文本】");
    const body = holder.querySelector('[data-role="user"] .extreme-inline-message-text')!;
    expect(body.textContent).toBe(`${replyText}\n\n${pastedText}\n\n继续分析`);
    expect(body.getAttribute("data-collapsed")).toBe("true");
    const toggle = body.parentElement!.querySelector<HTMLButtonElement>('button[aria-expanded="false"]')!;
    await act(async () => toggle.click());
    expect(body.getAttribute("data-collapsed")).toBe("false");
    // 引用卡清理由 ask 的受理回调负责，不在这里重复断言 DOM 时序。
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

/* ---------------- MAX 强制计划 / 执行前说明 ---------------- */

it("MAX：任务列表与阶段标题一致，点击计划定位，同组重复事件只留一行", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot());
  const providers = vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([
    {
      id: "p1",
      name: "DeepSeek",
      model: "deepseek-v4",
      enabled: true,
      is_default: true,
      updated_at: 1,
      context_window: 1024 * 1024,
      context_budgets: [300 * 1024],
      // 供应商最高档只到 high：用户仍然可以选 MAX，门控不能丢。
      reasoning_efforts: ["low", "high"],
    },
  ] as never);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  Object.defineProperty(window, "innerWidth", { value: 1440, configurable: true });
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", {
    value: vi.fn(),
    configurable: true,
  });
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.setState({ modelSettings: {} });
  useExtremeStore.getState().enter("server-max-plan", "server", "extreme-max-plan", "198.51.100.31");
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().setProviderId("p1");

  const planOf = (state: "pending" | "done") => ({
    understanding: "把站点部署到 nginx",
    summary: "先检查再部署",
    prerequisites: ["确认是生产环境"],
    revision: 1,
    createdAt: 1,
    updatedAt: 1,
    steps: [
      {
        id: "s1",
        title: "检查 Nginx 配置",
        action: "nginx -T",
        verify: "确认站点目录",
        kind: "probe",
        state,
      },
      {
        id: "s2",
        title: "更新站点",
        action: "写入新的配置",
        verify: "nginx -t 通过",
        kind: "action",
        state: "pending",
      },
    ],
  });

  try {
    await act(async () => root.render(<ExtremeCoreView />));
    // 等提供方列表装进来，再按模型记住 MAX（与真实菜单写入同一个键）。
    await flushAgent();
    useExtremeStore.getState().setModelSetting("p:p1", { effort: "max" });
    await submit(holder, "把站点部署到 nginx");

    const request = run.mock.calls[0][0];
    // MAX 只控制思考强度，是否制定计划由 AI 判断。
    expect(request.reasoningEffort).toBe("max");
    expect(request.planRequired).toBe(false);
    const taskId = request.taskId;

    await emitAgent({ taskId, kind: "plan_updated", plan: planOf("pending") });
    await emitAgent({
      taskId,
      kind: "tool_started",
      stepIndex: 0,
      callId: "call-0-0",
      tool: "run_shell",
      risk: "read",
      // 已经跑完的命令：这条用例验证排版与计划卡，不需要 ThoughtLine 动效。
      state: "success",
      command: "nginx -T",
      summary: "读取 Nginx 配置",
      planStepId: "s1",
      groupId: "p-s1",
      note: "先看看站点配置指向哪个目录。",
    });
    await flushAgent();

    const text = holder.textContent ?? "";
    expect(text).toContain("计划步骤");
    expect(text).toContain("检查 Nginx 配置");
    const explanation = holder.querySelector(".extreme-core-step-group-title");
    expect(explanation?.textContent).toBe("检查 Nginx 配置");
    expect(holder.querySelector(".extreme-core-step-group")?.textContent).not.toContain("先看看站点配置指向哪个目录。");

    // 点计划卡里的步骤：定位到聊天里对应的命令行（滚动 + 短暂高亮）。
    const tab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!;
    expect(tab.getAttribute("aria-expanded")).toBe("false");
    await act(async () => tab.click());
    const planStep = holder.querySelector<HTMLButtonElement>('li[data-step-id="s1"] > button');
    expect(planStep).toBeTruthy();
    await act(async () => planStep!.click());
    expect(HTMLElement.prototype.scrollIntoView).toHaveBeenCalled();
    expect(
      holder.querySelector('[data-plan-focus]') ??
        holder.querySelector('[data-plan-step="s1"]'),
    ).toBeTruthy();

    // 同一组的下一条命令沿用原说明，不重复挂载。
    await emitAgent({
      taskId,
      kind: "tool_started",
      stepIndex: 1,
      callId: "call-0-1",
      tool: "run_shell",
      risk: "read",
      state: "success",
      command: "cat /etc/nginx/nginx.conf",
      summary: "查看 Nginx 配置",
      planStepId: "s1",
      groupId: "p-s1",
    });
    await flushAgent();
    expect(holder.querySelector(".extreme-core-step-group-title")).toBe(explanation);
    expect(holder.querySelectorAll(".extreme-core-step-group-title")).toHaveLength(1);

    // 真实事件推进计划步骤：计划卡上的完成数跟着变，位置不跳。
    await emitAgent({ taskId, kind: "plan_updated", plan: planOf("done") });
    await flushAgent();
    expect(holder.textContent).toContain("1/2");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeStore.setState({ modelSettings: {} });
    run.mockRestore();
    snap.mockRestore();
    providers.mockRestore();
    vi.unstubAllGlobals();
    Object.defineProperty(window, "innerWidth", { value: 1024, configurable: true });
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("结束事件先到、工具结果晚到时保留终态并修正步骤", async () => {
  let finish!: (value: AgentSnapshot) => void;
  const run = vi.spyOn(opsApi, "aiAgentRun").mockImplementation(
    () => new Promise<AgentSnapshot>((resolve) => {
      finish = resolve;
    }),
  );
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ status: "running" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-late-result-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.77");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "重启 nginx");
    const taskId = run.mock.calls[0][0].taskId;

    await emitAgent({
      taskId,
      kind: "tool_started",
      stepIndex: 0,
      callId: "call-late-1",
      tool: "run_shell",
      state: "running",
      command: "systemctl restart nginx",
      risk: "write",
    });
    // 结束事件先到：这一步只能先收尾成「结果待核实」，不能当成未执行。
    await emitAgent({ taskId, kind: "finished", content: "已执行。", model: "test-model" });
    await flushAgent();
    let card = useExtremeStore.getState().tasks[taskId];
    expect(card?.status).toBe("done");
    expect(card?.steps[0]?.state).toBe("skipped");
    expect(card?.steps[0]?.stale).toBe(true);

    // 真实结果晚到：保留已确认的终态，但把这一步改成真实执行结果。
    await emitAgent({
      taskId,
      kind: "tool_finished",
      stepIndex: 0,
      callId: "call-late-1",
      tool: "run_shell",
      state: "success",
      stdout: "ok",
      exitCode: 0,
      category: "executed",
    });
    await flushAgent();
    card = useExtremeStore.getState().tasks[taskId];
    expect(card?.status).toBe("done");
    expect(card?.steps[0]?.state).toBe("success");
    expect(card?.steps[0]?.stale).toBeFalsy();
    expect(card?.steps[0]?.stdout).toBe("ok");

    // 重复的结束事件不能把已确认的步骤改回去。
    await emitAgent({ taskId, kind: "finished", content: "已执行。", model: "test-model" });
    await flushAgent();
    card = useExtremeStore.getState().tasks[taskId];
    expect(card?.steps[0]?.state).toBe("success");
    finish(snapshot({ taskId, status: "success", content: "已执行。" }));
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("完全访问直接保存明确的偏好和记忆，权限变更和不明确的指令仍交给用户核对", async () => {
  const before = useExtremeStore.getState();
  const prefs = useExtremeSettingsStore.getState();
  const permissions = useExtremePermissionsStore.getState();
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const list = vi.spyOn(opsApi, "extremeMemoryList").mockResolvedValue([]);
  const save = vi.spyOn(opsApi, "extremeMemorySave").mockResolvedValue(undefined);
  channels.clear();
  useExtremeSettingsStore.getState().update({ autoReconnect: true, maxRounds: 40 });
  useExtremeStore.getState().enter("direct", "direct", "session-direct", "test");
  const owner = useExtremeStore.getState().ensureWorkspace()!;
  permissions.setWorkspaceMode(owner, "full");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "帮我关闭自动重连，把最大执行轮数改成60轮");
    expect(useExtremeSettingsStore.getState()).toMatchObject({ autoReconnect: false, maxRounds: 60 });
    expect(holder.textContent).toContain("已应用设置");
    expect(holder.textContent).not.toContain("确认 Work 设置");
    await submit(holder, "添加记忆：部署前核对当前分支");
    expect(save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ content: "部署前核对当前分支" }));
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await submit(holder, "把最大轮数设置为13轮");
    expect(holder.textContent).toContain("确认 Work 设置");
    expect(useExtremeSettingsStore.getState().maxRounds).toBe(60);
    await submit(holder, "取消");
    await submit(holder, "关闭删除前备份");
    expect(holder.textContent).toContain("确认 Work 设置");
    expect(useExtremePermissionsStore.getState().backup).toEqual(permissions.backup);
    await submit(holder, "取消");
    await act(async () => permissions.setWorkspaceMode(owner, "ask"));
    await submit(holder, "打开自动重连");
    expect(holder.textContent).toContain("确认 Work 设置");
    expect(useExtremeSettingsStore.getState().autoReconnect).toBe(false);
    expect(run).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    permissions.resetWorkspaceMode(owner);
    useExtremeStore.setState(before);
    useExtremeSettingsStore.getState().update(prefs);
    useExtremePermissionsStore.setState(permissions);
    for (const mock of [run, list, save]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("Work 对话修改本机设置时先预览并确认，取消和跨任务不写入", async () => {
  const before = useExtremeStore.getState();
  const initial = useExtremeSettingsStore.getState();
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  useExtremeSettingsStore.getState().update({ autoReconnect:true, maxRounds:40 });
  channels.clear();
  useExtremeStore.getState().enter("local-test-a", "a", "session-test-a", "a");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "帮我关闭自动重连，把最大执行轮数改成60轮");
    expect(holder.textContent).toContain("确认 Work 设置");
    expect(useExtremeSettingsStore.getState().autoReconnect).toBe(true);
    await submit(holder,"确认修改");
    expect(useExtremeSettingsStore.getState()).toMatchObject({autoReconnect:false,maxRounds:60});
    await submit(holder, "打开自动重连");
    await submit(holder, "取消");
    expect(useExtremeSettingsStore.getState().autoReconnect).toBe(false);
    await submit(holder, "查看最大执行轮数");
    expect(holder.textContent).toContain("60 轮");
    await submit(holder, "把当前会话改名为 DemoABC");
    await submit(holder, "确认");
    expect(useExtremeStore.getState().workspaces.find(w=>w.id===useExtremeStore.getState().workspaceId)?.title).toBe("DemoABC");
    await submit(holder, "开启自动重连");
    await act(async () => useExtremeStore.getState().enter("local-test-b", "b", "session-test-b", "b"));
    expect(holder.textContent).not.toContain("确认 Work 设置");
    expect(useExtremeSettingsStore.getState().autoReconnect).toBe(false);
    await submit(holder,"打开权限设置");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("执行权限");
    expect(run).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before);
    useExtremeSettingsStore.getState().update(initial);
    run.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("在对话中选择内容并保存记忆，记忆正文中的配置要求不会被执行", async () => {
  const before = useExtremeStore.getState();
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const list = vi.spyOn(opsApi, "extremeMemoryList").mockResolvedValue([]);
  const save = vi.spyOn(opsApi, "extremeMemorySave").mockResolvedValue(undefined);
  channels.clear();
  useExtremeStore.getState().enter("memory-test", "a", "session-memory", "a");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "/设置");
    expect(holder.textContent).toContain("你想修改哪项 Work 设置");
    await submit(holder, "自动重连");
    expect(holder.textContent).toContain("确认 Work 设置");
    await submit(holder, "取消");
    const content = "关闭自动重连之前，先核对时间 12:00。";
    await submit(holder, "添加一条记忆：" + content);
    const input = document.querySelector<HTMLTextAreaElement>('[role="dialog"] textarea');
    expect(input?.value).toBe(content);
    expect(save).not.toHaveBeenCalled();
    const form = input!.closest('[role="dialog"]')!;
    const add = [...form.querySelectorAll<HTMLButtonElement>("button")]
      .find(el => el.textContent?.trim() === "添加记忆");
    expect(add).toBeDefined();
    await act(async () => add!.click());
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ content, source: "user", scope: "global" }));
    expect(run).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before);
    run.mockRestore();
    list.mockRestore();
    save.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("把这个密钥添加到设置的 Git 密钥时核对仓库和远端路径，不发给服务器代理", async () => {
  const before = useExtremeStore.getState();
  const previousServers = useDomainStore.getState().servers;
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const save = vi.spyOn(opsApi, "saveGitGrant").mockResolvedValue(undefined);
  const test = vi.spyOn(opsApi, "testGitGrant").mockResolvedValue(undefined);
  const path = "/home/ops/.ssh/id_ed25519";
  const repo = "git@git.example.org:team/web.git";
  const serverId = "server-grant-chat";
  channels.clear();
  useDomainStore.setState({ servers: [{ ...emptyServer(), id: serverId, name: "demo", host: "host", username: "ops" }] });
  useExtremeStore.getState().enter(serverId, "demo", "grant-session", "host");
  useExtremeStore.getState().pushMessage({ id: "git-prev", role: "assistant",
    text: "私钥 " + path + "，公钥 " + path + ".pub，仓库 " + repo + "。" });
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "帮我把这个密钥添加到设置的git密钥里面。");
    const form = document.querySelector<HTMLFormElement>("#git-grant-form")!;
    expect(form).toBeTruthy();
    expect(form.querySelector('input[type="password"]')).toBeNull();
    expect([...form.querySelectorAll("input")].map(i => i.value)).toEqual(expect.arrayContaining([path, repo]));
    expect(save).not.toHaveBeenCalled();
    await act(async () => { form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
    expect(save).toHaveBeenCalledExactlyOnceWith({ id: undefined, serverId, repository: repo, sshKeyPath: path, username: "git", allowPush: false });
    expect(holder.textContent).toContain("Git 授权已保存");
    expect(test).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before);
    useDomainStore.setState({ servers: previousServers });
    for (const mock of [run, save, test]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("自动化意图不清时先询问，选择只生成 Shell 脚本后本轮不提供操作工具", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ content: "脚本内容" }));
  const save = vi.spyOn(automationApi, "save");
  const list = vi.spyOn(automationApi, "list").mockResolvedValue([]);
  const language = i18n.language;
  const before = useExtremeStore.getState();
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  channels.clear();
  useExtremeStore.getState().enter("script-server", "demo", "script-session", "demo");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "创建一个自动化任务脚本，15分钟后发布 HTML");
    const select = [...holder.querySelectorAll("button")].find(b => b.textContent === "只生成 Shell 脚本");
    expect(select).toBeTruthy();
    await act(async () => select!.click());
    const draft = holder.querySelector("textarea")!.value;
    expect(draft).toContain("只生成 Shell 脚本代码");
    expect(run).not.toHaveBeenCalled();
    await submit(holder, draft);
    await flushAgent();
    expect(run).toHaveBeenCalledTimes(1);
    expect(run.mock.calls[0][0]).toMatchObject({
      permissionMode: "readonly", enabledBuiltins: [], enabledMcpTools: [], allowSudo: false,
    });
    expect(save).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(before);
    for (const mock of [run, snap, save, list]) mock.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("从普通对话入口按意图启用安全巡检技能", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot({ content: "巡检完成。" }));
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue(snapshot({ content: "巡检完成。" }));
  const mcp = vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([]);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const sessionId = "extreme-security-skill-test";
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter(`server-${sessionId}`, "server", sessionId, "203.0.113.88");
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await submit(holder, "检查一下这台服务器的安全");
    await flushAgent();
    expect(run).toHaveBeenCalledTimes(1);
    const request = run.mock.calls[0][0];
    // 技能按意图启用，不要求用户先手动勾选。
    expect(request.enabledBuiltins).toContain("security");
    const system = request.messages.map((message) => message.content).join("\n");
    expect(system).toContain("内置技能：服务器安全巡检");
    expect(system).toContain("只检查相关范围");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    useExtremeStore.setState({ modelSettings: {} });
    run.mockRestore();
    snap.mockRestore();
    mcp.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});
