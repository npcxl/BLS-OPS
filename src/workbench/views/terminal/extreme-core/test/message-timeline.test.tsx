import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { TurnReceipt } from "../TurnReceipt";
import { MessageList } from "../MessageList";
import type { DeployStep } from "../deploy-plan";
import { finishToolBatch, type MessagePart } from "../message-parts";
import type { TaskCardModel } from "../task-view";
import type { ApprovalEntry } from "../view/types";

function taskOf(steps: DeployStep[]): TaskCardModel {
  return {
    id: "task-1",
    source: "agent",
    kind: "probe",
    title: "server · 检测",
    goal: "检查 nginx",
    status: "running",
    result: "",
    server: "server",
    sessionId: "session-1",
    createdAt: 1,
    updatedAt: 1,
    steps,
    artifacts: [],
  };
}

function stepOf(overrides: Partial<DeployStep> = {}): DeployStep {
  return {
    id: "agent-0",
    kind: "tool",
    title: "检查 Nginx 配置",
    detail: "",
    command: "nginx -t",
    state: "success",
    exitCode: 0,
    stdout: "syntax is ok\n",
    elapsedMs: 1200,
    ...overrides,
  };
}

async function render(
  messages: ExtremeMessage[],
  input: {
    asking?: boolean;
    steps?: DeployStep[];
    approvals?: Record<string, ApprovalEntry>;
    onOpenOutput?: (taskId: string, stepId?: string) => void;
  } = {},
) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const tree = (
    <MessageList
      messages={messages}
      asking={input.asking ?? false}
      tasks={{ "task-1": taskOf(input.steps ?? [stepOf()]) }}
      approvals={input.approvals}
      onOpenOutput={input.onOpenOutput}
    />
  );
  await act(async () => root.render(tree));
  return {
    holder,
    rerender: async (next: typeof tree) => act(async () => root.render(next)),
    cleanup: async () => {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    },
  };
}

it("将每条用户消息与后续回复组织为独立的粘性轮次", async () => {
  const view = await render([
    { id: "u1", role: "user", text: "第一问" },
    { id: "a1", role: "assistant", text: "第一答" },
    { id: "u2", role: "user", text: "第二问" },
    { id: "a2", role: "assistant", text: "第二答" },
  ]);
  try {
    const turns = view.holder.querySelectorAll("[data-chat-turn]");
    expect(turns).toHaveLength(2);
    expect(turns[0].querySelectorAll("[data-message-id]")).toHaveLength(2);
    expect(turns[0].querySelector('[data-message-id="u1"]')).toBeTruthy();
    expect(turns[1].querySelector('[data-message-id="a2"]')).toBeTruthy();
  } finally {
    await view.cleanup();
  }
});

it("回复的模型名与时间靠右，操作按钮保留在左侧，用户消息不受影响", async () => {
  const createdAt = Date.now();
  const view = await render([
    { id: "ask", role: "user", text: "你好", createdAt },
    { id: "reply", role: "assistant", text: "你好！", model: "deepseek-chat", createdAt },
  ]);
  try {
    const meta = view.holder.querySelector('[data-message-id="reply"] .extreme-core-message-meta')!;
    expect(meta.classList.contains("self-stretch")).toBe(true);
    expect(meta.firstElementChild?.classList.contains("extreme-core-actions")).toBe(true);
    expect(meta.lastElementChild?.classList.contains("ms-auto")).toBe(true);
    expect(meta.lastElementChild?.textContent).toContain("DeepSeek-Chat");
    expect(meta.lastElementChild?.textContent).toMatch(/\d{1,2}:\d{2}/);
    expect(view.holder.querySelector('[data-message-id="ask"] .extreme-core-message-meta .ms-auto')).toBeNull();
  } finally {
    await view.cleanup();
  }
});

it("长消息使用完整对话宽度，短消息保留原有宽度", async () => {
  const view = await render([
    { id: "short", role: "user", text: "你好" },
    { id: "long", role: "user", text: "部署内容".repeat(40) },
    { id: "multiline", role: "user", text: "第一行\n第二行\n第三行\n第四行" },
  ]);
  try {
    expect(view.holder.querySelector('#extreme-message-short')?.classList.contains("extreme-core-message-user-wide")).toBe(false);
    expect(view.holder.querySelector('#extreme-message-long')?.classList.contains("extreme-core-message-user-wide")).toBe(true);
    expect(view.holder.querySelector('#extreme-message-multiline')?.classList.contains("extreme-core-message-user-wide")).toBe(true);
  } finally {
    await view.cleanup();
  }
});

