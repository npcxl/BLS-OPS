import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ContextUsage, TokenUsage } from "@/api/types/agent";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import type { TaskCardModel } from "../task-view";
import type { DeployStep } from "../deploy-plan";
import { summarizeUsage, Usage } from "../view/TaskModelUsage";

const counts = { requests: 1, inputTokens: 20, outputTokens: 0 };
const recorded = { ...counts, byModel: [{ ...counts, model: "worker", estimated: false }] };
const context = (cumulative: TokenUsage): ContextUsage => ({
  budget: 32000, used: 101, cumulative, toolCalls: 0, goal: "",
  report: { beforeTokens: 101, afterTokens: 101, droppedUnits: 0, slimmed: 0, folded: 0 },
  breakdown: { history: 101, system: 0, tools: 0 },
});
const step: DeployStep = {
  id: "step", kind: "tool", title: "child", state: "success", command: "", detail: "",
  childRun: { id: "sub", model: "worker", goal: "", dependsOn: [], revision: 1, unapplied: false, activity: [] },
  childUsage: recorded,
};
const task: TaskCardModel = {
  id: "main", kind: "probe", title: "test", workspaceId: "A", goal: "test",
  status: "done", result: "", server: "demo", sessionId: "demo", createdAt: 1, updatedAt: 2,
  steps: [step, { ...step, id: "repeat" }], artifacts: [],
};
const original = useExtremeStore.getState().taskUsage;
function renderUsage(node: ReactNode) {
  const holder = document.createElement("div");
  const root = createRoot(holder);
  act(() => root.render(node));
  const text = holder.textContent;
  act(() => root.unmount());
  return text;
}
beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
});
afterEach(() => {
  vi.unstubAllGlobals();
  useExtremeStore.setState({ taskUsage: original });
  localStorage.removeItem("bls-ops.prices.v1.worker");
});

it("按任务及子运行去重，续跑切换模型分别归属，排除无关会话", () => {
  const { sums, models } = summarizeUsage({
    own: [task],
    messages: ["a", "b"].map(id => ({ id, role: "assistant", text: "", model: "old", taskId: "main" })),
  }, {
    main: context({ requests: 2, inputTokens: 40, outputTokens: 7, byModel: [
      { ...counts, model: "old", estimated: true },
      { ...counts, model: "new", outputTokens: 7, estimated: false },
    ] }),
    unrelated: context(recorded),
  });
  expect(sums.reported).toEqual({ requests: 2, inputTokens: 40, outputTokens: 7 });
  expect(sums.estimated).toEqual(counts);
  expect(models.map(([name]) => name)).toEqual(["new", "worker", "old"]);
});

it("旧记录只显示本地估算，未返回的数字和费用不补零", () => {
  useExtremeStore.setState({ taskUsage: { main: context(counts) } });
  const html = renderUsage(<Usage tools={{ own: [{ ...task, steps: [] }], messages: [] }} />);
  expect(html).toContain("本地估算");
  expect(html).toContain("—");
  expect(html).not.toContain("估算费用");
});

it("费用只使用接口用量和用户单价，空会话不读取其他任务", () => {
  useExtremeStore.setState({ taskUsage: { main: context(counts) } });
  localStorage.setItem("bls-ops.prices.v1.worker", JSON.stringify(["2", "1"]));
  const html = renderUsage(<Usage tools={{ own: [task], messages: [] }} />);
  expect(html).toContain("0.000040");
  expect(renderUsage(<Usage tools={{ own: [], messages: [] }} />)).toContain("暂无用量记录");
});
