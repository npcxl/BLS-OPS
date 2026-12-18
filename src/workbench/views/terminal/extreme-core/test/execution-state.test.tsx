import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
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