it("子代理中途失败但存在证据时，与完全失败分开计数", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const parts: MessagePart[] = [0, 1, 2].map((stepIndex) => ({
    kind: "step", id: "step-" + stepIndex, taskId: "task-1", stepIndex, groupId: "children-0",
  }));
  const view = await render([{ id: "reply", role: "assistant", text: "", taskId: "task-1", parts }], {
    steps: [0, 1, 2].map((i) => stepOf({
      id: "agent-" + i, sourceTool: "child_agent", state: "failed",
      stderr: i === 1 ? "Failed: model" : "Partial result: data",
    })),
  });
  try {
    const group = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(group.textContent).not.toMatch(/项失败|部分结果/);
    await act(async () => group.click());
    expect(group.textContent).toContain("2 项有部分结果");
    expect(group.textContent).toContain("1 项失败");
    expect(group.textContent).not.toContain("3 项失败");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("新任务首条长消息默认折叠，展开保留原文和网页链接，收起后仍可再次展开", async () => {
  const url = "https://example.com/logs";
  const text = ["第一行", "a".repeat(3000), ...Array(12).fill("检查服务器"), url].join("\n");
  const message: ExtremeMessage = { id: "first", role: "user", text };
  const open = vi.fn();
  const view = await render([message]);
  try {
    await view.rerender(<MessageList messages={[message]} asking={false} onOpenWorkspaceTarget={open} />);
    const bubble = view.holder.querySelector("#extreme-message-first")!;
    const body = bubble.querySelector(".extreme-inline-message-text")!;
    const toggle = bubble.querySelector<HTMLButtonElement>(".extreme-inline-message-toggle")!;
    expect(body.getAttribute("data-collapsed")).toBe("true");
    expect(toggle.getAttribute("aria-controls")).toBe(body.id);
    await act(async () => toggle.click());
    expect(body.getAttribute("data-collapsed")).toBe("false");
    expect(body.textContent).toBe(text);
    body.querySelector("a")!.click();
    expect(open).toHaveBeenCalledTimes(1);
    await act(async () => toggle.click());
    expect(body.getAttribute("data-collapsed")).toBe("true");
    expect(body.textContent).toBe(text);
  } finally {
    await view.cleanup();
  }
});

it("首段等待只挂在当前回复，快速正文直接显示，补充排队没有第二个加载器", async () => {
  const messages: ExtremeMessage[] = [
    { id: "user", role: "user", text: "服务正常吗" },
    { id: "live", role: "assistant", taskId: "task-1", text: "" },
    { id: "supplement", role: "assistant", taskId: "task-1", text: "", awaitingReply: true, steerPhase: "waiting" },
  ];
  const view = await render(messages, { asking: true });
  try {
    const loader = () => view.holder.querySelectorAll('[data-testid="extreme-thinking"]');
    expect(view.holder.textContent).toContain("服务正常吗");
    expect(loader()).toHaveLength(0);
    const answered = messages.map((message) => message.id === "live" ? { ...message, text: "服务正常。" } : message);
    await view.rerender(<MessageList messages={answered} asking activeTaskId="task-1" />);
    expect(view.holder.textContent).toContain("服务正常。");
    expect(loader()).toHaveLength(0);
    await view.rerender(<MessageList messages={messages} asking activeTaskId="task-1" />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 230)); });
    expect(loader()).toHaveLength(1);
    expect(loader()[0].closest("[data-message-id]")?.getAttribute("data-message-id")).toBe("live");
    await view.rerender(<MessageList messages={messages} asking activeTaskId="task-1" suppressWait />);
    expect(loader()).toHaveLength(0);
  } finally {
    await view.cleanup();
  }
});

