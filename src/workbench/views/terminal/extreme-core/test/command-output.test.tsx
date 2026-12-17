/**
 * @vitest-environment happy-dom
 */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentPlan } from "@/api/types/agent";
import type { DeployStep } from "../deploy-plan";
import type { TaskCardModel } from "../task-view";
import { CommandOutput, type CommandOutputTarget } from "../view/CommandOutput";
import {
  buildOutputTree,
  describeFailureLayer,
  isShellCommandStep,
  syncPlanWithSteps,
} from "../view/command-output-model";

const copyMock = vi.fn().mockResolvedValue(true);
vi.mock("@/lib/clipboard-feedback", () => ({
  copyTextWithFeedback: (...args: unknown[]) => copyMock(...args),
}));

const cleanups: Array<() => void> = [];

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  copyMock.mockClear();
  await i18n.changeLanguage("zh-CN");
});

afterEach(() => {
  while (cleanups.length > 0) cleanups.pop()?.();
  document.body.innerHTML = "";
  vi.unstubAllGlobals();
});

function makeStep(overrides: Partial<DeployStep> = {}): DeployStep {
  return {
    id: "agent-0",
    kind: "tool",
    sourceTool: "run_shell",
    title: "检查 Nginx",
    detail: "只读",
    command: "nginx -t",
    state: "success",
    stdout: "",
    stderr: "",
    exitCode: 0,
    elapsedMs: 1200,
    ...overrides,
  };
}

function makeTask(steps: DeployStep[], overrides: Partial<TaskCardModel> = {}): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "巡检",
    workspaceId: "ws-1",
    goal: "全面排查",
    status: "running",
    result: "",
    server: "aliyun",
    sessionId: "sess-1",
    createdAt: 1,
    updatedAt: 2,
    steps,
    artifacts: [],
    ...overrides,
  };
}

async function mountOutput(props: {
  task?: TaskCardModel;
  target?: CommandOutputTarget;
  onLocateInChat?: (taskId: string, stepId: string) => void;
}) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  cleanups.push(() => {
    act(() => root.unmount());
    holder.remove();
  });
  await act(async () => {
    root.render(<CommandOutput {...props} />);
  });
  return {
    holder,
    rerender: async (next: typeof props) => {
      await act(async () => {
        root.render(<CommandOutput {...next} />);
      });
    },
  };
}

