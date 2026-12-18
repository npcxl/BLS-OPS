/**
 * @vitest-environment happy-dom
 */
import { act } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { TaskRunResult } from "../TaskRunResult";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentPlan } from "@/api/types/agent";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import type { DeployStep } from "../deploy-plan";
import { finishToolBatch, type MessagePart } from "../message-parts";
import { MessageList } from "../MessageList";
import type { TaskCardModel } from "../task-view";
import { hasVisibleProse, resolveTurnWaitLabel } from "../turn-wait-state";

const cleanups: Array<() => void> = [];

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("IntersectionObserver", undefined);
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  await i18n.changeLanguage("zh-CN");
});

afterEach(() => {
  while (cleanups.length > 0) cleanups.pop()?.();
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function makeStep(overrides: Partial<DeployStep> = {}): DeployStep {
  return {
    id: "agent-0",
    kind: "tool",
    sourceTool: "run_shell",
    title: "检查容器状态",
    detail: "只读",
    command: "docker ps",
    state: "success",
    stdout: "Up 4 days",
    stderr: "",
    exitCode: 0,
    elapsedMs: 600,
    ...overrides,
  };
}

function makeTask(
  steps: DeployStep[],
  overrides: Partial<TaskCardModel> = {},
): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "巡检",
    workspaceId: "ws-1",
    goal: "检查服务",
    status: "running",
    result: "",
    server: "aliyun",
    sessionId: "sess-1",
    createdAt: 1,
    updatedAt: 2,
    steps,
    artifacts: [],
    runtimePhase: null,
    ...overrides,
  };
}

function makePlan(state: "pending" | "running" | "done" = "pending"): AgentPlan {
  return {
    understanding: "检查容器与端口",
    summary: "巡检计划",
    prerequisites: [],
    revision: 1,
    createdAt: 1,
    updatedAt: 1,
    steps: [{ id: "p1", title: "检查容器状态", action: "docker ps", verify: "已获取列表", state }],
  };
}

async function mountMessages(props: {
  messages: ExtremeMessage[];
  asking: boolean;
  workspaceId?: string;
  tasks?: Record<string, TaskCardModel>;
  onOpenOutput?: (taskId: string, stepId?: string) => void;
}) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  cleanups.push(() => {
    act(() => root.unmount());
    holder.remove();
  });
  await act(async () => {
    root.render(<MessageList {...props} />);
  });
  return {
    holder,
    rerender: async (next: typeof props) => {
      await act(async () => {
        root.render(<MessageList {...next} />);
      });
    },
  };
}

function reportText(task: TaskCardModel) {
  const holder = document.createElement("div");
  holder.innerHTML = renderToStaticMarkup(<TaskRunResult task={task} />);
  return holder.textContent;
}

