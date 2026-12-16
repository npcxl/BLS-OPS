/**
 * @vitest-environment happy-dom
 *
 * 超能模式对话交互核心回归验证：
 * 1. 显式排队「允许」不触发审批/停止、多审批歧义拦截、带附件提示与入队/派发一致；
 * 2. 补充发送失败跨对话（A → B）及同对话新草稿保护、重试与「恢复到输入框」；
 * 3. 历史与桌面通知定位到较早执行时，正文滚动与右栏 CommandOutput 同步，切对话取消过期定位。
 */
import { act, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import type { AgentApproval } from "@/api/types/agent";
import {
  useExtremeStore,
  type ExtremeAttachment,
  type ExtremeMessage,
} from "@/stores/extreme-store";
import type { ActionScope } from "../action-scope";
import { ComposerPanel } from "../ComposerPanel";
import { MessageList } from "../MessageList";
import type { MessageWindowController } from "../use-message-window";
import type { ScopeTracker } from "../request-scope";
import type { TaskCardModel } from "../task-view";
import { CommandOutput, type CommandOutputTarget } from "../view/CommandOutput";
import type { ApprovalEntry } from "../view/types";
import { useAsk } from "../view/use-ask";
import { useTaskLocate, type HistoryLocateTarget } from "../view/use-task-locate";

type WorkspaceItem = ReturnType<typeof useExtremeStore.getState>["workspaces"][number];

const cleanups: Array<() => void> = [];

function makeTask(overrides: Partial<TaskCardModel> = {}): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "检查服务",
    workspaceId: "ws-a",
    goal: "检查服务状态",
    status: "running",
    result: "",
    server: "prod",
    sessionId: "sess-1",
    createdAt: 1,
    updatedAt: 2,
    steps: [],
    artifacts: [],
    ...overrides,
  };
}

function makeApproval(overrides: Partial<AgentApproval> = {}): ApprovalEntry {
  return {
    approval: {
      taskId: "task-1",
      callId: "call-1",
      stepIndex: 0,
      tool: "run_shell",
      server: "prod",
      risk: "write",
      command: "systemctl restart nginx",
      summary: "重启 nginx",
      cwd: "/srv",
      workspaceId: "ws-a",
      ...overrides,
    },
    phase: "pending",
    failure: null,
    closed: false,
  };
}

function makeWorkspace(
  id: string,
  messages: ExtremeMessage[] = [],
  draft = "",
  attachments: ExtremeAttachment[] = [],
): WorkspaceItem {
  return {
    id,
    title: id,
    serverId: "srv-1",
    serverKey: "srv-1",
    server: "prod",
    sessionId: "sess-1",
    host: "10.0.0.1",
    folders: [],
    updatedAt: Date.now(),
    messages,
    draft,
    context: {
      messages,
      model: null,
      attachments,
      plan: null,
      planSession: null,
      planTaskId: null,
      executing: false,
      notice: null,
    },
  };
}

function resetStoreWithWorkspaces(workspaces: WorkspaceItem[], activeId: string, tasks: Record<string, TaskCardModel> = {}) {
  const current = workspaces.find((w) => w.id === activeId) ?? workspaces[0];
  useExtremeStore.setState({
    active: true,
    serverId: "srv-1",
    server: "prod",
    sessionId: "sess-1",
    workspaceId: current.id,
    workspaces,
    messages: current.messages,
    draft: current.draft,
    attachments: current.context?.attachments ?? [],
    tasks,
    queuedSends: [],
    notice: null,
    focusTaskId: null,
    focusTaskRequest: null,
    connections: {
      "srv-1": { sessionId: "sess-1", host: "10.0.0.1" },
    },
  });
}

