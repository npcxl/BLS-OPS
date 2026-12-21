import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentPlan } from "@/api/types/agent";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { MessageList } from "../MessageList";
import { PlanCard } from "../PlanCard";
import type { DeployStep } from "../deploy-plan";
import { finishToolBatch, type MessagePart } from "../message-parts";
import type { TaskCardModel } from "../task-view";
import {
  resolveTurnWaitLabel,
  nextPlannedAction,
  stripInternalPlanChatter,
  summarizeUnfinishedPlan,
} from "../turn-wait-state";
import type { ApprovalEntry } from "../view/types";

function makePlan(
  states: [AgentPlan["steps"][number]["state"], AgentPlan["steps"][number]["state"]] = [
    "pending",
    "pending",
  ],
): AgentPlan {
  return {
    understanding: "排查服务状态与错误日志",
    summary: "并行检查服务状态和错误日志",
    prerequisites: [],
    revision: 1,
    createdAt: 1,
    updatedAt: 1,
    steps: [
      {
        id: "s1",
        title: "检查服务状态",
        action: "检查 nginx 与容器状态",
        verify: "确认运行状态",
        kind: "probe",
        state: states[0],
      },
      {
        id: "s2",
        title: "检查错误日志",
        action: "检查近期错误日志",
        verify: "定位报错原因",
        kind: "probe",
        state: states[1],
      },
    ],
  };
}

function makeTask(overrides: Partial<TaskCardModel> = {}): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "prod · 检测",
    goal: "排查服务状态与错误日志",
    status: "running",
    result: "",
    server: "prod",
    sessionId: "sess-1",
    createdAt: 1,
    updatedAt: 1,
    steps: [],
    artifacts: [],
    ...overrides,
  };
}

function makeStep(overrides: Partial<DeployStep> = {}): DeployStep {
  return {
    id: "agent-0",
    kind: "tool",
    title: "检查 nginx 状态",
    detail: "",
    command: "systemctl status nginx",
    state: "running",
    stdout: "",
    stderr: "",
    elapsedMs: 0,
    ...overrides,
  };
}

