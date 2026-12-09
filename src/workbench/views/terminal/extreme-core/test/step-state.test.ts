import { describe, expect, it } from "vitest";
import type { AgentEvent, AgentStep } from "@/api/types/agent";
import type { DeployStep } from "../deploy-plan";
import { mergeAgentStep } from "../agent-steps";
import { cardFromRecord, settleTerminalSteps } from "../task-view";
import {
  deployStepOutcome,
  distributionLabels,
  outcomeStatusText,
  stepOutcome,
  tallyOutcomes,
  unexecutedReason,
} from "../step-state";
import type { ApprovalEntry } from "../view/types";

/** 极简翻译：把 `{{name}}` 换成参数值，key 原样返回（与界面语言无关）。 */
const t = (key: string, options?: Record<string, unknown>) => {
  if (!options) return key;
  return key.replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(options[name] ?? ""));
};

const step = (patch: Partial<DeployStep> = {}): DeployStep => ({
  id: "agent-0",
  kind: "tool",
  title: "检查 Nginx 配置",
  detail: "",
  command: "nginx -t",
  state: "success",
  exitCode: 0,
  ...patch,
});

const approval = (patch: Partial<ApprovalEntry> = {}): ApprovalEntry => ({
  approval: {
    taskId: "task-1",
    callId: "call-1",
    stepIndex: 0,
    tool: "run_shell",
    server: "srv",
    risk: "write",
    command: "systemctl restart nginx",
    cwd: "/root",
  },
  phase: "pending",
  failure: null,
  closed: false,
  ...patch,
});

const part = (patch: Partial<{ denied: boolean; internal: boolean }> = {}) => ({
  kind: "step" as const,
  id: "s0",
  taskId: "task-1",
  stepIndex: 0,
  ...patch,
});

describe("步骤真实状态", () => {
  it("全被拦下：只算未执行，不混进已执行", () => {
    const steps = Array.from({ length: 6 }, (_, index) => ({
      step: step({
        id: `agent-${index}`,
        state: "skipped",
        category: "denied",
        blocked: "read_only",
      }),
      part: { ...part(), id: `s${index}`, stepIndex: index },
    }));
    const tally = tallyOutcomes(
      steps.map((item) => stepOutcome({ ...item, taskEnded: true })),
    );
    expect(tally).toMatchObject({
      total: 6,
      success: 0,
      failed: 0,
      unverified: 0,
      unexecuted: 6,
    });
    expect(distributionLabels(tally, t)).toEqual(["6 项未执行"]);
    // 收起标题不再声称"已执行"。
    expect(t("{{n}} 项操作", { n: tally.total })).toBe("6 项操作");
  });

  it("部分成功：给出真实分布，失败与未执行分开统计", () => {
    const outcomes = [
      stepOutcome({ step: step(), part: part(), taskEnded: true }),
      stepOutcome({ step: step({ id: "agent-1" }), part: part(), taskEnded: true }),
      stepOutcome({
        step: step({ id: "agent-2", state: "failed", stderr: "nginx: [emerg]" }),
        part: part(),
        taskEnded: true,
      }),
      stepOutcome({
        step: step({ id: "agent-3", state: "skipped", category: "denied", blocked: "user_denied" }),
        part: part({ denied: true }),
        taskEnded: true,
      }),
      stepOutcome({
        step: step({ id: "agent-4", state: "skipped", category: "denied", blocked: "expired" }),
        part: part(),
        taskEnded: true,
      }),
      stepOutcome({
        step: step({ id: "agent-5", state: "skipped", category: "denied", blocked: "cancelled" }),
        part: part(),
        taskEnded: true,
      }),
    ];
    const tally = tallyOutcomes(outcomes);
    expect(tally).toMatchObject({ success: 2, failed: 1, unexecuted: 3, unverified: 0 });
    expect(tally.executed).toBe(3);
    expect(distributionLabels(tally, t)).toEqual(["2 项成功", "1 项失败", "3 项未执行"]);
  });

  it("执行失败仍显示失败，不被当成未执行或待核实", () => {
    const outcome = stepOutcome({
      step: step({ state: "failed", exitCode: 1, stderr: "permission denied" }),
      part: part(),
      taskEnded: true,
    });
    expect(outcome).toBe("failed");
    expect(outcomeStatusText(outcome, { step: step({ state: "failed" }), part: part() }, t)).toBe(
      "失败",
    );
  });

  it("审批被拒：未执行并保留用户拒绝的原因", () => {
    const entry = approval({ phase: "denied" });
    const outcome = stepOutcome({
      step: step({ state: "waiting" }),
      part: part(),
      approval: entry,
      taskEnded: true,
    });
    expect(outcome).toBe("unexecuted");
    expect(outcomeStatusText(outcome, { step: step({ state: "waiting" }), part: part(), approval: entry }, t)).toBe(
      "已拒绝 · 未执行",
    );
    expect(unexecutedReason({ step: step({ state: "waiting" }), part: part(), approval: entry }, t)).toBe(
      "你拒绝了这个操作，没有执行",
    );
  });

  it("待确认时任务结束：命令确认没发出，不显示失败", () => {
    const entry = approval({ phase: "pending" });
    const outcome = stepOutcome({
      step: step({ state: "waiting", risk: "write" }),
      part: part(),
      approval: entry,
      taskEnded: true,
    });
    expect(outcome).toBe("unexecuted");
    expect(unexecutedReason({ step: step({ state: "waiting" }), part: part(), approval: entry }, t)).toBe(
      "等待确认时任务结束，命令没有发出",
    );
  });

  it("执行后断线：只有能证明没发出才算未执行，其余是结果待核实", () => {
    // 后端中断收尾：已发出但缺结果。
    expect(
      stepOutcome({
        step: step({ state: "skipped", blocked: "interrupted_unknown" }),
        part: part(),
        taskEnded: true,
      }),
    ).toBe("unverified");
    // 还在跑就断了。
    expect(
      stepOutcome({ step: step({ state: "running" }), part: part(), taskEnded: true }),
    ).toBe("unverified");
    // 有下发痕迹的 skipped（旧收尾）不能当未执行。
    expect(
      stepOutcome({
        step: step({ state: "skipped", stdout: "partial output", elapsedMs: 900 }),
        part: part(),
        taskEnded: true,
      }),
    ).toBe("unverified");
    // 旧记录没有分类、没有证据：按未知处理。
    expect(
      stepOutcome({ step: step({ state: "skipped" }), part: part(), taskEnded: true }),
    ).toBe("unverified");
    // 任务卡还没接回来。
    expect(stepOutcome({ part: part(), taskEnded: true })).toBe("unverified");
    // 从未开始：确认没发出。
    expect(
      stepOutcome({ step: step({ state: "pending" }), part: part(), taskEnded: true }),
    ).toBe("unexecuted");
  });
});