function createAskHarness(options: {
  sendWhileRunning: "steer" | "queue";
  approvals?: ApprovalEntry[];
  composerAttachments?: ExtremeAttachment[];
  decideApprovalById?: (allow: boolean, callId: string, taskId: string) => Promise<void>;
}) {
  const decideApprovalById = options.decideApprovalById ?? vi.fn(async () => undefined);
  const onForegroundEnqueue = vi.fn();
  const clearSelectedAttachmentsFor = vi.fn();
  const draftVersions = new Map<string, number>();
  const bump = (wsId: string) => {
    const next = (draftVersions.get(wsId) ?? 0) + 1;
    draftVersions.set(wsId, next);
    return next;
  };
  let askApi: ReturnType<typeof useAsk> | null = null;
  let askErrorValue: string | null = null;

  const setDraftForCurrent = (value: string) => {
    const wsId = useExtremeStore.getState().workspaceId;
    if (wsId) bump(wsId);
    useExtremeStore.getState().setDraftText(value);
  };

  function Harness() {
    const state = useExtremeStore();
    const taskSelectionsRef = useRef(new Map());
    const taskIdRef = useRef<string | null>(null);
    const inFlightRef = useRef(new Set<string>());
    const askSeqRef = useRef<Record<string, number>>({});
    const scopeTracker = useRef<ScopeTracker | null>(null);
    const planTaskIdRef = useRef<string | null>(null);
    const stopTasksRef = useRef(new Set<string>());
    const userConfirmedPlansRef = useRef(new Set<string>());
    const runMetaRef = useRef(null);
    const streamingReplies = useRef(new Map());
    const streamFilters = useRef(new Map());
    const textBuffers = useRef(new Map());
    const agentStepsRef = useRef(new Map());
    const agentCwdRef = useRef<string | null>(null);
    const execRef = useRef(null);
    const stickToBottom = useRef(true);

    const pushUserMessageTo = (workspaceId: string, text: string): ExtremeMessage => {
      const msg: ExtremeMessage = { id: `msg-${Math.random().toString(36).slice(2)}`, role: "user", text };
      useExtremeStore.getState().pushMessageTo(workspaceId, msg);
      if (useExtremeStore.getState().workspaceId === workspaceId) {
        setDraftForCurrent("");
      }
      return msg;
    };

    askApi = useAsk({
      t: (key, opts) => {
        if (!opts) return key;
        return Object.entries(opts).reduce(
          (acc, [k, v]) => acc.replace(`{{${k}}}`, String(v)),
          key,
        );
      },
      i18n,
      active: true,
      asking: Object.values(state.tasks).some(
        (task) => task.workspaceId === state.workspaceId && (task.status === "running" || task.status === "confirming"),
      ),
      getStopping: () => false,
      executing: false,
      draft: state.draft,
      approval: options.approvals?.[0]?.approval ?? null,
      currentApprovals: options.approvals ?? [],
      sendWhileRunning: options.sendWhileRunning,
      logChoices: null,
      setLogChoices: vi.fn(),
      messages: state.messages,
      tasks: state.tasks,
      queuedSends: state.queuedSends,
      connections: state.connections,
      runEpoch: 0,
      composerAttachments: options.composerAttachments ?? [],
      chatPrefs: state.chatPrefs,
      plan: null,
      planSession: null,
      candidates: null,
      remoteRoot: null,
      preflight: null,
      permission: "ask",
      envChecks: [],
      attachments: state.attachments,
      focusId: null,
      selectedAttachmentIds: (options.composerAttachments ?? []).map((item) => item.id),
      providers: [],
      server: state.server,
      serverId: state.serverId,
      sessionId: state.sessionId,
      staleTask: null,
      currentScope: () =>
        ({
          workspaceId: state.workspaceId ?? "",
          serverId: state.serverId,
          server: state.server ?? "",
          sessionId: state.sessionId ?? "",
        }) as unknown as ActionScope,
      setDraft: setDraftForCurrent,
      getDraftVersion: (wsId) => draftVersions.get(wsId) ?? 0,
      restoreDraftIfUntouched: (wsId, expectedVersion, text) => {
        const now = useExtremeStore.getState();
        if (now.workspaceId !== wsId) return false;
        if ((draftVersions.get(wsId) ?? 0) !== expectedVersion) return false;
        if (now.draft.trim().length > 0) return false;
        bump(wsId);
        now.setDraftTextFor(wsId, text);
        return true;
      },
      onForegroundEnqueue,
      setNotice: state.setNotice,
      offerAttachmentCleanup: vi.fn(),
      setAskError: (val) => {
        askErrorValue = val;
      },
      setRetryMessage: vi.fn(),
      setAsking: vi.fn(),
      setFocusId: vi.fn(),
      setSelectedAttachmentIds: vi.fn(),
      clearSelectedAttachmentsFor,
      setModel: state.setModel,
      setTaskUsage: state.setTaskUsage,
      upsertTask: state.upsertTask,
      setStaleTask: vi.fn(),
      setRunEpoch: vi.fn(),
      setStoppingIds: vi.fn(),
      setStopOverdueId: vi.fn(),
      pushMessage: state.pushMessage,
      pushUserMessage: (text) => pushUserMessageTo(useExtremeStore.getState().workspaceId ?? "", text),
      pushMessageTo: state.pushMessageTo,
      patchMessage: state.patchMessage,
      patchMessageIn: state.patchMessageIn,
      removeMessageIn: state.removeMessageIn,
      dropClosedApprovals: vi.fn(),
      decideApprovalById,
      openPanel: state.openPanel,
      generatePlan: vi.fn(async () => undefined),
      runPlan: vi.fn(async () => undefined),
      queueSend: state.queueSend,
      dropSend: state.dropSend,
      failSend: state.failSend,
      saveAgentTask: vi.fn(),
      applyTerminalSnapshot: vi.fn(() => false),
      selectionFromStore: () => ({ providerId: "p1", model: "m1", effort: "auto", contextBudget: null }),
      resolveRetrySource: () => null,
      retryNoteFor: () => "",
      openLogFromIntent: vi.fn(async () => ({ opened: false })),
      openPanelFromAction: vi.fn(async () => ""),
      taskSelectionsRef,
      taskIdRef,
      inFlightRef,
      askSeqRef,
      scopeTracker,
      planTaskIdRef,
      stopTasksRef,
      userConfirmedPlansRef,
      runMetaRef,
      streamingReplies,
      streamFilters,
      textBuffers,
      openPendingReply: (_taskId, ownerId) => {
        const id = `pending-${Math.random().toString(36).slice(2)}`;
        useExtremeStore.getState().pushMessageTo(ownerId, {
          id,
          role: "assistant",
          text: "",
          awaitingReply: true,
        });
        return id;
      },
      acknowledgePendingReply: () => undefined,
      agentStepsRef,
      agentCwdRef,
      execRef,
      scopeWorld: () => ({
        workspaceId: useExtremeStore.getState().workspaceId,
        sessionId: useExtremeStore.getState().sessionId,
        workspaces: useExtremeStore.getState().workspaces,
        connections: useExtremeStore.getState().connections,
      }),
      stickToBottom,
      getActiveTaskId: () => "task-1",
    });
    return null;
  }

  return {
    Harness,
    getAsk: () => askApi!.ask,
    getAskError: () => askErrorValue,
    decideApprovalById,
    onForegroundEnqueue,
    clearSelectedAttachmentsFor,
    typeDraft: (text: string) => setDraftForCurrent(text),
  };
}

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("IntersectionObserver", undefined);
  await i18n.changeLanguage("zh-CN");
});

