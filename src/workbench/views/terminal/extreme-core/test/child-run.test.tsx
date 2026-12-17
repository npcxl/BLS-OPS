import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import type { ChildRun } from "@/api/types/agent";
import { mergeAgentStep, toDeploySteps } from "../agent-steps";
import { ChildRunDetail } from "../view/ChildRunDetail";
import { LiveChildren, WaitDuration } from "../view/LiveRunProgress";
import type { DeployStep } from "../deploy-plan";

const run: ChildRun = {
  id: "unique", goal: "Check disk", model: "test-model", revision: 2,
  dependsOn: ["disk"], unapplied: false,
  activity: [{ index: 0, state: "running", title: "df -h", tool: "run_shell", excerpt: "", elapsedMs: 0 }],
};
const step: DeployStep = {
  id: "agent-1", kind: "tool", sourceTool: "child_agent", server: "a",
  state: "running", title: "Disk", detail: "", childRun: run,
};
afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it("子任务进度按运行标识和版本隔离，迟到事件不会改写终态", () => {
  const progress = { kind: "child_progress", taskId: "p", stepIndex: 1, state: "running", tool: "child_agent", childRun: run };
  const list = mergeAgentStep([], progress);
  expect(toDeploySteps(list, (k) => k)[0]).toMatchObject({ childRun: run, childGoal: run.goal, childDependsOn: ["disk"] });
  for (const patch of [{ id: "other" }, { revision: 1 }]) {
    expect(mergeAgentStep(list, { ...progress, childRun: { ...run, ...patch } })).toBe(list);
  }
  const done = mergeAgentStep(list, { ...progress, kind: "tool_finished", state: "success" });
  expect(mergeAgentStep(done, progress)).toBe(done);
});

it("子代理明细只操作指定运行，结束后撤掉控制并可单独重试", async () => {
  const control = vi.spyOn(opsApi, "aiAgentChildControl").mockResolvedValue(true);
  const retry = vi.fn().mockResolvedValue(true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    await act(async () => root.render(<ChildRunDetail taskId="p" step={step} onRetry={retry} />));
    const input = holder.querySelector("input")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "check logs");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => { holder.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
    expect(control).toHaveBeenCalledWith("p", "unique", "steer", "check logs");
    await act(async () => holder.querySelector("button")!.click());
    expect(control).toHaveBeenCalledWith("p", "unique", "stop", undefined);
    const failed = { ...step, state: "failed" as const };
    await act(async () => root.render(<ChildRunDetail taskId="p" step={failed} onRetry={retry} />));
    expect(holder.querySelector("form")).toBeNull();
    await act(async () => holder.querySelector("button")!.click());
    expect(retry).toHaveBeenCalledWith(failed);
  } finally {
    act(() => root.unmount());
    holder.remove();
  }
});

it("长任务显示实际等待时间，子代理可直接定位到对应详情", async () => {
  vi.useFakeTimers();
  const open = vi.fn();
  const holder = document.createElement("div");
  const root = createRoot(holder);
  try {
    act(() => root.render(<><WaitDuration reason="waiting" /><LiveChildren steps={[step]} onOpen={open} /></>));
    expect(holder.textContent).toContain("df -h");
    expect(holder.textContent).not.toContain("waiting");
    act(() => vi.advanceTimersByTime(21000));
    expect(holder.textContent).toContain("waiting");
    holder.querySelector("button")!.click();
    expect(open).toHaveBeenCalledWith(step.id);
  } finally { act(() => root.unmount()); }
});