describe("对话中的检查依据和验证结果", () => {
  it("显示最新的真实检查摘录，可定位到该步骤；中断前的旧结果不会展示", async () => {
    vi.useFakeTimers();
    const step = makeStep({
      risk: "read", title: "查看展位渲染服务日志", command: "journalctl -u booth-render.service",
      stdout: "应用连接数据库超时\n下面是完整日志",
    });
    const onOpenOutput = vi.fn();
    const messages: ExtremeMessage[] = [{
      id: "live-reply", role: "assistant", taskId: "task-1", text: "",
      parts: [{ kind: "step", id: "p0", taskId: "task-1", stepIndex: 0 }],
    }];
    const props = { asking: true, messages, workspaceId: "ws-1", onOpenOutput };
    const { holder, rerender } = await mountMessages({ ...props, tasks: { "task-1": makeTask([step]) } });
    expect(holder.textContent).not.toContain("思考中");
    expect(holder.textContent).not.toContain("最近检查");
    await act(async () => { vi.advanceTimersByTime(220); });
    expect(holder.textContent).toContain("最近检查 · 应用连接数据库超时");
    expect(holder.textContent).not.toContain("下面是完整日志");
    const evidence = [...holder.querySelectorAll("button")].find((button) => button.textContent === "查看依据");
    expect(evidence).toBeDefined();
    act(() => evidence!.click());
    expect(onOpenOutput).toHaveBeenCalledWith("task-1", "agent-0");
    await rerender({ ...props, tasks: { "task-1": makeTask([{ ...step, stale: true }]) } });
    expect(holder.textContent).not.toContain("最近检查");
  });

  it("报告只在任务工具展示，同名服务在另一台服务器上的记录不会显示为通过", async () => {
    const write = makeStep({ risk: "write", title: "更新应用配置", serverId: "server-a" });
    const check = makeStep({ id: "agent-1", risk: "read", title: "检查服务状态", serverId: "server-a" });
    const messages: ExtremeMessage[] = [{
      id: "final-reply", role: "assistant", taskId: "task-1", text: "更新完毕。",
    }];
    const task = makeTask([write, check], {
      status: "done",
      outcome: { level: "verified", reason: "改动后做了只读验证。", evidence: ["#1 更新应用配置", "#2 检查服务状态"] },
    });
    const props = { asking: false, messages, workspaceId: "ws-1" };
    const { holder } = await mountMessages({ ...props, tasks: { "task-1": task } });
    expect(holder.querySelector('[aria-label="执行与验证"]')).toBeNull();
    expect(holder.textContent).not.toContain("操作记录与报告");
    const result = () => reportText(task);
    expect(result()).toContain("执行情况 · 1 项成功");
    expect(result()).toContain("验证结果 · 检查服务状态 (通过)");
    const other = reportText({ ...task, steps: [write, { ...check, serverId: "server-b" }] });
    expect(other).toContain("缺少可确认的验证记录");
    expect(other).not.toContain("(通过)");
  });

  it("部署执行成功后，明确显示单独失败的检查", async () => {
    const task = makeTask([
      makeStep({ id: "apply", kind: "up", title: "替换前端文件" }),
      makeStep({ id: "verify", kind: "verify", title: "检查网站响应", state: "failed" }),
    ], { source: undefined, kind: "deploy", status: "failed" });
    const { holder } = await mountMessages({
      asking: false, tasks: { "task-1": task },
      messages: [{ id: "deploy-result", role: "assistant", taskId: "task-1", text: "部署结果。" }],
    });
    expect(holder.querySelector('[aria-label="执行与验证"]')).toBeNull();
    const result = reportText(task);
    expect(result).toContain("执行情况 · 1 项成功");
    expect(result).toContain("验证结果 · 检查网站响应 (未通过)");
  });
});

describe("turn-wait-state 状态交接纯函数", () => {
  it("没有明确计划时，新一轮模型请求保持思考态，有无工具都一致", () => {
    const phase = {
      allowWait: true,
      streaming: true,
      taskEnded: false,
      hasActiveStep: false,
      hasOpenStepBatch: false,
      waitingQuestion: false,
      hasVisibleContent: true,
      latestPartKind: "text",
      runtimePhase: "model_requesting",
    } as const;
    expect(resolveTurnWaitLabel({ ...phase, hasSteps: true })).toBe("思考中");
    expect(resolveTurnWaitLabel({ ...phase, hasSteps: false })).toBe("思考中");
    expect(resolveTurnWaitLabel({ ...phase, hasSteps: true, taskEnded: true })).toBeNull();
  });

  it("空白增量、私有推理与被过滤的内部计划话术都不算可见正文开始", () => {
    expect(hasVisibleProse("")).toBe(false);
    expect(hasVisibleProse("   \n\t  ")).toBe(false);
    expect(hasVisibleProse("内部推理草稿", { phase: "reasoning" })).toBe(false);
    expect(hasVisibleProse("analysis text", { phase: "analysis" })).toBe(false);
    expect(hasVisibleProse("计划已登记。")).toBe(false);
    expect(hasVisibleProse("已为本轮登记执行计划。")).toBe(false);
    expect(hasVisibleProse("计划已登记，我先检查容器状态。")).toBe(true);
    expect(hasVisibleProse("结")).toBe(true);
  });

  it("前端缓冲仍在渐显正文或当前正文段无新阶段事件时，计划待执行步骤也不能覆盖正文", () => {
    const plan = makePlan("pending");
    expect(
      resolveTurnWaitLabel({
        allowWait: true,
        streaming: true,
        taskEnded: false,
        hasActiveStep: false,
        hasOpenStepBatch: false,
        waitingQuestion: false,
        isRevealingText: true,
        hasVisibleContent: true,
        hasSteps: true,
        plan,
        latestPartKind: "text",
        runtimePhase: "model_requesting",
      }),
    ).toBeNull();

    expect(
      resolveTurnWaitLabel({
        allowWait: true,
        streaming: true,
        taskEnded: false,
        hasActiveStep: false,
        hasOpenStepBatch: false,
        waitingQuestion: false,
        isRevealingText: false,
        isStreamingText: true,
        hasVisibleContent: true,
        hasSteps: true,
        plan,
        latestPartKind: "text",
        runtimePhase: null,
      }),
    ).toBeNull();

    // 明确收到新一轮模型请求阶段事件后，才允许在旧正文下方显示「正在准备执行…」
    expect(
      resolveTurnWaitLabel({
        allowWait: true,
        streaming: true,
        taskEnded: false,
        hasActiveStep: false,
        hasOpenStepBatch: false,
        waitingQuestion: false,
        isRevealingText: false,
        hasVisibleContent: true,
        hasSteps: true,
        plan,
        latestPartKind: "text",
        runtimePhase: "model_requesting",
      }),
    ).toBe("正在准备执行…");
  });
});