describe("turn-wait-state 纯函数", () => {
  it("默认省略「计划已登记」内部过程并保留有用的进度说明，且不碰代码块", () => {
    expect(stripInternalPlanChatter("计划已登记。")).toBe("");
    expect(stripInternalPlanChatter("计划已登记（rev 1，2 步）：s1, s2。")).toBe("");
    expect(
      stripInternalPlanChatter("计划已登记，我先并行检查服务状态和错误日志。"),
    ).toBe("我先并行检查服务状态和错误日志。");
    expect(
      stripInternalPlanChatter("先登记计划，然后并行排查服务状态和错误日志。"),
    ).toBe("并行排查服务状态和错误日志。");
    expect(stripInternalPlanChatter("我先并行检查服务状态和错误日志。")).toBe(
      "我先并行检查服务状态和错误日志。",
    );
    expect(stripInternalPlanChatter("Plan recorded. Checking services and logs now.")).toBe(
      "Checking services and logs now.",
    );
    const withCode = "```txt\n计划已登记。\n```\n\n我先并行检查服务状态和错误日志。";
    expect(stripInternalPlanChatter(withCode)).toBe(withCode);
  });

  it("按后端实际阶段返回唯一等待文案，绝不编造排队或提前切整理结果", () => {
    const plan0of2 = makePlan(["pending", "pending"]);
    const plan1of2 = makePlan(["done", "pending"]);
    const plan2of2 = makePlan(["done", "done"]);

    const base = {
      allowWait: true,
      streaming: true,
      taskEnded: false,
      hasActiveStep: false,
      hasOpenStepBatch: false,
      waitingQuestion: false,
      hasVisibleContent: true,
      plan: plan0of2,
      latestPartKind: "text" as const,
    };

    expect(resolveTurnWaitLabel({ ...base, runtimePhase: "model_requesting" })).toBe(
      "正在准备执行…",
    );
    expect(resolveTurnWaitLabel({ ...base, runtimePhase: null })).toBe("正在处理…");
    expect(resolveTurnWaitLabel({ ...base, runtimePhase: "queued" })).toBe("等待执行…");

    // 两个阶段之间的空档（步骤 1 结束、步骤 2 仍待执行）：不是「正在整理结果」
    expect(
      resolveTurnWaitLabel({
        ...base,
        plan: plan1of2,
        latestPartKind: "tool-batch-end",
        runtimePhase: "model_requesting",
      }),
    ).toBe("正在准备执行…");

    // 工具全部结束后确实在生成结论：切换成「正在整理结果」
    expect(
      resolveTurnWaitLabel({
        ...base,
        plan: plan2of2,
        latestPartKind: "tool-batch-end",
        runtimePhase: "model_requesting",
      }),
    ).toBe("正在整理结果");

    // 纯文字轮次（没有任务步骤）：工具批次结束后不再挂「正在整理结果」，避免收尾空转闪烁
    expect(
      resolveTurnWaitLabel({
        ...base,
        plan: plan2of2,
        latestPartKind: "tool-batch-end",
        hasSteps: false,
        runtimePhase: "model_requesting",
      }),
    ).toBeNull();

    // 活动步骤 / 开放批次 / 待回答提问 / 禁止等待 / 终态：一律撤掉
    expect(resolveTurnWaitLabel({ ...base, hasActiveStep: true, runtimePhase: "model_requesting" })).toBeNull();
    expect(resolveTurnWaitLabel({ ...base, hasOpenStepBatch: true, runtimePhase: "model_requesting" })).toBeNull();
    expect(resolveTurnWaitLabel({ ...base, waitingQuestion: true, runtimePhase: "model_requesting" })).toBeNull();
    expect(resolveTurnWaitLabel({ ...base, allowWait: false, runtimePhase: "model_requesting" })).toBeNull();
    expect(resolveTurnWaitLabel({ ...base, taskEnded: true, runtimePhase: "model_requesting" })).toBeNull();
  });

  it("终态仍有待执行计划步骤时准确计数并只提取真实阻塞原因", () => {
    expect(
      summarizeUnfinishedPlan({
        plan: makePlan(["pending", "pending"]),
        streaming: true,
        taskEnded: false,
      }),
    ).toBeNull();

    expect(
      summarizeUnfinishedPlan({
        plan: makePlan(["done", "done"]),
        streaming: false,
        taskEnded: true,
      }),
    ).toBeNull();

    expect(
      summarizeUnfinishedPlan({
        plan: makePlan(["pending", "pending"]),
        streaming: false,
        taskEnded: true,
        task: makeTask({ status: "done" }),
      }),
    ).toEqual({ count: 2, reason: null });

    expect(
      summarizeUnfinishedPlan({
        plan: makePlan(["done", "pending"]),
        streaming: false,
        taskEnded: true,
        task: makeTask({
          status: "failed",
          steps: [makeStep({ state: "failed", stderr: "permission denied\ndetail" })],
        }),
      }),
    ).toEqual({ count: 1, reason: "permission denied" });
  });
});

