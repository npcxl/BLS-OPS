/**
 * @vitest-environment happy-dom
 */
import { act } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { buildStaticUpdatePlan } from "../static-update-plan";
import { TaskRunResult } from "../TaskRunResult";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentPlan } from "@/api/types/agent";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import { pickPlanRow } from "../view/locate-plan-step";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import type { DeployStep } from "../deploy-plan";
import { finishToolBatch, type MessagePart } from "../message-parts";
import { MessageList } from "../MessageList";
import { cardFromRecord, type TaskCardModel } from "../task-view";
import { hasInsufficientBalance, latestCheckpoint, modelErrorLabel } from "../reply-recovery";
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

it("继续只关联当前服务器当前对话最近的未完成任务", () => {
  const task = makeTask([makeStep()], { status: "interrupted", serverId: "server-a" });
  const reply: ExtremeMessage = { id: "reply", role: "assistant", text: "", taskId: task.id };
  const state = { workspaceId: "ws-1", serverId: "server-a", messages: [reply], tasks: { [task.id]: task } };
  expect(latestCheckpoint("继续我未完成任务", state)).toBe(task);
  expect(latestCheckpoint("继续未完成的任务", state)).toBe(task);
  for (const text of ["继续", "重试", "再试一次", "retry", "continue"]) {
    expect(latestCheckpoint(text, state)).toBeUndefined();
  }
  expect(latestCheckpoint("继续执行这个按钮是什么意思", state)).toBeUndefined();
  expect(latestCheckpoint("继续未完成的任务", { ...state, workspaceId: "ws-2" })).toBeUndefined();
  expect(latestCheckpoint("继续未完成的任务", { ...state, serverId: "server-b" })).toBeUndefined();
  expect(latestCheckpoint("继续未完成的任务", { ...state, messages: [reply, { ...reply, taskId: "new-task" }] })).toBeUndefined();
  expect(latestCheckpoint("继续未完成的任务", { ...state, tasks: { [task.id]: { ...task, status: "done" } } })).toBeUndefined();
});

it("只在明确余额不足时提示充值，通用限流和网络错误不暴露接口", () => {
  const t = (key: string) => key;
  for (const message of ["余额不足", "insufficient_balance", "Your credit balance is too low"]) {
    expect(modelErrorLabel(message, t)).toContain("余额不足");
  }
  for (const message of ["HTTP 429", "HTTP 403", "HTTP 402", "error sending request for url (https://example.invalid)"]) {
    expect(modelErrorLabel(message, t)).toBe("回复中断");
  }
  expect(hasInsufficientBalance("insufficient_quota")).toBe(false);
  expect(modelErrorLabel("SSH 会话已断开", t)).toBe("SSH 会话已断开");
});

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
  onResumeTask?: (task: TaskCardModel) => void;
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

it("正文下只显示一条实时摘要，重复编辑去重，新的说明开启下一段", async () => {
  const steps = [
    ...["/a", "/b", "/a"].map(remotePath => makeStep({ sourceTool: "write_file", remotePath, risk: "write" })),
    ...Array.from({ length: 15 }, () => makeStep()),
    makeStep({ state: "running" }),
  ].map((step, i) => ({ ...step, id: "agent-" + i, groupId: "batch-" + Math.floor(i / 3) }));
  const parts: MessagePart[] = [{ kind: "text", id: "start", text: "先更新配置，再验证。" }];
  steps.forEach((_, i) => {
    if (i === 18) parts.push({ kind: "text", id: "next", text: "正在验证。" });
    parts.push({ kind: "step", id: "s" + i, stepIndex: i, taskId: "task-1" });
  });
  const { holder } = await mountMessages({
    asking: true, tasks: { "task-1": makeTask(steps) },
    messages: [{ id: "m", role: "assistant", taskId: "task-1", text: "", parts }],
  });
  const summaries = holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group-head");
  expect(summaries).toHaveLength(2);
  expect(summaries[0].textContent).toContain("编辑了 2 个文件 · 执行了 15 条命令");
  expect(summaries[1].textContent).toContain("正在执行 1 条命令");
  expect(holder.querySelector("[data-step-part]")).toBeNull();
  await act(async () => summaries[0].click());
  expect(holder.querySelectorAll(".extreme-activity-sections .extreme-core-step-group-head").length).toBeGreaterThan(1);
  expect(summaries[1].getAttribute("aria-expanded")).toBe("false");
});

