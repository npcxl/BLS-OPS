import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import { TaskSteps, groupSteps } from "../TaskSteps";
import { mergeAgentStep, toDeploySteps } from "../agent-steps";
import { TaskCardView } from "../TaskCardView";
import type { DeployStep } from "../deploy-plan";
import { cardFromRecord } from "../task-view";
import type { TaskCardModel } from "../task-view";

function step(patch: Partial<DeployStep> = {}): DeployStep {
  return {
    id: "agent-0",
    kind: "tool",
    title: "检查安全配置",
    detail: "",
    command: "cat /etc/ssh/sshd_config",
    state: "skipped",
    category: "denied",
    blocked: "read_only",
    ...patch,
  };
}

function taskOf(steps: DeployStep[], status: TaskCardModel["status"] = "cancelled"): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "server · 检测",
    goal: "检查一下这台服务器的安全",
    status,
    result: "",
    server: "server",
    sessionId: "session-1",
    createdAt: 1,
    updatedAt: 1,
    steps,
    artifacts: [],
  };
}

it("全被拦截时：折叠标题、展开明细与任务列表都说「未执行」", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const steps = Array.from({ length: 6 }, (_, index) =>
    step({ id: `agent-${index}` }),
  );
  const message: ExtremeMessage = {
    id: "reply",
    role: "assistant",
    taskId: "task-1",
    text: "",
    parts: steps.map((_, index) => ({
      kind: "step" as const,
      id: `s${index}`,
      taskId: "task-1",
      stepIndex: index,
      label: `检查项 ${index + 1}`,
    })),
  };
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () =>
      root.render(
        <MessageList
          messages={[message]}
          asking={false}
          tasks={{ "task-1": taskOf(steps) }}
        />,
      ),
    );
    const head = holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    // 不再出现「已执行 6 个步骤 · 6 个未执行」这种自相矛盾。
    expect(head.textContent).toContain("本批操作");
    expect(head.textContent).not.toContain("项成功");
    expect(head.textContent).toContain("6 项未执行");
    expect(head.textContent).not.toContain("已执行");
    expect(holder.textContent).not.toContain("已跳过");

    await act(async () => head.click());
    const rows = holder.querySelectorAll(".extreme-core-step-group-rows .extreme-core-step");
    expect(rows).toHaveLength(6);
    for (const row of rows) {
      expect(row.textContent).toContain(i18n.t("未执行"));
    }
    // 原因保留在收起行/明细里，而不是只剩一句"未执行"。
    expect(holder.textContent).toContain(i18n.t("当前是只读模式，写操作没有执行"));
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("任务列表与对话使用同一套分布，不再显示 6/6", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const steps = Array.from({ length: 6 }, (_, index) => step({ id: `agent-${index}` }));
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () => root.render(<TaskCardView task={taskOf(steps)} />));
    expect(holder.textContent).toContain("6 项未执行");
    expect(holder.textContent).not.toContain("6/6");
    expect(holder.textContent).not.toContain("已跳过");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("历史重载：中断前的结果待核实，被拦下的步骤保持未执行", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const task = cardFromRecord({
    id: "task-1",
    kind: "probe",
    server: "server",
    sessionId: "session-1",
    status: "running",
    summary: "",
    goal: "检查一下这台服务器的安全",
    planJson: JSON.stringify([
      step({ id: "agent-0", state: "running", category: "executed", blocked: undefined }),
      step({ id: "agent-1" }),
    ]),
    createdAt: 1,
  });
  expect(task.status).toBe("interrupted");
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () => root.render(<TaskCardView task={task} />));
    expect(holder.textContent).toContain("1 项未执行");
    expect(holder.textContent).toContain("1 项结果待核实");
    expect(holder.textContent).not.toContain("2/2");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

function retrySteps(last: "success" | "failed" = "success") {
  const event = {
    taskId: "task-1", kind: "tool_finished", tool: "run_shell", command: "fixture-command",
    summary: "检查服务", risk: "read", category: "executed", cwd: "/fixture",
    stdout: "fixture-output", stderr: "fixture-secret",
  } as const;
  const first = mergeAgentStep([], { ...event, stepIndex: 0, callId: "a", state: "failed", exitCode: 7 });
  return toDeploySteps(mergeAgentStep(first, {
    ...event, stepIndex: 1, callId: "b", state: last, exitCode: last === "success" ? 0 : 9,
  }), (key) => key);
}