it("renders the AI question card inline after its prose", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const questionPart: MessagePart = {
    kind: "question",
    id: "question-q1",
    taskId: "task-1",
    question: {
      questionId: "q1",
      taskId: "task-1",
      workspaceId: "w",
      serverId: null,
      question: "查哪个环境？",
      kind: "single",
      options: [{ id: "prod", label: "生产" }],
      allowCustom: true,
      deadline: Date.now() + 60_000,
    },
    status: "pending",
    draftSelected: [],
    draftCustom: "",
    draftCustomActive: false,
    answer: null,
    error: null,
  };
  const view = await render([
    {
      id: "m-question",
      role: "assistant",
      text: "需要你确认一下。",
      parts: [
        { kind: "text", id: "text-1", text: "需要你确认一下。" },
        questionPart,
      ],
    },
  ]);
  try {
    expect(view.holder.textContent).toContain("查哪个环境？");
    expect(view.holder.textContent).toContain("生产");
    expect(view.holder.querySelector('[data-testid="question-submit"]')).toBeTruthy();
    await view.rerender(
      <MessageList
        messages={[{ id: "m-question", role: "assistant", text: "", parts: [questionPart] }]}
        asking
        tasks={{ "task-1": taskOf([stepOf()]) }}
      />,
    );
    expect(view.holder.querySelector('[data-testid="question-submit"]')).toBeTruthy();
    expect(view.holder.querySelector('[data-testid="extreme-thinking"]')).toBeNull();
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it.each(["task-1", undefined])("旧记录只在命令片段关联任务时不再追加步骤，提问任务 ID 为 %s", async taskId => {
  const view = await render([
    { id: "ask", role: "user", taskId, text: "检查配置" },
    { id: "reply", role: "assistant", text: "", parts: [
      { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "检查 Nginx 配置" },
    ] },
  ]);
  try {
    await act(async () => view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!.click());
    expect(view.holder.querySelectorAll("[data-step-part]")).toHaveLength(1);
    expect(view.holder.querySelector("[data-turn-receipt]")).toBeNull();
  } finally {
    await view.cleanup();
  }
});

it("renders prose → command → prose in the order they happened", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const view = await render([
    {
      id: "reply",
      role: "assistant",
      taskId: "task-1",
      text: "我先检查 Nginx 配置发现端口没有监听结论是 nginx 没启动",
      parts: [
        { kind: "text", id: "t1", text: "我先检查 Nginx 配置。" },
        { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "检查 Nginx 配置" },
        { kind: "text", id: "t2", text: "发现 80 端口没有监听，结论是 nginx 没启动。" },
      ],
    },
  ]);
  try {
    const text = view.holder.textContent ?? "";
    const first = text.indexOf("我先检查 Nginx 配置");
    const command = text.lastIndexOf("检查 Nginx 配置");
    const after = text.indexOf("发现 80 端口没有监听");
    expect(first).toBeGreaterThanOrEqual(0);
    expect(command).toBeGreaterThan(first);
    expect(after).toBeGreaterThan(command);
    const summary = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(summary.getAttribute("aria-expanded")).toBe("false");
    await act(async () => summary.click());
    const row = view.holder.querySelector("[data-step-part]");
    expect(row?.textContent).toContain("检查 Nginx 配置");
    expect(row?.textContent).toContain("已完成");
    // 常驻的「正在使用工具 · N 次」与重复的「仍在执行」都不再出现。
    expect(text).not.toContain("正在使用工具");
    expect(text).not.toContain("仍在执行");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("执行前说明作为阶段标题显示，内部纠错默认不上屏，详细模式才显示", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const parts: MessagePart[] = [
    { kind: "note", id: "n1", groupId: "g1", text: "我先检查一下 Nginx 是否在运行。" },
    { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, groupId: "g1" },
    { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, internal: true, label: "内部调整：参数不合法" },
  ];
  // 默认（collapsed）：执行前说明作为阶段操作说明显示，平台内部纠错不出现在正文里。
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const view = await render([{ id: "a1", role: "assistant", text: "", parts }]);
  try {
    const text = view.holder.textContent ?? "";
    expect(text).toContain("我先检查一下 Nginx 是否在运行");
    expect(text).not.toContain("内部调整");
    // 真实执行的操作可以从摘要展开。
    await act(async () => view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!.click());
    expect(view.holder.textContent).toContain("检查 Nginx 配置");
  } finally {
    await view.cleanup();
  }

  // 详细模式：需要看模型原话与诊断时再展开。
  useExtremeSettingsStore.setState({ toolDetails: "expanded" });
  const verbose = await render([{ id: "a1", role: "assistant", text: "", parts }]);
  try {
    const text = verbose.holder.textContent ?? "";
    expect(text).toContain("我先检查一下 Nginx 是否在运行");
    expect(text).toContain("查看诊断");
  } finally {
    await verbose.cleanup();
    useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
    await i18n.changeLanguage(language);
  }
});

it("补充后新起的空回复显示「正在处理」，不是空气泡", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const view = await render([
    { id: "u1", role: "user", text: "456" },
    { id: "a1", role: "assistant", text: "", taskId: "task-1", awaitingReply: true },
  ]);
  try {
    // 加载行有 200ms 延迟（避免快回复闪一下），等它出现。
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(view.holder.textContent).toContain("正在处理");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("counts a successful and a blocked operation separately in the group header", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const view = await render([{
    id: "mixed-operations",
    role: "assistant",
    taskId: "task-1",
    text: "",
    parts: [
      { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, groupId: "op-group", label: "查端口" },
      { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, groupId: "op-group", label: "额外检查" },
    ],
  }], {
    steps: [
      stepOf(),
      stepOf({ id: "agent-1", state: "failed", category: "denied", blocked: "read_only" }),
    ],
  });
  try {
    const group = view.holder.querySelector(".extreme-core-step-group-head");
    expect(group?.textContent).toContain("1 项未执行");
    await act(async () => (group as HTMLButtonElement).click());
    expect(group?.textContent).toContain("1 项成功");
    expect(view.holder.textContent).toContain("已完成");
    expect(view.holder.textContent).toContain("未执行");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("shows parallel wall time and keeps child diagnostics behind the individual step", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const view = await render([{
    id: "parallel-investigation",
    role: "assistant",
    taskId: "task-1",
    text: "",
    parts: [
      { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, groupId: "children-0", label: "并行检查" },
      { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, groupId: "children-0", label: "检查磁盘" },
      { kind: "step", id: "s2", taskId: "task-1", stepIndex: 2, groupId: "children-0", label: "检查日志" },
    ],
  }], {
    steps: [
      stepOf({ sourceTool: "parallel_readonly_agents", state: "failed", elapsedMs: 5000, stderr: "internal batch details" }),
      stepOf({ id: "agent-1", sourceTool: "child_agent", elapsedMs: 4000 }),
      stepOf({ id: "agent-2", sourceTool: "child_agent", state: "failed", elapsedMs: 3500, stderr: "internal child details" }),
    ],
  });
  try {
    const group = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(group.textContent).toContain("2 个子任务");
    expect(group.textContent).not.toMatch(/项成功|项失败/);
    expect(group.querySelector(".extreme-core-step-duration")?.textContent).toBe("5 秒");
    await act(async () => group.click());
    expect(group.textContent).toContain("2 个子任务 · 1 项成功 · 1 项失败");
    expect(view.holder.textContent).not.toContain("internal child details");
    const child = view.holder.querySelector<HTMLButtonElement>('[data-step-index="2"] .extreme-core-step-head')!;
    await act(async () => child.click());
    expect(view.holder.textContent).toContain("internal child details");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("整批结束后显示正在整理结果，正文开始后收起提示", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const parts: MessagePart[] = [
    { kind: "text", id: "t1", text: "我先检查 Nginx 配置。" },
    { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "检查 Nginx 配置" },
  ];
  const message: ExtremeMessage = {
    id: "reply",
    role: "assistant",
    taskId: "task-1",
    text: "我先检查 Nginx 配置。",
    parts,
  };
  const view = await render([message], {
    asking: true,
    steps: [stepOf({ state: "running" })],
  });
  try {
    expect(view.holder.textContent).toContain("正在执行 1 条命令");
    expect(view.holder.textContent).not.toContain("正在整理结果");

    // 命令结束、模型还没开始写：只留一行轻量提示。
    await view.rerender(
      <MessageList
        messages={[{ ...message, parts: finishToolBatch(parts, "task-1") }]}
        asking
        tasks={{ "task-1": taskOf([stepOf({ state: "success" })]) }}
      />,
    );
    // 提示延迟 200ms 出现（避免快命令闪一下），等过阈值再断言。
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 240));
    });
    expect(view.holder.textContent).toContain("正在整理结果");
    expect(view.holder.textContent).not.toContain("执行中");

    // 正文一开始长，提示就收起。
    const withProse: ExtremeMessage = {
      ...message,
      text: "我先检查 Nginx 配置。端口没有监听，",
      parts: [
        ...finishToolBatch(parts, "task-1"),
        { kind: "text", id: "t2", text: "端口没有监听，" },
      ],
    };
    await view.rerender(
      <MessageList
        messages={[withProse]}
        asking
        tasks={{ "task-1": taskOf([stepOf({ state: "success" })]) }}
      />,
    );
    expect(view.holder.textContent).not.toContain("正在整理结果");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("keeps the approval on its own step and shows '未执行' after a denial", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const approval: ApprovalEntry = {
    approval: {
      taskId: "task-1",
      callId: "call-1",
      stepIndex: 0,
      tool: "run_shell",
      server: "server",
      risk: "write",
      command: "systemctl restart nginx",
      summary: "重启服务 nginx",
      impact: "停止系统服务",
      cwd: "/root",
    },
    phase: "pending",
    failure: null,
    closed: false,
  };
  const message: ExtremeMessage = {
    id: "reply",
    role: "assistant",
    taskId: "task-1",
    text: "重启之前先确认一下。",
    parts: [
      { kind: "text", id: "t1", text: "重启之前先确认一下。" },
      { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "重启服务 nginx" },
    ],
  };
  const view = await render([message], {
    steps: [stepOf({ state: "waiting", command: "systemctl restart nginx" })],
    approvals: { "task-1:call-1": approval },
  });
  try {
    // 确认入口就在这一步里面，而不是输入框上方。
    const inline = view.holder.querySelector('[data-step-part] [data-testid="agent-approval"]');
    expect(inline).not.toBeNull();
    expect(inline?.textContent).toContain("重启服务 nginx");

    // 拒绝后：原地「未执行」，不显示成执行失败。
    const denied: ExtremeMessage = {
      ...message,
      parts: [
        { kind: "text", id: "t1", text: "重启之前先确认一下。" },
        {
          kind: "step",
          id: "s0",
          taskId: "task-1",
          stepIndex: 0,
          label: "重启服务 nginx",
          denied: true,
        },
      ],
    };
    await view.rerender(
      <MessageList
        messages={[denied]}
        asking={false}
        tasks={{
          "task-1": taskOf([
            stepOf({
              state: "failed",
              command: "systemctl restart nginx",
              stderr: "用户拒绝执行这条命令",
            }),
          ]),
        }}
        approvals={{
          "task-1:call-1": { ...approval, phase: "denied", closed: true },
        }}
      />,
    );
    expect(view.holder.textContent).toContain("未执行");
    expect(view.holder.textContent).not.toContain("用户拒绝执行这条命令");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("摘要收起时仍直接显示等待确认的操作", async () => {
  const approval: ApprovalEntry = {
    approval: { taskId: "task-1", callId: "call-1", stepIndex: 1, tool: "run_shell", server: "server", risk: "write", command: "systemctl restart nginx", summary: "重启服务", impact: "重启", cwd: "/root" },
    phase: "pending", failure: null, closed: false,
  };
  const message: ExtremeMessage = { id: "approval-group", role: "assistant", taskId: "task-1", text: "", parts: [
    { kind: "step", id: "first", taskId: "task-1", stepIndex: 0, label: "检查服务" },
    { kind: "step", id: "second", taskId: "task-1", stepIndex: 1, label: "重启服务" },
  ] };
  const view = await render([message], { asking: true, steps: [stepOf({ id: "agent-0" }), stepOf({ id: "agent-1", state: "waiting" })], approvals: { "task-1:call-1": approval } });
  try {
    const heading = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    // 默认收起单行，但不隐藏等待用户确认的审批卡。
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    expect(view.holder.querySelector('[data-step-part="first"]')).toBeNull();
    expect(view.holder.querySelector('[data-step-part="second"] [data-testid="agent-approval"]')).not.toBeNull();
    // 手动展开可看前序步骤，再点一次收起仍保留审批卡。
    await act(async () => heading.click());
    expect(heading.getAttribute("aria-expanded")).toBe("true");
    expect(view.holder.querySelector('[data-step-part="first"]')).not.toBeNull();
    await act(async () => heading.click());
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    expect(view.holder.querySelector('[data-step-part="first"]')).toBeNull();
    expect(view.holder.querySelector('[data-step-part="second"] [data-testid="agent-approval"]')).not.toBeNull();
  } finally { await view.cleanup(); }
});

it("技能跟随对应的小步骤，收起阶段时不挤占标题和计时", async () => {
  const language = i18n.language;
  const previous = useExtremeSettingsStore.getState().toolDetails;
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const steps = ["files", "nginx", "database", "files"].map((skillId, index) =>
    stepOf({ id: "agent-" + index, skillId, sourceTool: skillId === "files" ? "read_file" : "run_shell" }),
  );
  const parts: MessagePart[] = steps.map((_, stepIndex) => ({
    kind: "step", taskId: "task-1", id: "step-" + stepIndex, stepIndex,
  }));
  const view = await render([{
    id: "summary", role: "assistant", taskId: "task-1", text: "", parts: finishToolBatch(parts, "task-1"),
  }], { asking: true, steps });
  try {
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 240)); });
    const head = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(head.getAttribute("aria-expanded")).toBe("false");
    expect(head.textContent).toContain("执行了 2 条命令 · 读取文件 2 次");
    expect(head.title).toContain("检查 Nginx 配置");
    expect(head.textContent).not.toContain("项成功");
    expect(head.textContent).not.toContain("正在整理结果");
    expect(head.parentElement?.nextElementSibling?.textContent).toBe("正在整理结果");
    expect(head.querySelector('[data-testid="step-skill"]')).toBeNull();
    expect(view.holder.querySelector("[data-step-part]")).toBeNull();
    await act(async () => head.click());
    expect(head.textContent).toContain("4 项成功");
    expect(view.holder.querySelectorAll("[data-step-part]")).toHaveLength(4);
    const names = view.holder.querySelectorAll('[data-step-part] [data-testid="step-skill"]');
    expect(Array.from(names, (node) => node.textContent)).toEqual(["远程文件", "Nginx / 站点排查", "数据库排查", "远程文件"]);
    expect(view.holder.querySelector(".extreme-core-step-code")).toBeNull();
    await act(async () => head.click());
    expect(view.holder.querySelector('[data-testid="step-skill"]')).toBeNull();
  } finally {
    await view.cleanup();
    useExtremeSettingsStore.setState({ toolDetails: previous });
    await i18n.changeLanguage(language);
  }
});

it("同一阶段的相邻批次在原行交接，保留累计结果，不预估总次数", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const parts: MessagePart[] = [
    { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "查看容器" },
    { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, label: "检查服务" },
  ];
  const message: ExtremeMessage = { id: "live-multi", role: "assistant", taskId: "task-1", text: "", parts };
  const steps = [stepOf({ id: "agent-0", state: "success", title: "查看容器" }), stepOf({ id: "agent-1", state: "running", title: "检查服务" })];
  const view = await render([message], { asking: true, steps });
  try {
    const head = () => view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    // 没有计划和说明时用操作名称概括阶段，后续命令不抢占标题。
    expect(head().getAttribute("aria-expanded")).toBe("false");
    expect(head().textContent).toContain("检查服务");
    expect(head().textContent).not.toMatch(/\d+\/\d+/);
    expect(head().textContent).not.toContain("项成功");
    expect(view.holder.querySelector('[data-step-part="s0"]')).toBeNull();
    const finishedSteps = [steps[0], { ...steps[1], state: "success" as const }];
    await view.rerender(<MessageList messages={[message]} asking tasks={{ "task-1": taskOf(finishedSteps) }} />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 230)); });
    expect(head().getAttribute("aria-expanded")).toBe("false");
    expect(view.holder.textContent).not.toContain("正在整理结果");

    expect(head().querySelector('[data-testid="extreme-turn-wait"]')).toBeNull();
    expect(view.holder.querySelector('[data-testid="extreme-turn-wait"]')?.textContent).toBe("正在处理…");
    const closedParts = finishToolBatch(parts, "task-1");
    expect(finishToolBatch(closedParts, "task-1")).toBe(closedParts);
    await view.rerender(<MessageList messages={[{ ...message, parts: closedParts }]} asking tasks={{ "task-1": taskOf(finishedSteps) }} />);
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 230)); });
    expect(head().getAttribute("aria-expanded")).toBe("false");
    expect(head().textContent).toContain("查看容器 · 检查服务");
    expect(head().textContent).not.toContain("项成功");
    expect(view.holder.textContent).toContain("正在整理结果");

    // 工具批次只影响等待状态，连续执行时原行复用，按真实结果统计。
    const resumed = { ...message, parts: [...closedParts, {
      kind: "step" as const, id: "s2", taskId: "task-1", stepIndex: 2, label: "检查端口",
    }] };
    const runningNext = [...finishedSteps, stepOf({ id: "agent-2", state: "running", title: "检查端口" })];
    await view.rerender(<MessageList messages={[resumed]} asking tasks={{ "task-1": taskOf(runningNext) }} />);
    const batches = view.holder.querySelectorAll(".extreme-core-step-group-head");
    expect(batches).toHaveLength(1);
    expect(batches[0].textContent).not.toContain("项成功");
    expect(batches[0].textContent).not.toContain("检查端口");
    expect(batches[0].textContent).not.toMatch(/\d+\/\d+/);
    expect(batches[0].matches(".thought-line[data-working]")).toBe(true);
    expect(batches[0].querySelector(".thought-line__text")?.textContent).toBe("查看容器 · 检查服务");
    expect(batches[0].textContent).not.toContain("2 项操作");
    expect(view.holder.textContent).not.toContain("正在整理结果");

    // 中间夹着正文说明时，前后仍按时间线自然分成两组，均保持单行默认收起。
    const next: ExtremeMessage = { ...message, parts: [...closedParts,
      { kind: "text", id: "intermediate", text: "接下来检查端口。" },
      { kind: "step", id: "s2", taskId: "task-1", stepIndex: 2, label: "检查端口" },
    ] };
    await view.rerender(<MessageList messages={[next]} asking tasks={{ "task-1": taskOf([
      steps[0], { ...steps[1], state: "success" }, stepOf({ id: "agent-2", state: "running", title: "检查端口" }),
    ]) }} />);
    expect(view.holder.querySelectorAll(".extreme-core-step-group-head")).toHaveLength(2);
    const text = view.holder.textContent ?? "";
    expect(text.indexOf("接下来检查端口。")).toBeLessThan(text.lastIndexOf("检查端口"));
    expect(view.holder.querySelector('[data-step-part="s1"]')).toBeNull();
    await view.rerender(<MessageList messages={[next]} asking={false} tasks={{ "task-1": { ...taskOf([
      steps[0], { ...steps[1], state: "success" }, stepOf({ id: "agent-2", state: "success", title: "检查端口" }),
    ]), status: "done" } }} />);
    expect(head().getAttribute("aria-expanded")).toBe("false");
    await act(async () => head().click());
    expect(view.holder.querySelector('[data-step-part="s0"]')).not.toBeNull();
    expect(view.holder.querySelector('[data-step-part="s1"]')).not.toBeNull();
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("连续命令沿用操作说明和同一行，短间隔不闪回统计，展开保留原命令", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const note = "核对发布目录和站点配置";
  const command = "ls -la /opt/app/dist/*.html";
  const step = stepOf({ title: command, command, sourceTool: "run_shell", state: "running", risk: "read" });
  const parts: MessagePart[] = [
    { kind: "note", id: "n", groupId: "g", text: note },
    { kind: "step", id: "s", groupId: "g", stepIndex: 0, taskId: "task-1" },
  ];
  const message: ExtremeMessage = { id: "m", taskId: "task-1", role: "assistant", text: "", parts };
  const view = await render([message], { asking: true, steps: [step] });
  try {
    const heading = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    const purpose = heading.querySelector(".thought-line__text");
    expect(purpose?.textContent).toBe(note);
    expect(heading.textContent).not.toContain("列出目录内容");
    expect(heading.textContent).not.toContain("/opt");
    const caption = heading.querySelector(".extreme-step-caption");
    const completed = { ...step, state: "success" as const };
    const closed = finishToolBatch(parts, "task-1");
    await view.rerender(<MessageList asking messages={[{ ...message, parts: closed }]}
      tasks={{ "task-1": taskOf([completed]) }} />);
    expect(heading.querySelector(".extreme-step-caption")).toBe(caption);
    expect(heading.textContent).not.toContain("已完成");
    expect(heading.closest(".extreme-core-turn")?.hasAttribute("data-reserve-stage")).toBe(true);
    const find = "find /opt/app -type f";
    const next = { ...step, id: "agent-1", command: find, title: find };
    const resumed: MessagePart[] = [...closed, { kind: "step", id: "s2", stepIndex: 1, taskId: "task-1", groupId: "g" }];
    await view.rerender(<MessageList asking messages={[{ ...message, parts: resumed }]}
      tasks={{ "task-1": taskOf([completed, next]) }} />);
    expect(heading.querySelector(".thought-line__text")).toBe(purpose);
    expect(view.holder.querySelector(".extreme-core-step-group-head")).toBe(heading);
    expect(heading.querySelector(".extreme-step-caption")).toBe(caption);
    expect(heading.textContent).not.toContain("按条件查找文件");
    await act(async () => heading.click());
    expect(heading.textContent).toContain("1 项成功");
    expect(view.holder.textContent).toContain("列出目录内容");
    expect(view.holder.textContent).toContain("按条件查找文件");
    expect(view.holder.textContent).not.toContain(command);
    const buttons = view.holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-head");
    await act(async () => buttons[0].click());
    expect(view.holder.textContent).toContain(command);
    expect(view.holder.textContent).not.toContain(find);
    await act(async () => buttons[1].click());
    expect(view.holder.textContent).toContain(find);
    expect(view.holder.textContent?.split(note)).toHaveLength(2);
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("同一计划阶段跨批次合并后，仍能按原步骤定位右侧输出", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const openOutput = vi.fn();
  const first: MessagePart = { kind: "step", id: "a", taskId: "task-1", stepIndex: 0, planStepId: "config" };
  const second: MessagePart = { kind: "step", id: "b", taskId: "task-1", stepIndex: 1, planStepId: "config" };
  const plan: MessagePart = { kind: "plan", id: "plan", taskId: "task-1", plan: {
    understanding: "检查", summary: "配置核对", prerequisites: [], revision: 1, createdAt: 1, updatedAt: 1,
    steps: [{ id: "config", title: "确认生效配置", action: "检查配置", verify: "配置生效", state: "running" }],
  } };
  const steps = [stepOf(), stepOf({ id: "agent-1", title: "读取配置", cwd: "/srv/app", state: "running" })];
  const message: ExtremeMessage = { id: "stage", role: "assistant", taskId: "task-1", text: "", parts: [plan, ...finishToolBatch([first], "task-1"), second] };
  const view = await render([message], { asking: true, steps, onOpenOutput: openOutput });
  try {
    expect(view.holder.querySelectorAll("[data-step-group]")).toHaveLength(1);
    const heading = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(heading.getAttribute("data-step-indices")).toBe("0 1");
    expect(heading.textContent).toContain("确认生效配置");
    expect(heading.querySelector(".extreme-core-step-group-title")?.textContent).toBe("确认生效配置");
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    await act(async () => heading.click());
    expect(heading.getAttribute("aria-expanded")).toBe("true");
    await act(async () => heading.click());
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    await view.rerender(<MessageList
      messages={[{ ...message, parts: finishToolBatch(message.parts!, "task-1") }]}
      asking={false}
      tasks={{ "task-1": { ...taskOf([steps[0], { ...steps[1], state: "success" }]), status: "done" } }}
      onOpenOutput={openOutput}
    />);
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    await act(async () => heading.click());
    const row = view.holder.querySelector<HTMLElement>('[data-step-part="b"]')!;
    await act(async () => row.querySelector<HTMLButtonElement>(".extreme-core-step-head")!.click());
    expect(row.textContent).toContain("/srv/app");
    const output = Array.from(row.querySelectorAll("button")).find((button) => button.textContent?.includes("在右侧终端查看"));
    await act(async () => output!.click());
    expect(openOutput).toHaveBeenCalledWith("task-1", "agent-1");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("长任务结束和最终答复到达时保留手动打开的阶段和命令，失败仍显示", async () => {
  const steps = Array.from({ length: 4 }, (_, n) => stepOf({ id: "agent-" + n }));
  const parts: MessagePart[] = steps.map((s, stepIndex) => ({
    kind: "step", id: "s-" + stepIndex, taskId: "task-1", stepIndex, label: s.title,
  }));
  parts.push({ kind: "text", id: "answer", text: "检查完成" });
  const message: ExtremeMessage = { id: "long", role: "assistant", taskId: "task-1", text: "检查完成", parts };
  const view = await render([{ ...message, parts: parts.slice(0, -1) }], { steps, asking: true });
  try {
    const head = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    await act(async () => head.click());
    const row = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-head")!;
    await act(async () => row.click());
    const task = { ...taskOf(steps), status: "done" as const, updatedAt: 12000 };
    await view.rerender(<MessageList messages={[message]} asking={false} tasks={{ "task-1": task }} />);
    expect(view.holder.querySelector(".extreme-core-step-group-head")).toBe(head);
    expect(view.holder.querySelector(".extreme-core-step-head")).toBe(row);
    expect(row.getAttribute("aria-expanded")).toBe("true");
    expect(view.holder.textContent).toContain("检查完成");
    await act(async () => head.click());
    expect(view.holder.textContent).not.toContain("syntax is ok");
    await act(async () => head.click());
    expect(view.holder.textContent).toContain("syntax is ok");
    await view.rerender(<MessageList messages={[message]} asking={false} tasks={{
      "task-1": { ...task, steps: [{ ...steps[0], state: "failed" }, ...steps.slice(1)] },
    }} />);
    expect(head.textContent).toContain(i18n.t("{{count}} 项失败", { count: 1 }));
  } finally {
    await view.cleanup();
  }
});

it("子代理默认显示进度，展开查看各子任务并定位右栏", async () => {
  const open = vi.fn();
  const steps = ["磁盘", "内存"].map((title, i) => stepOf({
    title, id: "agent-" + i, state: "running", sourceTool: "child_agent", groupId: "children",
    childRun: { id: "run-" + i, goal: title, dependsOn: [], model: "m", revision: 0, unapplied: false, activity: [] },
  }));
  const parts: MessagePart[] = steps.map((s, stepIndex) => ({
    kind: "step", id: "s-" + stepIndex, taskId: "task-1", stepIndex, label: s.title, groupId: "children",
  }));
  const view = await render([{ id: "children", role: "assistant", taskId: "task-1", text: "", parts }],
    { asking: true, steps, onOpenOutput: open });
  try {
    expect(view.holder.querySelector(".extreme-core-step-group ul")).toBeNull();
    await act(async () => view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!.click());
    const buttons = view.holder.querySelectorAll<HTMLButtonElement>(".extreme-core-step-group ul button");
    expect(buttons).toHaveLength(2);
    expect(view.holder.querySelector(".extreme-core-step-summary-meta")?.textContent).toContain("0/2");
    buttons[1].click();
    expect(open).toHaveBeenCalledWith("task-1", "agent-1");
  } finally {
    await view.cleanup();
  }
});

it("多子任务按 1→2→3 追踪当前步骤，快速切换时直接反馈真实进度", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const parts: MessagePart[] = [
    { kind: "step", id: "c0", taskId: "task-1", stepIndex: 0, groupId: "children-1", label: "Docker 容器状态与重启记录" },
    { kind: "step", id: "c1", taskId: "task-1", stepIndex: 1, groupId: "children-1", label: "systemd 服务与失败单元" },
    { kind: "step", id: "c2", taskId: "task-1", stepIndex: 2, groupId: "children-1", label: "5xx 错误日志排查" },
  ];
  const message: ExtremeMessage = { id: "multi-child", role: "assistant", taskId: "task-1", text: "", parts };
  const initialSteps = [
    stepOf({ id: "agent-0", sourceTool: "child_agent", state: "running", title: "Docker 容器状态与重启记录" }),
    stepOf({ id: "agent-1", sourceTool: "child_agent", state: "running", title: "systemd 服务与失败单元" }),
    stepOf({ id: "agent-2", sourceTool: "child_agent", state: "pending", title: "5xx 错误日志排查" }),
  ];
  const view = await render([message], { asking: true, steps: initialSteps });
  try {
    const head = () => view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    // 子任务总数已知，进度只计算已结束的子任务。
    expect(head().getAttribute("aria-expanded")).toBe("false");
    expect(head().textContent).toContain("2 个子任务执行中");
    expect(head().textContent).toContain("0/3");

    // 两个子任务很快失败，收起时只更新已结束数量。
    const step2Steps = [
      { ...initialSteps[0], state: "failed" as const },
      { ...initialSteps[1], state: "failed" as const },
      { ...initialSteps[2], state: "pending" as const },
    ];
    await view.rerender(<MessageList messages={[message]} asking tasks={{ "task-1": taskOf(step2Steps) }} />);
    expect(head().textContent).not.toContain("Docker 容器状态与重启记录");
    expect(head().textContent).not.toContain("项失败");
    expect(head().querySelector(".extreme-core-step-summary-meta")?.classList.contains("sr-only")).toBe(false);
    expect(head().textContent).toContain("2/3");
    expect(head().textContent).not.toContain("待执行");

    // 全部结束后平稳落到子任务总览摘要。
    const doneSteps = [
      { ...initialSteps[0], state: "failed" as const },
      { ...initialSteps[1], state: "failed" as const },
      { ...initialSteps[2], state: "success" as const },
    ];
    await view.rerender(
      <MessageList
        messages={[{ ...message, parts: finishToolBatch(parts, "task-1") }]}
        asking={false}
        tasks={{ "task-1": { ...taskOf(doneSteps), status: "done" } }}
      />,
    );
    expect(head().textContent).toContain("3 个子任务");
    expect(head().textContent).not.toMatch(/项失败|项成功/);
    await act(async () => head().click());
    expect(head().textContent).toContain("2 项失败");
    expect(head().textContent).toContain("1 项成功");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("正在输出长正文且后续无新任务步骤时，不再显示「正在整理结果 / 正在处理」，即使 tool-batch-end 迟到也不闪回", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const baseParts: MessagePart[] = [
    { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: "查看容器" },
    { kind: "text", id: "t-final", text: "以下是本次巡检的详细结论与配置清单：" },
  ];
  // 模拟 tool_batch_finished 晚于正文首块到达：边界应插在 step 紧后，不能顶到正文末尾触发「正在整理结果」。
  const partsWithLateBatchEnd = finishToolBatch(baseParts, "task-1");
  expect(partsWithLateBatchEnd.map((p) => p.kind)).toEqual(["step", "tool-batch-end", "text"]);

  const view = await render(
    [{ id: "long-text-turn", role: "assistant", taskId: "task-1", text: "", parts: partsWithLateBatchEnd }],
    { asking: true, steps: [stepOf({ id: "agent-0", state: "success", title: "查看容器" })] },
  );
  try {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(view.holder.textContent).not.toContain("正在整理结果");
    expect(view.holder.textContent).not.toContain("正在处理");
    expect(view.holder.textContent).not.toContain("正在准备执行");

    // 即使计划里仍有未标记 done 的步骤，正在流式输出正文期间也不应持续挂「正在处理…」导致画面抖动。
    const withPlan: MessagePart[] = [
      {
        kind: "plan",
        id: "plan-1",
        taskId: "task-1",
        plan: {
          understanding: "巡检",
          summary: "服务检查",
          prerequisites: [],
          revision: 1,
          createdAt: 1,
          updatedAt: 1,
          steps: [{ id: "p1", title: "汇总结论", action: "输出报告", verify: "完整", state: "pending" }],
        },
      },
      ...partsWithLateBatchEnd,
    ];
    await view.rerender(
      <MessageList
        messages={[{ id: "long-text-turn", role: "assistant", taskId: "task-1", text: "", parts: withPlan }]}
        asking
        tasks={{ "task-1": taskOf([stepOf({ id: "agent-0", state: "success", title: "查看容器" })]) }}
      />,
    );
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(view.holder.textContent).not.toContain("正在整理结果");
    expect(view.holder.textContent).not.toContain("正在处理");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("成功写入的产物标明来源，预览打开原文件，过期记录不宣称写入", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const view = await render([]);
  const artifact = { name: "bls-ops.conf", path: "/etc/nginx/conf.d/bls-ops.conf" };
  const onPreview = vi.fn();
  const files = (stale: boolean) => {
    const step = stepOf({ sourceTool: "write_file", remotePath: artifact.path, stale });
    return <TurnReceipt hideSteps task={{ ...taskOf([step]), artifacts: [artifact] }} onPreview={onPreview} />;
  };
  try {
    await view.rerender(files(false));
    expect(view.holder.textContent).not.toContain("本次写入");
    await act(async () => view.holder.querySelector<HTMLButtonElement>("[data-turn-receipt] button")!.click());
    expect(view.holder.textContent).toContain("本次写入");
    const preview = view.holder.querySelector<HTMLButtonElement>('[aria-label^="预览文件"]')!;
    expect(preview.textContent).toContain("预览");
    expect(preview.title).toBe(artifact.path);
    await act(async () => preview.click());
    expect(onPreview).toHaveBeenCalledWith(artifact, "session-1");
    await view.rerender(files(true));
    expect(view.holder.textContent).toContain("相关文件");
    expect(view.holder.textContent).not.toContain("本次写入");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("命令影响未确定时展示 AI 用途，保留原文和风险，终端动效随执行结束", async () => {
  const language = i18n.language;
  const previous = useExtremeSettingsStore.getState().toolDetails;
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const command = "certbot renew --dry-run --cert-name example.org 2>&1 | tail -30";
  const title = "无法判断这条命令会做什么：" + command;
  const detail = "写入 · 执行中 · 这一步要做：演练证书续期（预期：验证通过）；影响无法判断：请核对原文";
  const step = stepOf({ sourceTool: "run_shell", title, command, detail, risk: "write", state: "running" });
  const message: ExtremeMessage = { id: "cert", role: "assistant", taskId: "task-1", text: "",
    parts: [{ kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, label: title }] };
  const view = await render([message], { asking: true, steps: [step] });
  try {
    const head = view.holder.querySelector<HTMLButtonElement>(".extreme-core-step-group-head")!;
    expect(head.textContent).toContain("演练证书续期");
    expect(head.textContent).not.toContain("影响待核实");
    expect(head.textContent).not.toContain("预期");
    await act(async () => head.click());
    const row = view.holder.querySelector<HTMLElement>('[data-step-part="s0"]')!;
    expect(row.textContent).toContain("演练证书续期");
    expect(row.querySelector('[data-testid="step-skill"] .extreme-busy-terminal .terminal-chevron')).toBeTruthy();
    const toggle = row.querySelector<HTMLButtonElement>('button[aria-expanded="false"]');
    if (toggle) await act(async () => toggle.click());
    expect(row.textContent).toContain(command);
    expect(row.textContent).not.toContain("无法判断");
    expect(row.textContent).toContain("影响范围需人工核对");
    expect(row.textContent).toContain("预期结果为验证通过");
    const ended = { ...taskOf([{ ...step, state: "success" as const, detail: "写入" }]), status: "done" as const };
    await view.rerender(<MessageList messages={[message]} asking={false} tasks={{ "task-1": ended }} />);
    expect(view.holder.querySelector(".extreme-busy-terminal, .extreme-text-sweep")).toBeNull();
    expect(view.holder.textContent).toContain(command);
    expect(view.holder.textContent).not.toContain(title);
  } finally {
    await view.cleanup();
    useExtremeSettingsStore.setState({ toolDetails: previous });
    await i18n.changeLanguage(language);
  }
});