it("连续三批复用一行，保留失败，详细模式可查看原始批次", async () => {
  vi.useFakeTimers();
  const command = "ls -la /srv/site/current /srv/site/backups /srv/site/releases";
  const steps = [makeStep(), makeStep({ id: "agent-1", state: "failed", exitCode: 1 }),
    makeStep({ id: "agent-2", title: command, command, state: "running" })];
  const parts = steps.flatMap((step, stepIndex) => {
    const part: MessagePart = { kind: "step", id: "part-" + stepIndex, taskId: "task-1", stepIndex, label: step.title };
    return stepIndex === 2 ? [part] : finishToolBatch([part], "task-1");
  });
  const message: ExtremeMessage = { id: "many", role: "assistant", taskId: "task-1", text: "", parts };
  const {holder, rerender} = await mountMessages({asking: true, messages: [message], tasks: {"task-1": makeTask(steps)}});
  const heads = () => holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group-head");
  expect(heads()).toHaveLength(1);
  expect(heads()[0].textContent).not.toMatch(/项失败|项成功/);
  expect(heads()[0].querySelector(".thought-line__glyph")).toBeTruthy();
  expect(heads()[0].textContent).toContain("正在执行 3 条命令");
  const caption = heads()[0].querySelector(".thought-line__text")!;
  expect(heads()[0].textContent).not.toContain("/srv/site");
  await rerender({ asking: true, messages: [{ ...message, parts: finishToolBatch(parts, "task-1") }],
    tasks: { "task-1": makeTask([...steps.slice(0, 2), { ...steps[2], state: "success" }], { runtimePhase: "model_requesting" }) } });
  await act(async () => { vi.advanceTimersByTime(250); });
  expect(heads()[0].querySelector(".thought-line__text")).toBe(caption);
  expect(heads()[0].title).not.toMatch(/项失败|项成功/);
  const thinking = holder.querySelector('[data-testid="extreme-turn-wait"]');
  expect(thinking?.querySelector(".extreme-text-sweep")?.textContent).toBe("正在思考");
  expect(thinking?.querySelector(".ll-run, .status-mark, svg")).toBeNull();
  await act(async () => heads()[0].click());
  expect(heads()[0].textContent).toContain("2 项成功");
  expect(heads()[0].textContent).toContain("1 项失败");
  expect(holder.querySelectorAll("[data-step-part]")).toHaveLength(3);
  expect(holder.textContent).toContain("列出目录内容 · ls");
  expect(holder.textContent).not.toContain(command);
  await act(async () => holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-head")[2].click());
  expect(holder.textContent).toContain(command);
  await act(async () => { useExtremeSettingsStore.setState({ toolDetails: "expanded" }); });
  expect(heads()).toHaveLength(3);
});

it("历史 58 次操作共用一个组时，保留全部 52 次成功和 6 次失败，不重复首条说明", async () => {
  const steps = Array.from({ length: 58 }, (_, i) => makeStep({
    id: "agent-" + i, groupId: "legacy", title: "检查文件 " + i,
    ...(i >= 52 ? { state: "failed" as const, exitCode: 1 } : {}),
  }));
  const props = (count: number) => {
    const parts: MessagePart[] = [{ kind: "note", id: "n", groupId: "legacy", text: "查看前端目录" }];
    for (let i = 0; i < count; i++) {
      parts.push(...finishToolBatch([{ kind: "step", id: "s" + i, stepIndex: i, taskId: "task-1" }], "task-1"));
    }
    return {
      asking: count < 58, tasks: { "task-1": makeTask(steps.slice(0, count), { status: count < 58 ? "running" : "done" }) },
      messages: [{ id: "m", role: "assistant" as const, taskId: "task-1", text: "", parts }],
    };
  };
  const { holder, rerender } = await mountMessages(props(8));
  const heads = () => Array.from(holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group-head"));
  const initial = heads()[0];
  await act(async () => initial.click());
  await rerender(props(58));
  expect(heads()[0]).toBe(initial);
  expect(initial.getAttribute("aria-expanded")).toBe("true");
  expect(initial.textContent).toContain("执行了 58 条命令");
  expect(initial.textContent).toContain("52 项成功");
  expect(initial.textContent).toContain("6 项失败");
  const sections = heads().slice(1);
  expect(sections.map(h => h.dataset.stepIndices?.split(" ").length)).toEqual([8, 8, 8, 8, 8, 8, 8, 2]);
  expect(sections.filter(h => h.textContent?.includes("查看前端目录"))).toEqual([sections[0]]);
  expect(sections[0].getAttribute("aria-expanded")).toBe("true");
  expect(sections[1].textContent).toContain("检查文件 8");
  for (const head of sections.slice(1)) {
    expect(head.textContent).not.toMatch(/项失败|项成功/);
    expect(head.querySelector(".thought-line__glyph")).toBeNull();
  }
  await act(async () => { sections.slice(1).forEach(h => h.click()); });
  expect(sections[6].textContent).toContain("4 项失败");
  expect(sections[7].textContent).toContain("2 项失败");
  expect(Array.from(holder.querySelectorAll("[data-step-part]"), row => row.getAttribute("data-step-part")))
    .toEqual(steps.map((_, i) => "s" + i));
});

it("未登记计划也按后台组分开，同一计划下区分查询、修改与复核", async () => {
  const steps = ["目录", "脚本", "部署", "更新配置", "复核", "检查日志"].map((title, i) => makeStep({
    id: "agent-" + i, title, groupId: ["a", "b", "c", "c", "c", "d"][i],
    planStepId: i >= 2 ? "p1" : undefined, risk: i === 3 ? "write" : "read",
  }));
  const parts: MessagePart[] = [{ kind: "plan", id: "plan", taskId: "task-1", plan: makePlan("running") }];
  steps.forEach((_, i) => {
    if (i === 5) parts.push({ kind: "note", id: "n", groupId: "d", text: "核对发布后的日志" });
    parts.push({ kind: "step", id: "s" + i, stepIndex: i, taskId: "task-1" });
  });
  const { holder } = await mountMessages({
    asking: true, tasks: { "task-1": makeTask(steps) },
    messages: [{ id: "m", role: "assistant", taskId: "task-1", text: "", parts }],
  });
  const parent = holder.querySelector<HTMLButtonElement>("[data-activity-summary] .extreme-core-step-group-head")!;
  expect(parent.textContent).toContain("执行了 6 条命令");
  await act(async () => parent.click());
  expect(Array.from(holder.querySelectorAll(".extreme-activity-sections .extreme-core-step-group-title"), el => el.textContent))
    .toEqual(["目录", "脚本", "检查容器状态", "更新配置", "复核", "核对发布后的日志"]);
  const heads = holder.querySelectorAll<HTMLButtonElement>(".extreme-activity-sections .extreme-core-step-group-head");
  await act(async () => heads[2].click());
  expect(pickPlanRow(holder, "task-1", "p1")).toBeNull();
  const { workspaceId, stepReveal } = useExtremeStore.getState();
  try {
    await act(async () => { useExtremeStore.setState({
      workspaceId: "ws-1", stepReveal: { workspaceId: "ws-1", taskId: "task-1", planStepId: "p1" },
    }); });
    expect(pickPlanRow(holder, "task-1", "p1")?.dataset.stepPart).toBe("s5");
    expect(Array.from(heads, h => h.getAttribute("aria-expanded"))).toEqual(["false", "false", "true", "false", "false", "true"]);
  } finally {
    await act(async () => { useExtremeStore.setState({ workspaceId, stepReveal }); });
  }
});

it("同一阶段计时跨命令累积，手动展开不受新输出影响，切换阶段独立计时", async () => {
  vi.useFakeTimers();
  const parts: MessagePart[] = [
    { kind: "plan", id: "plan", taskId: "task-1", plan: makePlan("running") },
    { kind: "step", id: "a", taskId: "task-1", stepIndex: 0 },
  ];
  const props = (steps: DeployStep[]) => ({
    messages: [{ id: "m", role: "assistant" as const, taskId: "task-1", text: "", parts: [...parts] }],
    asking: true, tasks: { "task-1": makeTask(steps) },
  });
  const a = makeStep({ planStepId: "p1", state: "running", elapsedMs: undefined });
  const { holder, rerender } = await mountMessages(props([a]));
  const head = holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
  const timer = () => head.querySelector(".extreme-core-step-group-duration")?.textContent;
  await act(async () => { vi.advanceTimersByTime(3000); head.click(); });
  expect(timer()).toBe("3 秒");
  const row = holder.querySelector<HTMLButtonElement>(".extreme-core-step-head")!;
  await act(async () => row.click());
  const done = { ...a, state: "success" as const, elapsedMs: 3000 };
  const b = makeStep({ id: "agent-1", planStepId: "p1", state: "running", elapsedMs: undefined, title: "检查日志" });
  parts.push({ kind: "step", id: "b", taskId: "task-1", stepIndex: 1 });
  await rerender(props([done, b]));
  await act(async () => { vi.advanceTimersByTime(2000); });
  expect(timer()).toBe("5 秒");
  expect(holder.querySelector(".extreme-core-step-head")).toBe(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(head.textContent).not.toContain("检查日志");
  parts.push({ kind: "step", id: "c", taskId: "task-1", stepIndex: 2, planStepId: "p2" });
  await rerender(props([done, { ...b, state: "success", elapsedMs: 2000 },
    makeStep({ id: "agent-2", title: "核对端口", state: "running", elapsedMs: undefined })]));
  await act(async () => { vi.advanceTimersByTime(1000); });
  const heads = holder.querySelectorAll(".extreme-activity-sections .extreme-core-step-group-head");
  expect(heads).toHaveLength(2);
  expect(heads[0].querySelector(".extreme-core-step-group-duration")?.textContent).toBe("5 秒");
  expect(holder.querySelector(".extreme-core-step-head")?.getAttribute("aria-expanded")).toBe("true");
  expect(heads[1].getAttribute("aria-expanded")).toBe("false");
  expect(heads[1].textContent).toContain("1 秒");
});

it("并行调度只有父步骤带计划编号时，仍共用一行且保留各自的定位入口", async () => {
  const steps = [makeStep({ sourceTool: "parallel_readonly_agents", planStepId: "p1", elapsedMs: 4000 }),
    ...["磁盘", "端口"].map((title, index) => makeStep({
      id: "agent-" + (index + 1), title, sourceTool: "child_agent", elapsedMs: 3200,
      childRun: { id: "run" + index, goal: title, dependsOn: [], model: "m", revision: 0, unapplied: false, activity: [] },
    }))].map(step => ({ ...step, groupId: "children-0" }));
  const parts: MessagePart[] = steps.map((_, stepIndex) => ({
    kind: "step", id: "s" + stepIndex, taskId: "task-1", stepIndex,
  }));
  const { holder } = await mountMessages({
    messages: [{ id: "m", role: "assistant", taskId: "task-1", text: "", parts }],
    asking: false, tasks: { "task-1": makeTask(steps, { status: "done" }) }, onOpenOutput: vi.fn(),
  });
  const heads = holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group-head");
  expect(heads).toHaveLength(1);
  expect(heads[0].textContent).toContain("2 个子任务");
  expect(heads[0].textContent).toContain("4 秒");
  await act(async () => heads[0].click());
  expect(holder.querySelector('[data-plan-step="p1"]')?.getAttribute("data-step-index")).toBe("0");
  expect(holder.querySelector('[data-step-index="2"]')?.textContent).toContain("端口");
});

it("达到执行轮数上限后提供检查点，保留命令详情且不重复显示", async () => {
  const task = makeTask([makeStep()], { status: "failed" });
  const onResumeTask = vi.fn();
  const {holder} = await mountMessages({asking: false, tasks: { "task-1": task }, onResumeTask,
    messages: [{id: "interrupted", role: "assistant", text: "", taskId: "task-1", interrupted: "failed",
      interruptReason: "这次任务已经尝试了 60 轮，仍未得出结论，先停在这里（停在「docker ps」）"}]});
  const status = holder.querySelector('[data-testid="extreme-message-interrupted"]')!;
  expect(status.textContent).toContain("60 轮执行上限");
  expect(status.textContent).not.toContain("docker ps");
  await act(async () => status.querySelector("button")!.click());
  expect(onResumeTask).toHaveBeenCalledWith(task);
});

function reportText(task: TaskCardModel) {
  const holder = document.createElement("div");
  holder.innerHTML = renderToStaticMarkup(<TaskRunResult task={task} />);
  return holder.textContent ?? "";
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
    expect(holder.textContent).not.toContain("正在思考");
    expect(holder.textContent).not.toContain("最近检查");
    await act(async () => { vi.advanceTimersByTime(220); });
    expect(holder.textContent).not.toContain("最近检查");
    await act(async () => holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!.click());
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

describe("回执按每台服务器的最后一次变更核对", () => {
  const write = makeStep({ id: "apply", kind: "up", title: "更新", serverId: "a", server: "A" });
  const verify = makeStep({ id: "verify", kind: "verify", title: "核对", serverId: "a", server: "A" });
  const receipt = (steps: DeployStep[]) =>
    reportText(makeTask(steps, { source: undefined, kind: "deploy", status: "done" }));
  const summary = (text: string) => text.split("查看依据")[0];

  it("实际静态部署计划的前置检查仅供参考，写后验证保留真实状态", () => {
    const plan = buildStaticUpdatePlan({ root: "/fixture", zipPath: "/fixture.zip" })
      .map((step): DeployStep => ({ ...step, state: "success" }));
    const text = receipt(plan);
    expect(summary(text)).toContain("验证站点响应 (通过)");
    expect(summary(text)).not.toContain("检查 ZIP 布局");
    expect(text).toContain("检查 ZIP 布局与站点目录 · 已完成");
    expect(text).toContain("独立检查，不作为本次变更依据");
    const incomplete = receipt(plan.slice(0, -1));
    expect(summary(incomplete)).toContain("缺少可确认的验证记录");
    expect(incomplete).not.toContain("(通过)");
  });

  it("跨主机、写前、再次写入前的检查不能替当前变更背书", () => {
    expect(summary(receipt([write, verify]))).toContain("核对 (通过)");
    for (const steps of [
      [write, { ...verify, serverId: "b", server: "B" }],
      [verify, write],
      [write, verify, { ...write, id: "apply-2" }],
      [write, { ...verify, serverId: undefined, server: "B" }],
      [write, { ...verify, id: "" }],
    ]) {
      const text = receipt(steps);
      expect(summary(text)).toContain("缺少可确认的验证记录");
      expect(text).not.toContain("(通过)");
      expect(text).toContain("核对 · 已完成");
    }
  });

  it("多目标分别展示缺口与已确认的核对，失败、拦截和未知保持原分类", () => {
    const second = { ...write, id: "b-write", serverId: "b", server: "B" };
    const partial = summary(receipt([write, second, verify]));
    expect(partial).toContain("A · 核对 (通过)");
    expect(partial).toContain("B · 缺少可确认的验证记录");
    const checkB = { ...verify, id: "b-verify", serverId: "b", server: "B" };
    for (const [patch, label] of [
      [{ state: "failed" }, "未通过"],
      [{ category: "denied" }, "未执行"],
      [{ stale: true }, "结果待核实"],
      [{}, "通过"],
    ] as const) {
      const text = summary(receipt([write, second, verify, { ...checkB, ...patch }]));
      expect(text).toContain("A · 核对 (通过)");
      expect(text).toContain("B · 核对 (" + label + ")");
    }
    expect(summary(receipt([verify]))).toContain("验证结果 · 核对 (通过)");
  });

  it("旧记录没有可靠目标或步骤序号时不推断；Agent 的核对不会被独立检查挤掉", () => {
    const change = { ...write, kind: "tool" as const, risk: "write" as const, id: "agent-0" };
    const read = { ...verify, kind: "tool" as const, risk: "read" as const, id: "agent-1" };
    const task = makeTask([change, read], {
      status: "done", outcome: { level: "verified", reason: "", evidence: ["#1 更新", "#2 核对"] },
    });
    for (const steps of [
      [{ ...change, id: "agent-" }, read],
      [{ ...change, id: "agent-2" }, read],
      [change, { ...verify, id: "legacy" }],
      [change, read, { ...change, id: "agent-2" }],
      [change, read, { ...read, serverId: "b" }],
      [change, read].map((step) => ({ ...step, serverId: undefined })),
    ]) {
      const text = reportText({ ...task, sessionId: "", steps });
      expect(summary(text)).toContain("缺少可确认的验证记录");
      expect(text).not.toContain("(通过)");
    }
    const text = reportText({ ...task, steps: [change, read, { ...verify, title: "无关检查" }] });
    expect(summary(text)).toContain("核对 (通过)");
    expect(summary(text)).not.toContain("无关检查");
  });

  it("历史部署按计划顺序，乱序到达的 Agent 事件按原始序号", () => {
    const restore = (steps: DeployStep[]) => cardFromRecord({
      id: "task-1", kind: "deploy", goal: "更新站点", server: "A", sessionId: "session-a",
      status: "success", createdAt: 1, summary: "", planJson: JSON.stringify(steps),
      outcomeJson: JSON.stringify({ level: "verified", reason: "", evidence: ["#2 核对"] }),
    });
    const history = restore([verify, write]);
    expect(history.kind).toBe("automation");
    expect(summary(reportText(history))).toContain("缺少可确认的验证记录");

    const change = { ...write, kind: "tool" as const, risk: "write" as const, id: "agent-0" };
    const read = { ...verify, kind: "tool" as const, risk: "read" as const, id: "agent-1" };
    expect(summary(reportText(restore([read, change])))).toContain("核对 (通过)");
    const later = { ...change, id: "agent-2" };
    expect(summary(reportText(restore([later, read, change])))).toContain("缺少可确认的验证记录");
  });

  it("英文回执也将独立检查与本次核对分开", async () => {
    await i18n.changeLanguage("en");
    const text = receipt([verify, write]);
    expect(text).toContain("No confirmed verification record");
    expect(text).toContain("Independent check");
    expect(text).not.toContain("(Passed)");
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
    expect(resolveTurnWaitLabel({ ...phase, hasSteps: true })).toBe("正在思考");
    expect(resolveTurnWaitLabel({ ...phase, hasSteps: false })).toBe("正在思考");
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
  it("同一条回复补齐任务编号时，已显示的思考行不闪断", async () => {
    vi.useFakeTimers();
    const message: ExtremeMessage = { id: "pending", role: "assistant", text: "" };
    const props = { workspaceId: "ws-1", asking: true, messages: [message] };
    const { holder, rerender } = await mountMessages(props);
    await act(async () => { vi.advanceTimersByTime(220); });
    const loader = holder.querySelector('[data-testid="extreme-thinking"]');
    expect(loader?.textContent).toBe("正在思考");
    expect(loader?.querySelector(".extreme-text-sweep")?.textContent).toBe("正在思考");
    expect(loader?.querySelector(".ll-run, .status-mark, svg")).toBeNull();
    const task = makeTask([], { runtimePhase: "model_requesting" });
    await rerender({ ...props, messages: [{ ...message, taskId: task.id }], tasks: { [task.id]: task } });
    expect(holder.querySelector('[data-testid="extreme-thinking"]')).toBe(loader);
    await rerender({ ...props, messages: [{ ...message, taskId: task.id, text: "检查完成" }], tasks: { [task.id]: { ...task, runtimePhase: null } } });
    expect(holder.textContent).not.toContain("正在思考");
  });

  it("已结束或中断的补充不会继续显示正在处理", async () => {
    vi.useFakeTimers();
    const message: ExtremeMessage = { id: "finished", role: "assistant", text: "", taskId: "task-1", awaitingReply: true };
    const { holder, rerender } = await mountMessages({
      asking: false, messages: [message], tasks: { "task-1": makeTask([], { status: "done" }) },
    });
    expect(holder.querySelector(".extreme-core-reply-wait")).toBeNull();
    await rerender({ asking: true, messages: [{ ...message, interrupted: "failed" }] });
    await act(async () => { vi.advanceTimersByTime(300); });
    expect(holder.textContent).toContain("回复中断");
    expect(holder.querySelector(".extreme-core-reply-wait")).toBeNull();
  });

  it("服务卡到达后仍在请求模型时有且仅有一行进度，正文接管后消失", async () => {
    vi.useFakeTimers();
    const task = makeTask([makeStep()], { runtimePhase: "model_requesting" });
    const parts: MessagePart[] = [
      { kind: "plan", id: "plan", taskId: task.id, plan: makePlan("done") },
      ...finishToolBatch([{ kind: "step", id: "s0", taskId: task.id, stepIndex: 0 }], task.id),
      { kind: "service-list", id: "services", taskId: task.id, list: {
        type: "service-list.v1", listId: "demo", taskId: task.id, title: "服务列表",
        serverName: "demo", sessionId: "sess-1", items: [], verifiedAt: 1,
      } },
    ];
    const message: ExtremeMessage = { id: "answer", role: "assistant", text: "", taskId: task.id, parts };
    const { holder, rerender } = await mountMessages({ asking: true, messages: [message], tasks: { [task.id]: task } });
    await act(async () => { vi.advanceTimersByTime(250); });
    expect(holder.querySelector('[data-testid="service-list-card"]')).toBeTruthy();
    expect(holder.querySelectorAll(".extreme-core-reply-wait")).toHaveLength(1);
    expect(holder.textContent).toContain("正在整理结果");
    await rerender({ asking: true, messages: [{ ...message, text: "本次检查", parts: [...parts,
      { kind: "text", id: "final", text: "本次检查" }] }], tasks: { [task.id]: { ...task, runtimePhase: null } } });
    expect(holder.querySelector(".extreme-core-reply-wait")).toBeNull();
  });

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
    expect(stage?.textContent).toBe("正在思考");
    expect(head.textContent).not.toContain("正在思考");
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

    // 批次结束的瞬间不闪现“正在思考”，稳定后在步骤下方独立显示。
    expect(holder.querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    expect(holder.textContent).not.toContain("正在整理结果");
    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("正在整理结果");

    const waiting = holder.querySelector('[data-testid="extreme-turn-wait"]');
    expect(waiting?.previousElementSibling?.classList.contains("extreme-core-step-group")).toBe(true);
    expect(waiting?.querySelector('.status-mark[data-status="running"]')).toBeTruthy();
    expect(waiting?.querySelector(".ll-run")).toBeNull();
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
    expect(holder.textContent).not.toContain("正在思考");

    // 4) 中途停顿 1 秒（1000ms）：不靠静默计时重新挂出提示
    await act(async () => {
      vi.advanceTimersByTime(1000);
    });
    expect(holder.textContent).not.toContain("正在整理结果");
    expect(holder.textContent).not.toContain("正在思考");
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
    expect(holder.textContent).not.toContain("正在思考");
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

  it("等首段正文时私有推理与被过滤内部标记保持「正在思考」，切换对话隔离计时状态", async () => {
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
    expect(holder.textContent).toContain("正在思考");

    // 切到另一条对话 ws-b：计时器复位，不会把旧对话已经到点的「正在思考」直接带过去
    await rerender({
      workspaceId: "ws-b",
      asking: true,
      messages: [{ id: "m-init", role: "assistant", text: "" }],
    });
    expect(holder.textContent).not.toContain("正在思考");

    // 新对话真正等满 200ms 才出现「正在思考」，且首字到达同帧撤掉
    await act(async () => {
      vi.advanceTimersByTime(220);
    });
    expect(holder.textContent).toContain("正在思考");

    await rerender({
      workspaceId: "ws-b",
      asking: true,
      messages: [{ id: "m-init", role: "assistant", text: "好" }],
    });
    expect(holder.textContent).not.toContain("正在思考");
    expect(holder.textContent).toContain("好");
  });
});

it("52 次操作只展示三个主目标，工具批次和重试留在内部", async () => {
  const phases = ["核对现场环境", "发布前端资源", "验证线上版本"];
  const plan = makePlan("running");
  plan.steps = phases.flatMap((phase, i) => [0, 1].map(j => ({ ...plan.steps[0], phase, id: "p" + (2 * i + j) })));
  const steps = Array.from({ length: 52 }, (_, i) => makeStep({
    id: "agent-" + i, planStepId: "p" + Math.floor(i / 9), groupId: "g" + Math.floor(i / 3),
    state: i === 51 ? "running" : i === 5 ? "failed" : "success",
  }));
  const parts: MessagePart[] = [{ kind: "plan", taskId: "task-1", id: "plan", plan }];
  steps.forEach((_, i) => parts.push({ kind: "step", taskId: "task-1", stepIndex: i, id: "s" + i }));
  const { holder } = await mountMessages({
    asking: true, tasks: { "task-1": makeTask(steps) },
    messages: [{ id: "m", role: "assistant", taskId: "task-1", text: "", parts }],
  });
  expect(Array.from(holder.querySelectorAll(".extreme-core-step-group-title"), el => el.textContent)).toEqual(phases);
  expect(holder.querySelector("[data-step-part]")).toBeNull();
});

it("历史消息仅回放部署结果，保留用户原文和代码示例", async () => {
  const { holder } = await mountMessages({ asking: false, tasks: {}, messages: [
    { id: "u", role: "user", text: "解释 [[start]]" },
    { id: "a", role: "assistant", text: "已完成\n[[upload]]\n[[plan:api]]\n[[start]]\n`[[plan:example]]`" },
  ] });
  const prose = holder.querySelector('[data-role="assistant"]')?.textContent;
  expect(prose).toContain("已完成");
  expect(prose).toContain("[[plan:example]]");
  expect(prose).not.toMatch(/\[\[(?:plan:api|start|upload)\]\]/);
  expect(holder.textContent).toContain("解释 [[start]]");
});