it("重试默认一行，展开按原顺序显示状态和退出码，分别定位原步骤", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const locate = vi.fn();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    const steps = retrySteps();
    const original = structuredClone(steps);
    await act(async () => root.render(<TaskSteps steps={steps} onLocateStep={locate} />));
    const head = holder.querySelector("button")!;
    expect(head.textContent).toContain("×2");
    expect(head.textContent).toContain("重试后成功");
    expect(holder.textContent).not.toContain("第 1 次");
    await act(async () => head.click());
    expect(locate).not.toHaveBeenCalled();
    const rows = holder.querySelectorAll("ol li");
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toMatch(/第 1 次.*执行失败.*退出码 7/);
    expect(rows[1].textContent).toMatch(/第 2 次.*已完成.*退出码 0/);
    expect(holder.innerHTML).not.toMatch(/fixture-(output|secret|command)/);
    for (const row of rows) await act(async () => row.querySelector("button")!.click());
    expect(locate.mock.calls).toEqual([["agent-0"], ["agent-1"]]);
    expect(steps).toEqual(original);
    await act(async () => root.render(<TaskSteps steps={retrySteps("failed")} />));
    expect(holder.textContent).not.toContain("重试后成功");
    expect(holder.textContent).toMatch(/×2.*执行失败.*退出码 7.*退出码 9/);
    const internal = step({ id: "hidden", category: "internal", state: "failed" });
    await act(async () => root.render(<TaskSteps steps={[steps[0], internal, steps[1]]} />));
    expect(holder.textContent).not.toContain("×2");
    expect(holder.textContent).not.toContain(internal.title);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});

it("历史保留两次尝试和原有统计，任务卡不再另贴重试前的报错", async () => {
  const steps = retrySteps();
  const task = cardFromRecord({
    id: "task-1", kind: "probe", server: "server", sessionId: "session-1",
    status: "success", summary: "", goal: "检查服务", planJson: JSON.stringify(steps), createdAt: 1,
  });
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () => root.render(<TaskCardView task={task} defaultExpanded />));
    expect(holder.textContent).toContain(i18n.t("重试后成功"));
    expect(holder.textContent).not.toMatch(/fixture-(output|secret|command)/);
    expect(task.status).toBe("done");
    expect(task.steps).toEqual(steps);
    expect(holder.querySelector('[data-testid="task-step-distribution"]')?.textContent)
      .toContain(i18n.t("{{count}} 项失败", { count: 1 }));
    const query = { ...task, kind: "query" as const, steps: steps.map((item) => ({
      ...item, title: item.command!, detail: "", exitCode: null,
    })) };
    await act(async () => root.render(<TaskCardView task={query} defaultExpanded />));
    const toggle = Array.from(holder.querySelectorAll("button")).find((b) => b.textContent?.includes("×2"))!;
    expect(toggle.textContent).toContain("Succeeded on retry");
    await act(async () => toggle.click());
    expect(holder.textContent).toMatch(/Attempt 1.*Failed.*Attempt 2.*Done/);
    expect(holder.innerHTML).not.toMatch(/Exit code|fixture-(output|secret|command)/);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
  }
});

it("同标题不同操作或不相邻不合并，拦截、内部纠错与跳过不算失败", () => {
  const [first, next] = retrySteps("failed");
  for (const change of [
    { serverId: "other" }, { sessionId: "other" }, { childId: "other" }, { groupId: "other" },
    { planStepId: "other" }, { sourceTool: "other" }, { cwd: "/other" }, { detail: "其他影响" },
    { command: "other" }, { category: "denied" }, { kind: "verify" }, { risk: "write" },
  ] as Partial<DeployStep>[]) {
    const other = { ...next, ...change };
    expect(groupSteps([first, other, next])).toHaveLength(3);
  }
  for (const item of [
    step({ state: "failed" }), step({ state: "failed", category: "internal" }),
    step({ state: "skipped", category: "executed", blocked: undefined }),
  ]) {
    const [group] = groupSteps([item, { ...item, id: "next" }]);
    expect(group.attempts.map((a) => a.outcome)).toEqual(
      Array(2).fill(item.state === "skipped" ? "unverified" : "unexecuted"),
    );
  }
});