describe("command-output-model 纯函数", () => {
  it("按类型分类：只有实际 Shell 命令带 `$`，并行检查把子任务挂在组下", () => {
    const parallel = makeStep({
      id: "agent-0",
      sourceTool: "parallel_readonly_agents",
      groupId: "children-0",
      title: "并行检查",
      command: undefined,
    });
    const childRunning = makeStep({
      id: "agent-1",
      sourceTool: "child_agent",
      groupId: "children-0",
      title: "检查 Docker 容器",
      command: undefined,
      state: "running",
      server: "aliyun",
    });
    const shell = makeStep({
      id: "agent-2",
      sourceTool: "run_shell",
      title: "查看监听端口",
      command: "ss -tlnp",
    });
    const mcp = makeStep({
      id: "agent-3",
      sourceTool: "mcp__k8s__resources_list",
      title: "MCP · Kubernetes · resources_list",
      command: undefined,
    });

    expect(isShellCommandStep(shell)).toBe(true);
    expect(isShellCommandStep(parallel)).toBe(false);
    expect(isShellCommandStep(childRunning)).toBe(false);
    expect(isShellCommandStep(mcp)).toBe(false);

    const tree = buildOutputTree([parallel, childRunning, shell, mcp]);
    expect(tree.entries).toHaveLength(3);
    expect(tree.entries[0].kind).toBe("group");
    expect(tree.entries[0].children.map((c) => c.id)).toEqual(["agent-1"]);
    expect(tree.parentByStepId.get("agent-1")).toBe("agent-0");
  });

  it("失败分层：模型响应解码失败标为子任务失败，不混成服务器 stderr", () => {
    const t = (key: string, opts?: Record<string, unknown>) =>
      opts ? key.replace(/\{\{(\w+)\}\}/g, (_, k: string) => String(opts[k] ?? "")) : key;

    const childFailed = makeStep({
      id: "agent-1",
      sourceTool: "child_agent",
      state: "failed",
      command: undefined,
      stderr: "模型响应解码失败: unexpected EOF",
      exitCode: null,
    });
    const layer = describeFailureLayer(childFailed, t);
    expect(layer?.headline).toContain("子任务失败");
    expect(layer?.headline).toContain("模型响应异常");
    expect(layer?.detailLabel).toBe("技术错误详情");

    const shellFailed = makeStep({
      id: "agent-2",
      sourceTool: "run_shell",
      state: "failed",
      command: "systemctl status fake-svc",
      stderr: "Unit fake-svc.service could not be found.",
      exitCode: 4,
    });
    const shellLayer = describeFailureLayer(shellFailed, t);
    expect(shellLayer?.headline).toBe("服务器命令失败（退出码 4）");
    expect(shellLayer?.detailLabel).toBe("错误输出 (stderr)");
  });

  it("计划步骤已有真实关联子任务开始时同步为执行中，未关联步骤保持待执行", () => {
    const plan: AgentPlan = {
      understanding: "排查",
      summary: "服务体检",
      prerequisites: [],
      revision: 1,
      createdAt: 1,
      updatedAt: 1,
      steps: [
        { id: "p1", title: "检查容器", action: "查 docker", verify: "清单完整", state: "pending" },
        { id: "p2", title: "检查磁盘", action: "查 df", verify: "空间充足", state: "pending" },
      ],
    };
    const steps = [
      makeStep({
        id: "agent-1",
        sourceTool: "child_agent",
        planStepId: "p1",
        state: "running",
      }),
    ];
    const synced = syncPlanWithSteps(plan, steps, false);
    expect(synced.steps[0].state).toBe("running");
    expect(synced.steps[1].state).toBe("pending");

    // 任务已结束时不再把 pending 改回 running
    const ended = syncPlanWithSteps(plan, steps, true);
    expect(ended).toBe(plan);
  });
});