afterEach(() => {
  while (cleanups.length > 0) cleanups.pop()?.();
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

describe("超能模式发送模式、草稿保护与历史定位回归", () => {
  it("查询运行状态期间继续打字，受理上一条补充时不清空新草稿", async () => {
    resetStoreWithWorkspaces([makeWorkspace("ws-a", [], "第一条")], "ws-a", {
      "task-a": makeTask({ id: "task-a", workspaceId: "ws-a", status: "running" }),
    });
    const harness = createAskHarness({ sendWhileRunning: "steer" });
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    cleanups.push(() => act(() => root.unmount()));
    await act(async () => root.render(<harness.Harness />));
    const steer = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
    vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async () => {
      harness.typeDraft("继续输入的新草稿");
      return { taskId: "task-a", server: "A", sessionId: "sess-1", status: "running", model: "m1", content: "", cwd: "/", updatedAt: 2, steps: [] };
    });
    await act(async () => { await harness.getAsk()("第一条"); });
    expect(steer).toHaveBeenCalledWith("task-a", "第一条");
    expect(useExtremeStore.getState().draft).toBe("继续输入的新草稿");
  });

  it("服务卡片入队不会占用输入框正在编辑的草稿与附件", async () => {
    const file: ExtremeAttachment = { id: "att-1", name: "draft.txt", size: 3, text: "abc", state: "ready" };
    resetStoreWithWorkspaces([makeWorkspace("ws-a", [], "未发送", [file])], "ws-a", {
      "task-a": makeTask({ id: "task-a", workspaceId: "ws-a", status: "running" }),
    });
    const harness = createAskHarness({ sendWhileRunning: "queue", composerAttachments: [file] });
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    cleanups.push(() => act(() => root.unmount()));
    await act(async () => root.render(<harness.Harness />));
    vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue({
      taskId: "task-a", server: "A", sessionId: "sess-1", status: "running", model: "m1", content: "", cwd: "/", updatedAt: 2, steps: [],
    });
    await act(async () => { await harness.getAsk()("检查服务", 0, undefined, { preserveComposer: true }); });
    expect(useExtremeStore.getState().draft).toBe("未发送");
    expect(useExtremeStore.getState().queuedSends[0]).toMatchObject({ text: "检查服务", attachments: [] });
    expect(harness.clearSelectedAttachmentsFor).not.toHaveBeenCalled();
  });

  it("场景 1：待审批时显式入队「允许」保留审批不执行；多审批自然语言存在歧义时拦截；带附件运行中提示并排队", async () => {
    const approval1 = makeApproval({ callId: "call-1", stepIndex: 0 });
    const approval2 = makeApproval({ callId: "call-2", stepIndex: 1, command: "rm -rf /tmp/a" });
    const steerSpy = vi.spyOn(opsApi, "aiAgentSteer").mockResolvedValue(true);
    const approveSpy = vi.fn(async () => undefined);

    resetStoreWithWorkspaces([makeWorkspace("ws-a")], "ws-a", {
      "task-1": makeTask({ id: "task-1", workspaceId: "ws-a", status: "confirming" }),
    });

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    cleanups.push(() => {
      act(() => root.unmount());
      holder.remove();
    });

    // 1a) 显式选择「完成后发送」发送「允许」：不触发审批、不触发 steer，原消息进队列
    const queueHarness = createAskHarness({
      sendWhileRunning: "queue",
      approvals: [approval1],
      decideApprovalById: approveSpy,
    });
    await act(async () => root.render(<queueHarness.Harness />));
    await act(async () => {
      await queueHarness.getAsk()("允许", 0, undefined, { sendMode: "queue" });
    });
    expect(approveSpy).not.toHaveBeenCalled();
    expect(steerSpy).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().queuedSends).toHaveLength(1);
    expect(useExtremeStore.getState().queuedSends[0].text).toBe("允许");
    expect(useExtremeStore.getState().queuedSends[0].workspaceId).toBe("ws-a");
    expect(queueHarness.onForegroundEnqueue).toHaveBeenCalledWith("ws-a");

    // 1b) 存在 2 项待审批时，自然语言「允许」存在歧义：不静默审批任何一项，提示使用审批卡
    const multiHarness = createAskHarness({
      sendWhileRunning: "steer",
      approvals: [approval1, approval2],
      decideApprovalById: approveSpy,
    });
    await act(async () => root.render(<multiHarness.Harness />));
    let accepted = true;
    await act(async () => {
      accepted = await multiHarness.getAsk()("允许");
    });
    expect(accepted).toBe(false);
    expect(approveSpy).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().notice).toContain("2");
    expect(useExtremeStore.getState().notice).toContain("审批卡");

    // 1c) ComposerPanel 在运行中且携带附件时：发送前明确提示「有附件，将在本轮完成后发送」
    const onSend = vi.fn();
    await act(async () => {
      root.render(
        <ComposerPanel
          draft="带附件一起查"
          onDraftChange={vi.fn()}
          onSend={onSend}
          onCancel={vi.fn()}
          busy
          running
          connected
          sendWhileRunning="steer"
          onSendWhileRunningChange={vi.fn()}
          onOpenAttachments={vi.fn()}
          selectedAttachments={["deploy.yaml"]}
          onRemoveAttachment={vi.fn()}
          focusLabel={null}
          onClearFocus={vi.fn()}
          permission="ask"
          onPermissionChange={vi.fn()}
          contextMode="session"
          onContextModeChange={vi.fn()}
          picked={[]}
          onRemovePicked={vi.fn()}
          providers={[]}
          providerId={null}
          onProviderChange={vi.fn()}
          modelSettings={{}}
          onModelSettingChange={vi.fn()}
          maxRows={8}
          minRows={2}
        />,
      );
    });
    expect(holder.querySelector('[data-testid="extreme-attachments-queue-hint"]')?.textContent).toContain(
      "有附件，将在本轮完成后发送",
    );

    // 1d) 带附件入队保留原消息、附件快照和所属对话，并清空输入框附件勾选
    const fileAtt: ExtremeAttachment = {
      id: "att-1",
      name: "deploy.yaml",
      size: 64,
      text: "services: {}",
      state: "ready",
    };
    resetStoreWithWorkspaces([makeWorkspace("ws-a", [], "", [fileAtt])], "ws-a", {
      "task-1": makeTask({ id: "task-1", workspaceId: "ws-a", status: "running" }),
    });
    vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue({
      taskId: "task-1",
      server: "prod",
      sessionId: "sess-1",
      status: "running",
      model: "m1",
      content: "",
      cwd: "/srv",
      updatedAt: 2,
      steps: [],
    });
    const attHarness = createAskHarness({
      sendWhileRunning: "steer",
      composerAttachments: [fileAtt],
    });
    await act(async () => root.render(<attHarness.Harness />));
    await act(async () => {
      await attHarness.getAsk()("按附件配置排查");
    });
    const queued = useExtremeStore.getState().queuedSends;
    expect(queued).toHaveLength(1);
    expect(queued[0].workspaceId).toBe("ws-a");
    expect(queued[0].text).toBe("按附件配置排查");
    expect(queued[0].attachments.map((a) => a.id)).toEqual(["att-1"]);
    expect(attHarness.clearSelectedAttachmentsFor).toHaveBeenCalledWith("ws-a", ["att-1"]);
  });

  it("场景 2：对话 A 补充提交后切到 B 写新草稿再失败，保护 B 的草稿；同对话输入新草稿后失败同样保护；支持重试与恢复到输入框", async () => {
    let rejectFirst!: (reason: Error) => void;
    const firstPromise = new Promise<boolean>((_, reject) => {
      rejectFirst = reject;
    });
    vi.spyOn(opsApi, "aiAgentSnapshot").mockResolvedValue({
      taskId: "task-a",
      server: "prod",
      sessionId: "sess-1",
      status: "running",
      model: "m1",
      content: "",
      cwd: "/srv",
      updatedAt: 2,
      steps: [],
    });
    const steerSpy = vi.spyOn(opsApi, "aiAgentSteer").mockReturnValueOnce(firstPromise);

    resetStoreWithWorkspaces(
      [makeWorkspace("ws-a", [], "补充 A1"), makeWorkspace("ws-b", [], "")],
      "ws-a",
      { "task-a": makeTask({ id: "task-a", workspaceId: "ws-a", status: "running" }) },
    );

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    cleanups.push(() => {
      act(() => root.unmount());
      holder.remove();
    });

    const harness = createAskHarness({ sendWhileRunning: "steer" });
    await act(async () => root.render(<harness.Harness />));

    // 1) 在对话 A 发起补充提交
    let submitPromise!: Promise<boolean>;
    await act(async () => {
      submitPromise = harness.getAsk()("补充 A1");
    });

    // 2) 在异步返回前切到对话 B 并输入新草稿
    await act(async () => {
      useExtremeStore.getState().openWorkspace("ws-b");
      harness.typeDraft("B 的新草稿");
    });
    expect(useExtremeStore.getState().workspaceId).toBe("ws-b");
    expect(useExtremeStore.getState().draft).toBe("B 的新草稿");

    // 3) 对话 A 的提交失败：B 的草稿毫发无损，失败状态留在 A 的原消息上
    await act(async () => {
      rejectFirst(new Error("网络波动"));
      await submitPromise;
    });
    expect(useExtremeStore.getState().workspaceId).toBe("ws-b");
    expect(useExtremeStore.getState().draft).toBe("B 的新草稿");
    const wsA = useExtremeStore.getState().workspaces.find((w) => w.id === "ws-a")!;
    const failedMsgA = wsA.messages.find((m) => m.role === "user" && m.text === "补充 A1")!;
    expect(failedMsgA.deliveryError).toContain("网络波动");

    // 4) 切回对话 A：渲染原失败消息，确认提供「重试」与「恢复到输入框」；恢复到输入框不清除失败状态
    await act(async () => {
      useExtremeStore.getState().openWorkspace("ws-a");
    });
    const onRestore = vi.fn((msg: ExtremeMessage) => {
      harness.typeDraft(msg.text);
    });
    const onResend = vi.fn(async (msg: ExtremeMessage) => {
      await harness.getAsk()(msg, 0, undefined, {
        workspaceId: "ws-a",
        retryUndelivered: msg,
      });
    });
    await act(async () => {
      root.render(
        <div>
          <harness.Harness />
          <MessageList
            workspaceId="ws-a"
            messages={useExtremeStore.getState().messages}
            asking={false}
            onResendMessage={(msg) => void onResend(msg)}
            onRestoreMessageToDraft={onRestore}
          />
        </div>,
      );
    });
    const restoreBtn = holder.querySelector<HTMLButtonElement>('[data-testid="extreme-message-restore-draft"]')!;
    const retryBtn = holder.querySelector<HTMLButtonElement>('[data-testid="extreme-message-retry-send"]')!;
    expect(restoreBtn.textContent).toContain("恢复到输入框");
    expect(retryBtn.textContent).toContain("重试");

    await act(async () => restoreBtn.click());
    expect(useExtremeStore.getState().draft).toBe("补充 A1");
    // 仅恢复到输入框时，原消息的失败状态必须保留直到重试被接受
    expect(useExtremeStore.getState().messages.find((m) => m.id === failedMsgA.id)?.deliveryError).toContain("网络波动");

    // 点击「重试」被接受后才清除原消息的失败状态
    steerSpy.mockResolvedValueOnce(true);
    await act(async () => retryBtn.click());
    expect(useExtremeStore.getState().messages.find((m) => m.id === failedMsgA.id)?.deliveryError).toBeNull();

    // 5) 同一对话提交后立刻输入新草稿，随后提交失败：保留新草稿不被覆盖
    let rejectSecond!: (reason: Error) => void;
    const secondPromise = new Promise<boolean>((_, reject) => {
      rejectSecond = reject;
    });
    steerSpy.mockReturnValueOnce(secondPromise);
    let secondSubmit!: Promise<boolean>;
    await act(async () => {
      secondSubmit = harness.getAsk()("补充 A2");
    });
    await act(async () => {
      harness.typeDraft("A 正在写的新草稿");
    });
    await act(async () => {
      rejectSecond(new Error("超时"));
      await secondSubmit;
    });
    expect(useExtremeStore.getState().draft).toBe("A 正在写的新草稿");
    const failedMsgA2 = useExtremeStore.getState().messages.find((m) => m.text === "补充 A2")!;
    expect(failedMsgA2.deliveryError).toContain("超时");
  });

  it("场景 4：历史与桌面通知进入较早执行时，正文与右栏指向同一次执行；切换对话后旧定位取消且不再触发", async () => {
    vi.useFakeTimers();
    const olderTask = makeTask({
      id: "task-old",
      workspaceId: "ws-a",
      status: "done",
      steps: [
        {
          id: "agent-0",
          kind: "tool",
          sourceTool: "run_shell",
          title: "旧任务命令",
          detail: "只读",
          command: "echo old-run-output",
          state: "success",
          stdout: "old-run-output",
          stderr: "",
          exitCode: 0,
        },
      ],
    });
    const latestTask = makeTask({
      id: "task-new",
      workspaceId: "ws-a",
      status: "done",
      steps: [
        {
          id: "agent-0",
          kind: "tool",
          sourceTool: "run_shell",
          title: "最新任务命令",
          detail: "只读",
          command: "echo latest-run-output",
          state: "success",
          stdout: "latest-run-output",
          stderr: "",
          exitCode: 0,
        },
      ],
    });
    const wsAMessages: ExtremeMessage[] = [
      { id: "msg-old", role: "assistant", taskId: "task-old", text: "较早执行的结论" },
      { id: "msg-new", role: "assistant", taskId: "task-new", text: "最新执行的结论" },
    ];
    const wsBMessages: ExtremeMessage[] = [
      { id: "msg-b", role: "assistant", text: "对话 B 内容" },
    ];

    resetStoreWithWorkspaces(
      [makeWorkspace("ws-a", wsAMessages), makeWorkspace("ws-b", wsBMessages)],
      "ws-a",
      { "task-old": olderTask, "task-new": latestTask },
    );

    const openPaneTab = vi.fn();
    const scrollIntoViewMock = vi.fn();
    const ensureMountedSpy = vi.fn(() => true);
    let setHistoryFocusExternal!: (next: HistoryLocateTarget | null) => void;

    function LocateHarness() {
      const workspaceId = useExtremeStore((s) => s.workspaceId);
      const messages = useExtremeStore((s) => s.messages);
      const tasks = useExtremeStore((s) => s.tasks);
      const focusTaskId = useExtremeStore((s) => s.focusTaskId);
      const focusTaskRequest = useExtremeStore((s) => s.focusTaskRequest);
      const clearFocusTask = useExtremeStore((s) => s.clearFocusTask);
      const setNotice = useExtremeStore((s) => s.setNotice);

      const [historyFocus, setHistoryFocus] = useState<HistoryLocateTarget | null>(null);
      setHistoryFocusExternal = setHistoryFocus;
      const [outputSelection, setOutputSelection] = useState<CommandOutputTarget | null>(null);
      const outputSelectionNonceRef = useRef(0);
      const scrollRef = useRef<HTMLDivElement | null>(null);
      const stickToBottom = useRef(true);
      const windowControllerRef = useRef<MessageWindowController | null>({
        ensureMessageMounted: ensureMountedSpy,
        jumpToBottom: vi.fn(),
        jumpToTurnIndex: vi.fn(),
        getStats: vi.fn(() => ({
          windowed: false,
          totalMessages: messages.length,
          totalTurns: messages.length,
          mountedTurns: messages.length,
          start: 0,
          end: messages.length,
          topSpacerPx: 0,
          bottomSpacerPx: 0,
          totalHeightPx: 0,
          direction: "idle" as const,
        })),
      });

      useTaskLocate({
        active: true,
        workspaceId,
        messages,
        historyFocus,
        setHistoryFocus,
        focusTaskId,
        focusTaskRequest,
        clearFocusTask,
        scrollRef,
        stickToBottom,
        windowControllerRef,
        outputSelectionNonceRef,
        setOutputSelection,
        openPaneTab,
        setNotice,
        t: (k) => k,
      });

      const activeTask = tasks["task-new"];
      const outputTask =
        outputSelection?.workspaceId === workspaceId
          ? tasks[outputSelection.taskId] ?? activeTask
          : activeTask;

      return (
        <div>
          <div ref={scrollRef} data-testid="chat-scroll-box">
            {messages.map((m) => (
              <div
                key={m.id}
                id={`extreme-message-${m.id}`}
                ref={(el) => {
                  if (el) el.scrollIntoView = scrollIntoViewMock;
                }}
              >
                {m.text}
              </div>
            ))}
          </div>
          <div data-testid="right-output-box" data-output-task={outputTask?.id}>
            <CommandOutput key={`${workspaceId}:${outputTask?.id}`} task={outputTask} />
          </div>
        </div>
      );
    }

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    cleanups.push(() => {
      act(() => root.unmount());
      holder.remove();
    });

    await act(async () => root.render(<LocateHarness />));

    // 1) 从历史进入较早执行 task-old：滚动到 msg-old，且右栏指向 task-old（非 latestTask）
    await act(async () => {
      setHistoryFocusExternal({ workspaceId: "ws-a", taskId: "task-old", nonce: 1 });
    });
    await act(async () => {
      vi.advanceTimersByTime(50);
    });
    expect(ensureMountedSpy).toHaveBeenCalledWith("msg-old");
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);
    expect(openPaneTab).toHaveBeenCalledWith("terminal", "output");
    expect(holder.querySelector('[data-testid="right-output-box"]')?.getAttribute("data-output-task")).toBe("task-old");
    expect(holder.querySelector('[data-testid="right-output-box"]')?.textContent).toContain("旧任务命令");

    // 2) 从桌面通知再次定位较早执行 task-old：消费前切到对话 B，验证旧定位被取消，切回 A 后不再触发滚动
    scrollIntoViewMock.mockClear();
    await act(async () => {
      useExtremeStore.getState().setFocusTaskId("task-old", { workspaceId: "ws-a" });
    });
    // 立刻切到对话 B（在 timer 触发前切走）
    await act(async () => {
      useExtremeStore.getState().openWorkspace("ws-b");
    });
    await act(async () => {
      vi.advanceTimersByTime(100);
    });
    expect(scrollIntoViewMock).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().focusTaskRequest).toBeNull();

    // 切回对话 A：已被取消的旧定位绝不再触发
    await act(async () => {
      useExtremeStore.getState().openWorkspace("ws-a");
      vi.advanceTimersByTime(100);
    });
    expect(scrollIntoViewMock).not.toHaveBeenCalled();
  });
});