describe("计划已生成但第一步未开始时的进度反馈与验收", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    useExtremeSettingsStore.setState({ toolDetails: "collapsed", planCard: "collapsed" });
  });

  it("先输出说明 → 计划 0/2 → 等待 20 秒 → 第一条命令启动与并行子任务交接", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const plan0of2 = makePlan(["pending", "pending"]);

    const baseMessage: ExtremeMessage = {
      id: "reply-1",
      role: "assistant",
      taskId: "task-1",
      createdAt: Date.now(),
      text: "计划已登记，我先并行检查服务状态和错误日志。",
      parts: [
        { kind: "text", id: "t1", text: "计划已登记，我先并行检查服务状态和错误日志。" },
        { kind: "plan", id: "plan-task-1", taskId: "task-1", plan: plan0of2 },
      ],
    };

    try {
      await act(async () => {
        root.render(
          <div>
            <PlanCard taskId="task-1" plan={plan0of2} taskStatus="running" onFocusStep={() => undefined} />
            <MessageList
              workspaceId="ws-a"
              messages={[baseMessage]}
              asking
              activeTaskId="task-1"
              tasks={{ "task-1": makeTask({ runtimePhase: "model_requesting" }) }}
            />
          </div>,
        );
      });

      // 默认从正文省略「计划已登记」，保留有用的进度说明
      expect(holder.textContent).not.toContain("计划已登记");
      expect(holder.textContent).toContain("我先并行检查服务状态和错误日志。");
      // 计划卡保持 0/2，步骤保持待执行
      expect(holder.querySelector(".extreme-core-plan-count")?.textContent).toBe("0/2");
      // 短空档 (<200ms) 内不闪现
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();

      // 推进 250ms 后出现「正在准备执行…」，且全轮仅一个等待提示
      await act(async () => {
        vi.advanceTimersByTime(250);
      });
      expect(holder.querySelectorAll('[data-testid="extreme-turn-wait"]')).toHaveLength(1);
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toContain(
        "正在准备执行…",
      );

      // 持续等待 20 秒：等待提示保持稳定，计划卡仍为 0/2
      await act(async () => {
        vi.advanceTimersByTime(20_000);
      });
      expect(holder.querySelectorAll('[data-testid="extreme-turn-wait"]')).toHaveLength(1);
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toContain(
        "正在准备执行…",
      );
      expect(holder.querySelector(".extreme-core-plan-count")?.textContent).toBe("0/2");

      // 第一条命令真正启动：原地撤掉等待提示，操作行显示「执行中」
      const planStep1Running = makePlan(["running", "pending"]);
      const withFirstTool: ExtremeMessage = {
        ...baseMessage,
        parts: [
          { kind: "text", id: "t1", text: "计划已登记，我先并行检查服务状态和错误日志。" },
          { kind: "plan", id: "plan-task-1", taskId: "task-1", plan: planStep1Running },
          { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "检查 nginx 状态" },
        ],
      };
      await act(async () => {
        root.render(
          <div>
            <PlanCard taskId="task-1" plan={planStep1Running} taskStatus="running" onFocusStep={() => undefined} />
            <MessageList
              workspaceId="ws-a"
              messages={[withFirstTool]}
              asking
              activeTaskId="task-1"
              tasks={{
                "task-1": makeTask({
                  runtimePhase: "executing",
                  steps: [makeStep({ id: "agent-0", state: "running" })],
                }),
              }}
            />
          </div>,
        );
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
      expect(holder.querySelector(".extreme-core-step-group-head")?.textContent).toContain("正在执行 1 条命令");

      const runningHead = holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
      expect(runningHead.title).toContain("下一步 · 检查错误日志");
      expect(holder.querySelector('[data-testid="planned-next-step"]')).toBeNull();
      await act(async () => runningHead.click());
      expect(holder.querySelector('[data-testid="planned-next-step"]')?.textContent).toBe("下一步 · 检查错误日志");
      // 确实启动了 2 个并行子任务：操作行显示实际运行的子任务数
      const withParallelChildren: ExtremeMessage = {
        ...baseMessage,
        parts: [
          { kind: "text", id: "t1", text: "计划已登记，我先并行检查服务状态和错误日志。" },
          { kind: "plan", id: "plan-task-1", taskId: "task-1", plan: planStep1Running },
          { kind: "step", id: "c0", taskId: "task-1", stepIndex: 0, planStepId: "s1", groupId: "children-1", label: "检查服务状态" },
          { kind: "step", id: "c1", taskId: "task-1", stepIndex: 1, planStepId: "s1", groupId: "children-1", label: "检查错误日志" },
        ],
      };
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[withParallelChildren]}
            asking
            activeTaskId="task-1"
            tasks={{
              "task-1": makeTask({
                runtimePhase: "executing",
                steps: [
                  makeStep({ id: "agent-0", sourceTool: "child_agent", state: "running", title: "检查服务状态" }),
                  makeStep({ id: "agent-1", sourceTool: "child_agent", state: "running", title: "检查错误日志" }),
                ],
              }),
            }}
          />,
        );
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
      expect(holder.querySelector(".extreme-core-step-group-head")?.textContent).toContain(
        "2 个子任务执行中",
      );
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("只显示当前阶段之后仍有效的计划，不推测并行、撤回或待确认的顺序", () => {
    expect(nextPlannedAction(makePlan(["done", "pending"]), "s1")).toBe("检查错误日志");
    expect(nextPlannedAction(makePlan(["running", "running"]), "s1")).toBeUndefined();
    expect(nextPlannedAction(makePlan(["waiting", "pending"]), "s1")).toBeUndefined();
    expect(nextPlannedAction(makePlan(["running", "pending"]), "old")).toBeUndefined();
    const revised = makePlan(["running", "pending"]);
    revised.steps[1].superseded = true;
    expect(nextPlannedAction(revised, "s1")).toBeUndefined();
  });

  it("快速启动（<200ms）不闪现等待提示", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const plan = makePlan(["pending", "pending"]);
    const msg: ExtremeMessage = {
      id: "fast-1",
      role: "assistant",
      taskId: "task-1",
      text: "我先检查服务状态。",
      parts: [
        { kind: "text", id: "t1", text: "我先检查服务状态。" },
        { kind: "plan", id: "p1", taskId: "task-1", plan },
      ],
    };

    try {
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[msg]}
            asking
            activeTaskId="task-1"
            tasks={{ "task-1": makeTask({ runtimePhase: "model_requesting" }) }}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(80);
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();

      // 80ms 时工具立即启动
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[
              {
                ...msg,
                parts: [
                  ...msg.parts!,
                  { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "检查服务" },
                ],
              },
            ]}
            asking
            activeTaskId="task-1"
            tasks={{ "task-1": makeTask({ runtimePhase: "executing", steps: [makeStep({ state: "running" })] }) }}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(400);
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("两阶段空档显示下一步，全部步骤完成后再切换成「正在整理结果」", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const step1Parts: MessagePart[] = [
      { kind: "text", id: "t1", text: "开始排查。" },
      { kind: "plan", id: "p1", taskId: "task-1", plan: makePlan(["done", "pending"]) },
      ...finishToolBatch(
        [{ kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "检查服务状态" }],
        "task-1",
      ),
    ];

    try {
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[{ id: "gap-1", role: "assistant", taskId: "task-1", text: "开始排查。", parts: step1Parts }]}
            asking
            activeTaskId="task-1"
            tasks={{ "task-1": makeTask({ runtimePhase: "model_requesting", steps: [makeStep({ state: "success" })] }) }}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(250);
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toBe("下一步 · 检查错误日志");
      expect(holder.textContent).not.toContain("正在整理结果");

      // 两步全部完成后工具批次结束：切换为「正在整理结果」
      const allDoneParts: MessagePart[] = [
        { kind: "text", id: "t1", text: "开始排查。" },
        { kind: "plan", id: "p1", taskId: "task-1", plan: makePlan(["done", "done"]) },
        ...finishToolBatch(
          [
            { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "检查服务状态" },
            { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, planStepId: "s2", label: "检查错误日志" },
          ],
          "task-1",
        ),
      ];
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[{ id: "gap-1", role: "assistant", taskId: "task-1", text: "开始排查。", parts: allDoneParts }]}
            asking
            activeTaskId="task-1"
            tasks={{
              "task-1": makeTask({
                runtimePhase: "model_requesting",
                steps: [
                  makeStep({ id: "agent-0", state: "success" }),
                  makeStep({ id: "agent-1", state: "success" }),
                ],
              }),
            }}
          />,
        );
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toContain("正在整理结果");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("等待审批可操作且不叠加等待提示；任务结束仍有未执行步骤时显示原因与继续/重试入口", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const onDecide = vi.fn();
    const onResume = vi.fn();
    const onRetry = vi.fn();

    const approval: ApprovalEntry = {
      approval: {
        taskId: "task-1",
        callId: "call-1",
        stepIndex: 0,
        tool: "run_shell",
        server: "prod",
        risk: "write",
        command: "systemctl restart nginx",
        summary: "重启 nginx",
        impact: "短暂中断连接",
        cwd: "/root",
      },
      phase: "pending",
      failure: null,
      closed: false,
    };

    const waitingMsg: ExtremeMessage = {
      id: "m-appr",
      role: "assistant",
      taskId: "task-1",
      text: "需要先重启 nginx。",
      parts: [
        { kind: "text", id: "t1", text: "需要先重启 nginx。" },
        { kind: "plan", id: "p1", taskId: "task-1", plan: makePlan(["waiting", "pending"]) },
        { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "重启 nginx" },
      ],
    };

    try {
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[waitingMsg]}
            asking
            activeTaskId="task-1"
            tasks={{ "task-1": makeTask({ status: "confirming", runtimePhase: "waiting", steps: [makeStep({ state: "waiting" })] }) }}
            approvals={{ "task-1:call-1": approval }}
            onDecideApproval={onDecide}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(300);
      });
      expect(holder.querySelector('[data-testid="agent-approval"]')).not.toBeNull();
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
      const allowBtn = Array.from(holder.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
        b.textContent?.includes("允许"),
      );
      expect(allowBtn).toBeTruthy();
      await act(async () => allowBtn!.click());
      expect(onDecide).toHaveBeenCalledWith(true, "call-1", "task-1");

      // 任务失败结束且有检查点步骤、尚有 1 步未执行：显示原因与「继续执行」入口（无重复按钮）
      const failedTask = makeTask({
        status: "failed",
        runtimePhase: null,
        steps: [makeStep({ state: "failed", stderr: "权限不足：需要 root" })],
      });
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[
              {
                ...waitingMsg,
                parts: [
                  { kind: "text", id: "t1", text: "需要先重启 nginx。" },
                  { kind: "plan", id: "p1", taskId: "task-1", plan: makePlan(["failed", "pending"]) },
                  { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, planStepId: "s1", label: "重启 nginx" },
                ],
              },
            ]}
            asking={false}
            tasks={{ "task-1": failedTask }}
            onResumeTask={onResume}
            onRetryMessage={onRetry}
          />,
        );
      });
      const banner = holder.querySelector('[data-testid="extreme-plan-incomplete"]')!;
      expect(banner).not.toBeNull();
      expect(banner.textContent).toContain("本轮已结束，尚有 1 步未执行");
      expect(banner.textContent).toContain("权限不足：需要 root");
      const resumeButtons = Array.from(holder.querySelectorAll<HTMLButtonElement>("button")).filter((b) =>
        b.textContent?.includes("继续执行"),
      );
      expect(resumeButtons).toHaveLength(1);
      await act(async () => resumeButtons[0].click());
      expect(onResume).toHaveBeenCalledWith(failedTask);

      // 无检查点步骤的早期结束（0/2 未执行）：显示「本轮已结束，尚有 2 步未执行」并提供「重试」
      const endedEarlyMsg: ExtremeMessage = {
        id: "m-early",
        role: "assistant",
        taskId: "task-early",
        text: "我先并行检查服务状态和错误日志。",
        parts: [
          { kind: "text", id: "t-e", text: "我先并行检查服务状态和错误日志。" },
          { kind: "plan", id: "p-e", taskId: "task-early", plan: makePlan(["pending", "pending"]) },
        ],
      };
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[endedEarlyMsg]}
            asking={false}
            tasks={{ "task-early": makeTask({ id: "task-early", status: "done", steps: [] }) }}
            onResumeTask={onResume}
            onRetryMessage={onRetry}
          />,
        );
      });
      const earlyBanner = holder.querySelector('[data-testid="extreme-plan-incomplete"]')!;
      expect(earlyBanner.textContent).toContain("本轮已结束，尚有 2 步未执行");
      const retryBtn = Array.from(earlyBanner.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
        b.textContent?.includes("重试"),
      );
      expect(retryBtn).toBeTruthy();
      await act(async () => retryBtn!.click());
      expect(onRetry).toHaveBeenCalledWith(endedEarlyMsg);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("切换对话时等待状态与未执行提示互不串台，断线/停止立即收束等待提示", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("IntersectionObserver", undefined);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);

    const msgA: ExtremeMessage = {
      id: "msg-a",
      role: "assistant",
      taskId: "task-a",
      text: "我先检查 A 服务器。",
      parts: [
        { kind: "text", id: "ta", text: "我先检查 A 服务器。" },
        { kind: "plan", id: "pa", taskId: "task-a", plan: makePlan(["pending", "pending"]) },
      ],
    };
    const msgB: ExtremeMessage = {
      id: "msg-b",
      role: "assistant",
      text: "B 对话已完成的普通回答。",
    };

    try {
      // 对话 A 等待中：显示「正在准备执行…」
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[msgA]}
            asking
            activeTaskId="task-a"
            tasks={{ "task-a": makeTask({ id: "task-a", runtimePhase: "model_requesting" }) }}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(250);
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toContain("正在准备执行…");

      // 切到对话 B：不显示 A 的等待提示
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-b"
            messages={[msgB]}
            asking={false}
            tasks={{ "task-a": makeTask({ id: "task-a", runtimePhase: "model_requesting" }) }}
          />,
        );
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
      expect(holder.textContent).not.toContain("正在准备执行…");

      // 切回对话 A 且发生断线/停止（suppressWait=true）：等待提示立即收束
      await act(async () => {
        root.render(
          <MessageList
            workspaceId="ws-a"
            messages={[msgA]}
            asking
            activeTaskId="task-a"
            suppressWait
            tasks={{ "task-a": makeTask({ id: "task-a", runtimePhase: "model_requesting" }) }}
          />,
        );
      });
      await act(async () => {
        vi.advanceTimersByTime(500);
      });
      expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