describe("CommandOutput 可操作执行记录交互", () => {
  it("子代理收到工具进度后撤销暂无输出提示，右侧只展示一次目标", async () => {
    vi.spyOn(HTMLElement.prototype, "scrollIntoView").mockImplementation(() => undefined);
    const child = makeStep({
      id: "agent-1", sourceTool: "child_agent", groupId: "children-0", state: "running",
      command: undefined, childGoal: "check disk", childRun: {
        id: "run1", model: "model", goal: "check disk", revision: 1, dependsOn: [], unapplied: false,
        activity: [{ index: 0, tool: "run_shell", state: "running", title: "df -h", excerpt: "", elapsedMs: 0 }],
      },
    });
    const { holder } = await mountOutput({
      task: makeTask([makeStep({ sourceTool: "parallel_readonly_agents", groupId: "children-0" }), child]),
      target: { workspaceId: "ws-1", taskId: "task-1", stepId: child.id, nonce: 1 },
    });
    const detail = holder.querySelector('[data-output-detail="agent-1"]')!;
    expect(detail.textContent?.match(/check disk/g)).toHaveLength(1);
    expect(detail.textContent).toContain("df -h");
    expect(detail.querySelector("form")).not.toBeNull();
    expect(detail.querySelector("[data-empty-output-state]")).toBeNull();
  });

  it("从对话定位到运行中无输出的子任务：自动展开父组与目标项，显示等待态；点击失败子任务可展开看模型层原因", async () => {
    const scrollIntoViewMock = vi.fn();
    vi.spyOn(HTMLElement.prototype, "scrollIntoView").mockImplementation(scrollIntoViewMock);

    const steps: DeployStep[] = [
      makeStep({
        id: "agent-0",
        sourceTool: "parallel_readonly_agents",
        groupId: "children-0",
        title: "并行排查服务",
        command: undefined,
        state: "running",
        elapsedMs: undefined,
      }),
      makeStep({
        id: "agent-1",
        sourceTool: "child_agent",
        groupId: "children-0",
        title: "检查 Docker 容器",
        command: undefined,
        server: "aliyun",
        state: "running",
        stdout: "",
        stderr: "",
        elapsedMs: undefined,
      }),
      makeStep({
        id: "agent-2",
        sourceTool: "child_agent",
        groupId: "children-0",
        title: "排查 5xx 错误日志",
        command: undefined,
        server: "aliyun",
        state: "failed",
        stdout: "",
        stderr: "模型响应解码失败: invalid JSON EOF",
        exitCode: null,
        elapsedMs: 4200,
      }),
      makeStep({
        id: "agent-3",
        sourceTool: "run_shell",
        title: "核对监听端口",
        command: "ss -tlnp",
        state: "success",
        stdout: "",
        stderr: "",
        exitCode: 0,
        elapsedMs: 800,
      }),
    ];

    const onLocateInChat = vi.fn();
    const task = makeTask(steps);
    const { holder, rerender } = await mountOutput({
      task,
      target: { workspaceId: "ws-1", taskId: "task-1", stepId: "agent-1", nonce: 1 },
      onLocateInChat,
    });

    // 父并行分组与目标子任务均自动展开，且目标项处于选中态
    const groupHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!;
    const childHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-1"]')!;
    expect(groupHead.getAttribute("aria-expanded")).toBe("true");
    expect(childHead.getAttribute("aria-expanded")).toBe("true");
    expect(holder.querySelector('[data-output-step="agent-1"]')?.getAttribute("data-selected")).toBe("true");
    expect(holder.querySelector('[data-output-detail="agent-1"]')?.textContent).toContain("执行中 · 暂无输出");
    // 子任务不显示 `$`
    expect(holder.querySelector('[data-output-detail="agent-1"] [data-shell-command]')).toBeNull();
    expect(scrollIntoViewMock).toHaveBeenCalled();

    // 重复点击同一步（nonce 递增）仍会再次触发定位滚动
    const callsBefore = scrollIntoViewMock.mock.calls.length;
    await rerender({
      task,
      target: { workspaceId: "ws-1", taskId: "task-1", stepId: "agent-1", nonce: 2 },
      onLocateInChat,
    });
    expect(scrollIntoViewMock.mock.calls.length).toBeGreaterThan(callsBefore);

    // 点开已失败的子任务：展示子任务失败 + 模型响应异常 + 技术错误详情，不标为 stderr
    const failedHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-2"]')!;
    await act(async () => failedHead.click());
    expect(failedHead.getAttribute("aria-expanded")).toBe("true");
    const failedDetail = holder.querySelector('[data-output-detail="agent-2"]')!;
    expect(failedDetail.textContent).toContain("子任务失败");
    expect(failedDetail.textContent).toContain("模型响应异常");
    expect(failedDetail.textContent).toContain("技术错误详情");
    expect(failedDetail.textContent).toContain("模型响应解码失败: invalid JSON EOF");
    expect(failedDetail.textContent).not.toContain("错误输出 (stderr)");

    // 点击「复制本条输出」与「定位到对话」不会把详情收起
    const copyBtn = Array.from(failedDetail.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("复制本条输出"),
    )!;
    const locateBtn = Array.from(failedDetail.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("定位到对话"),
    )!;
    await act(async () => copyBtn.click());
    expect(copyMock).toHaveBeenCalledTimes(1);
    expect(failedHead.getAttribute("aria-expanded")).toBe("true");
    await act(async () => locateBtn.click());
    expect(onLocateInChat).toHaveBeenCalledWith("task-1", "agent-2");
    expect(failedHead.getAttribute("aria-expanded")).toBe("true");

    // 真实 Shell 命令展开后显示 `$` 与「已完成 · 无输出」
    const shellHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-3"]')!;
    await act(async () => shellHead.click());
    const shellDetail = holder.querySelector('[data-output-detail="agent-3"]')!;
    expect(shellDetail.querySelector("[data-shell-command]")?.textContent).toContain("$ss -tlnp");
    expect(shellDetail.textContent).toContain("已完成 · 无输出");
  });

  it("查看旧记录时暂停跟随并显示「回到最新」，后台新输出到达时选中项与开合态保持稳定", async () => {
    const initialSteps = [
      makeStep({ id: "agent-0", title: "步骤一", command: "uptime", stdout: "up 4 days" }),
      makeStep({ id: "agent-1", title: "步骤二", command: "free -h", stdout: "Mem: 8Gi" }),
    ];
    const { holder, rerender } = await mountOutput({ task: makeTask(initialSteps) });

    // 默认跟随最新，未展示「回到最新」
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeNull();

    // 点击旧记录「步骤一」：选中并展开，暂停跟随，出现「回到最新」
    const firstHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!;
    await act(async () => firstHead.click());
    expect(firstHead.getAttribute("aria-expanded")).toBe("true");
    expect(holder.querySelector('[data-output-step="agent-0"]')?.getAttribute("data-selected")).toBe("true");
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeTruthy();

    // 后台继续推送新步骤「步骤三」：旧记录的选中态与展开态纹丝不动
    const updatedSteps = [
      ...initialSteps,
      makeStep({ id: "agent-2", title: "步骤三", command: "df -h", state: "running", stdout: "" }),
    ];
    await rerender({ task: makeTask(updatedSteps) });
    expect(firstHead.getAttribute("aria-expanded")).toBe("true");
    expect(holder.querySelector('[data-output-step="agent-0"]')?.getAttribute("data-selected")).toBe("true");
    expect(holder.querySelector('[data-output-step-head="agent-2"]')?.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeTruthy();

    // 点击「回到最新」：恢复跟随并隐藏按钮
    const jumpBtn = holder.querySelector<HTMLButtonElement>('[data-testid="output-jump-latest"]')!;
    await act(async () => jumpBtn.click());
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeNull();
  });

  it("真实按钮支持键盘聚焦与切换，文本选区暂停跟随，切换对话不保留旧选中项", async () => {
    const taskA = makeTask(
      [makeStep({ id: "agent-0", title: "读取配置", command: "cat /etc/hosts", stdout: "127.0.0.1 localhost" })],
      { id: "task-a", workspaceId: "ws-a" },
    );
    const taskB = makeTask(
      [makeStep({ id: "agent-0", title: "检查磁盘", command: "df -h", stdout: "/dev/vda1 40%" })],
      { id: "task-b", workspaceId: "ws-b" },
    );

    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    cleanups.push(() => {
      act(() => root.unmount());
      holder.remove();
    });

    await act(async () => {
      root.render(
        <CommandOutput
          key="ws-a:task-a"
          task={taskA}
          target={{ workspaceId: "ws-a", taskId: "task-a", stepId: "agent-0", nonce: 1 }}
        />,
      );
    });

    const headA = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!;
    expect(headA.tagName).toBe("BUTTON");
    expect(headA.type).toBe("button");
    expect(holder.querySelector('[data-output-step="agent-0"]')?.getAttribute("data-selected")).toBe("true");

    // 切到另一条对话 ws-b：按 workspaceId + taskId 重建，不会残留 ws-a 的选中或展开态
    await act(async () => {
      root.render(<CommandOutput key="ws-b:task-b" task={taskB} target={undefined} />);
    });
    const headB = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!;
    expect(headB.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector('[data-output-step="agent-0"]')?.getAttribute("data-selected")).toBeNull();

    // 展开后在输出区划选文字：暂停跟随并显示「回到最新」，不触发收起
    await act(async () => headB.click());
    expect(headB.getAttribute("aria-expanded")).toBe("true");
    const pre = holder.querySelector<HTMLElement>('[data-output-detail="agent-0"] pre')!;
    const range = document.createRange();
    range.selectNodeContents(pre);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
    await act(async () => {
      document.dispatchEvent(new Event("selectionchange"));
    });
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeTruthy();
    expect(headB.getAttribute("aria-expanded")).toBe("true");
  });

  it("定位旧日志后消费 nonce：后续追加多批输出不重复高亮/重展，手动折叠与上滚保持，点击回到最新后恢复跟随", async () => {
    vi.useFakeTimers();
    const initialSteps: DeployStep[] = [
      makeStep({
        id: "agent-0",
        sourceTool: "parallel_readonly_agents",
        groupId: "children-0",
        title: "并行检查（2 项）",
        command: undefined,
        stdout: "子任务汇总",
      }),
      makeStep({
        id: "agent-1",
        sourceTool: "child_agent",
        groupId: "children-0",
        title: "检查 Nginx 日志",
        command: undefined,
        stdout: "ok",
      }),
      makeStep({
        id: "agent-2",
        title: "查看磁盘",
        command: "df -h",
        stdout: "/dev/vda1 42%",
      }),
    ];
    const target = { workspaceId: "ws-1", taskId: "task-1", stepId: "agent-1", nonce: 11 };

    // 1) 目标步骤尚未加载时等待，不提前消费 nonce
    const { holder, rerender } = await mountOutput({
      task: makeTask([initialSteps[0]]),
      target,
    });
    expect(holder.querySelector('[data-output-step="agent-1"]')).toBeNull();

    // 2) 目标步骤到达：展开父组与目标步骤、高亮一次
    await rerender({ task: makeTask(initialSteps), target });
    const groupHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!;
    const subHead = holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-1"]')!;
    const subRow = holder.querySelector<HTMLElement>('[data-output-step="agent-1"]')!;
    expect(groupHead.getAttribute("aria-expanded")).toBe("true");
    expect(subHead.getAttribute("aria-expanded")).toBe("true");
    expect(subRow.className).toContain("extreme-core-locate-flash");

    // 3) 1400ms 后高亮结束，用户手动折叠父组并保持阅读位置
    await act(async () => {
      vi.advanceTimersByTime(1500);
    });
    expect(subRow.className).not.toContain("extreme-core-locate-flash");
    await act(async () => groupHead.click());
    expect(groupHead.getAttribute("aria-expanded")).toBe("false");

    // 4) 后续连续追加多批输出（steps 与 parentByStepId 重建）：绝不重新高亮、绝不把手动折叠的父组重新展开
    const batch2 = [
      ...initialSteps,
      makeStep({ id: "agent-3", title: "检查内存", command: "free -h", stdout: "Mem 8G" }),
    ];
    await rerender({ task: makeTask(batch2), target });
    expect(groupHead.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector('[data-output-step="agent-1"]')).toBeNull();

    const batch3 = [
      ...batch2,
      makeStep({ id: "agent-4", title: "检查负载", command: "uptime", stdout: "load 0.1" }),
    ];
    await rerender({ task: makeTask(batch3), target });
    expect(groupHead.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeTruthy();

    // 5) 点击「回到最新」恢复实时跟随
    const jumpBtn = holder.querySelector<HTMLButtonElement>('[data-testid="output-jump-latest"]')!;
    await act(async () => jumpBtn.click());
    expect(holder.querySelector('[data-testid="output-jump-latest"]')).toBeNull();

    // 6) 再次明确点击同一步（新 nonce）：允许重新展开并高亮
    await rerender({ task: makeTask(batch3), target: { ...target, nonce: 12 } });
    expect(holder.querySelector<HTMLButtonElement>('[data-output-step-head="agent-0"]')!.getAttribute("aria-expanded")).toBe("true");
    expect(holder.querySelector<HTMLElement>('[data-output-step="agent-1"]')!.className).toContain("extreme-core-locate-flash");
  });
});