const event = (patch: Partial<AgentEvent>): AgentEvent => ({
  taskId: "task-1",
  kind: "tool_finished",
  stepIndex: 0,
  callId: "call-1",
  state: "success",
  ...patch,
});

describe("乱序与重复事件", () => {
  it("结束先到、工具结果晚到：晚到结果修正状态并清掉未知标记", () => {
    let steps: AgentStep[] = [];
    steps = mergeAgentStep(steps, {
      ...event({ kind: "tool_started", state: "running", command: "systemctl restart nginx" }),
      tool: "run_shell",
    });
    // 中断收尾：先被标成"已发出、结果未知"。
    steps = mergeAgentStep(steps, event({ state: "skipped", blocked: "interrupted_unknown", stale: true }));
    expect(steps[0].state).toBe("skipped");
    expect(steps[0].stale).toBe(true);

    // 真正的结果后到：success + 完整输出。
    steps = mergeAgentStep(steps, event({ state: "success", stdout: "ok", exitCode: 0 }));
    expect(steps[0].state).toBe("success");
    expect(steps[0].stale).toBe(false);
    expect(steps[0].blocked).toBeNull();
    expect(steps[0].stdout).toBe("ok");
    expect(
      stepOutcome({
        step: step({ state: "success", stdout: "ok", stale: false }),
        part: part(),
        taskEnded: true,
      }),
    ).toBe("success");
  });

  it("已确认的终态不会被迟到的另一个终态改写", () => {
    let steps = mergeAgentStep([], event({ state: "success", stdout: "ok" }));
    steps = mergeAgentStep(steps, event({ state: "failed", stderr: "late duplicate" }));
    expect(steps[0].state).toBe("success");
  });

  it("按调用 ID 关联：重复事件不会多出一行", () => {
    let steps = mergeAgentStep([], event({ kind: "tool_started", state: "running" }));
    steps = mergeAgentStep(steps, event({ kind: "tool_started", state: "running" }));
    expect(steps).toHaveLength(1);
  });
});

describe("历史重载", () => {
  it("任务停止时：已发出的按未知收尾，待确认的按未执行收尾", () => {
    const settled = settleTerminalSteps(
      [
        step({ id: "agent-0", state: "running", category: "executed", command: "systemctl restart nginx" }),
        step({ id: "agent-1", state: "waiting", category: undefined, command: "rm -f /tmp/a", exitCode: null }),
        step({ id: "agent-2", state: "pending", category: undefined, exitCode: null }),
      ],
      "cancelled",
      (key) => key,
    );
    expect(settled.map((item) => item.blocked)).toEqual([
      "uncertain",
      "cancelled",
      "cancelled",
    ]);
    expect(settled.map((item) => deployStepOutcome(item))).toEqual([
      "unverified",
      "unexecuted",
      "unexecuted",
    ]);
  });

  it("中断前的完成结果标成待核实，拦下的步骤保持未执行", () => {
    const interrupted = cardFromRecord({
      id: "task-1",
      kind: "probe",
      server: "srv",
      sessionId: "ssh-1",
      status: "running",
      summary: "",
      planJson: JSON.stringify([
        step({ id: "agent-0", state: "running" }),
        step({ id: "agent-1", state: "skipped", category: "denied", blocked: "read_only" }),
        step({ id: "agent-2", state: "success", stale: true }),
      ]),
      createdAt: 1,
    });
    expect(interrupted.status).toBe("interrupted");
    const outcomes = interrupted.steps.map((item) => deployStepOutcome(item));
    expect(outcomes).toEqual(["unverified", "unexecuted", "unverified"]);
    expect(distributionLabels(tallyOutcomes(outcomes), t)).toEqual([
      "1 项未执行",
      "2 项结果待核实",
    ]);
  });
});