describe("流式正文与等待提示统一交接验收", () => {
  it("命令成功后再次请求模型，思考提示独占一行，展开命令时仍在最后", async () => {
    vi.useFakeTimers();
    const parts = finishToolBatch([{ kind: "step", id: "s0", taskId: "task-1", stepIndex: 0 }], "task-1");
    const { holder } = await mountMessages({
      workspaceId: "ws-1", asking: true,
      tasks: { "task-1": makeTask([makeStep()], { runtimePhase: "model_requesting" }) },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: "", parts }],
    });
    await act(async () => { vi.advanceTimersByTime(220); });
    const head = holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    const stage = holder.querySelector('[data-testid="extreme-turn-wait"]');
    expect(stage?.textContent).toBe("思考中");
    expect(head.textContent).not.toContain("思考中");
    expect(head.parentElement?.nextElementSibling).toBe(stage);
    await act(async () => head.click());
    expect(head.parentElement?.nextElementSibling).toBe(stage);
    expect(holder.querySelectorAll('[data-testid="extreme-turn-wait"]')).toHaveLength(1);
  });

  it("验收 1：工具结束 → 等待 → 正文首字同帧撤掉提示 → 停顿一秒不回弹 → 继续出字 → 完成", async () => {
    vi.useFakeTimers();
    const stepPart: MessagePart = { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "检查容器状态" };
    const closedParts = finishToolBatch([stepPart], "task-1");
    const task = makeTask([makeStep()]);

    const { holder, rerender } = await mountMessages({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": task },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: "", parts: closedParts }],
    });

    // 批次结束的瞬间不闪现“思考中”，稳定后在步骤下方独立显示。
    expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    expect(holder.textContent).not.toContain("正在整理结果");
    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("正在整理结果");

    const waiting = holder.querySelector('[data-testid="extreme-turn-wait"]');
    expect(waiting?.previousElementSibling?.classList.contains("extreme-core-step-group")).toBe(true);
    expect(waiting?.querySelector(".extreme-text-sweep")).toBeTruthy();
    expect(waiting?.querySelectorAll(".extreme-wait-dots i")).toHaveLength(3);
    expect(waiting?.closest("button")).toBeNull();

    // 2) 先来空白/被过滤内部话术：不算正文开始，仍保持「正在整理结果」
    const blankTextParts: MessagePart[] = [
      ...closedParts,
      { kind: "text", id: "t-final", text: "   \n" },
    ];
    await rerender({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": task },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: "   \n", parts: blankTextParts }],
    });
    expect(holder.textContent).toContain("正在整理结果");

    // 3) 正文首个可见字符到达：同一次渲染立刻撤掉「正在整理结果」
    const firstCharParts: MessagePart[] = [
      ...closedParts,
      { kind: "text", id: "t-final", text: "结" },
    ];
    await rerender({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": { ...task, runtimePhase: null } },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: "结", parts: firstCharParts }],
    });
    expect(holder.textContent).toContain("结");
    expect(holder.textContent).not.toContain("正在整理结果");
    expect(holder.textContent).not.toContain("思考中");

    // 4) 中途停顿 1 秒（1000ms）：不靠静默计时重新挂出提示
    await act(async () => {
      vi.advanceTimersByTime(1000);
    });
    expect(holder.textContent).not.toContain("正在整理结果");
    expect(holder.textContent).not.toContain("思考中");
    expect(holder.textContent).not.toContain("正在处理");

    // 5) 继续出字并完成
    const fullText = "结论：当前所有容器均运行正常，未发现异常重启。";
    const fullParts: MessagePart[] = [
      ...closedParts,
      { kind: "text", id: "t-final", text: fullText },
    ];
    await rerender({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": { ...task, runtimePhase: null } },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: fullText, parts: fullParts }],
    });
    expect(holder.textContent).not.toContain("正在整理结果");

    await rerender({
      workspaceId: "ws-1",
      asking: false,
      tasks: { "task-1": { ...task, status: "done", runtimePhase: null } },
      messages: [{ id: "m1", role: "assistant", taskId: "task-1", text: fullText, parts: fullParts }],
    });
    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(holder.textContent).toContain("未发现异常重启");
    expect(holder.textContent).not.toContain("正在整理结果");
    expect(holder.textContent).not.toContain("思考中");
  });

  it("验收 2：先说一句进度 → 新一轮明确等待阶段 → 工具启动同帧撤掉提示", async () => {
    vi.useFakeTimers();
    const planPart: MessagePart = { kind: "plan", id: "plan-1", taskId: "task-1", plan: makePlan("pending") };
    const progressPart: MessagePart = { kind: "text", id: "t-progress", text: "我先检查容器状态。" };
    const task = makeTask([], { runtimePhase: null });

    const { holder, rerender } = await mountMessages({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": task },
      messages: [{ id: "m2", role: "assistant", taskId: "task-1", text: progressPart.text, parts: [planPart, progressPart] }],
    });

    // 正在输出/停顿在同一段进度文字时，即使计划有 pending 步骤，也不挂等待提示
    await act(async () => {
      vi.advanceTimersByTime(500);
    });
    expect(holder.textContent).toContain("我先检查容器状态。");
    expect(holder.textContent).not.toContain("正在准备执行");
    expect(holder.textContent).not.toContain("正在处理");

    // 收到新一轮模型请求阶段事件（runtimePhase: "model_requesting"）：200ms 后在旧正文下方展示「正在准备执行…」
    await rerender({
      workspaceId: "ws-1",
      asking: true,
      tasks: { "task-1": { ...task, runtimePhase: "model_requesting" } },
      messages: [{ id: "m2", role: "assistant", taskId: "task-1", text: progressPart.text, parts: [planPart, progressPart] }],
    });
    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("正在准备执行…");

    // 工具启动：同一次渲染撤掉等待提示，交由单行步骤条承接反馈
    const runningStepPart: MessagePart = {
      kind: "step",
      id: "s0",
      taskId: "task-1",
      stepIndex: 0,
      planStepId: "p1",
      label: "检查容器状态",
    };
    await rerender({
      workspaceId: "ws-1",
      asking: true,
      tasks: {
        "task-1": makeTask([makeStep({ state: "running", planStepId: "p1" })], {
          runtimePhase: "executing",
        }),
      },
      messages: [
        {
          id: "m2",
          role: "assistant",
          taskId: "task-1",
          text: progressPart.text,
          parts: [planPart, progressPart, runningStepPart],
        },
      ],
    });
    expect(holder.textContent).not.toContain("正在准备执行");
    expect(holder.querySelector(".extreme-core-step-group-head")).toBeTruthy();
  });

  it("等首段正文时私有推理与被过滤内部标记保持「思考中」，切换对话隔离计时状态", async () => {
    vi.useFakeTimers();
    const { holder, rerender } = await mountMessages({
      workspaceId: "ws-a",
      asking: true,
      messages: [
        {
          id: "m-init",
          role: "assistant",
          text: "计划已登记。",
          parts: [
            { kind: "text", id: "t-reason", phase: "reasoning", text: "内部思考" },
            { kind: "text", id: "t-chatter", text: "计划已登记。" },
          ],
        },
      ],
    });

    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("思考中");

    // 切到另一条对话 ws-b：计时器复位，不会把旧对话已经到点的「思考中」直接带过去
    await rerender({
      workspaceId: "ws-b",
      asking: true,
      messages: [{ id: "m-init", role: "assistant", text: "" }],
    });
    expect(holder.textContent).not.toContain("思考中");

    // 新对话真正等满 200ms 才出现「思考中」，且首字到达同帧撤掉
    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("思考中");

    await rerender({
      workspaceId: "ws-b",
      asking: true,
      messages: [{ id: "m-init", role: "assistant", text: "好" }],
    });
    expect(holder.textContent).not.toContain("思考中");
    expect(holder.textContent).toContain("好");
  });
});
