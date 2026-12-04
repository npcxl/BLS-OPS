import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { MessageList } from "../MessageList";
import type { DeployStep } from "../deploy-plan";
import type { MessagePart } from "../message-parts";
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

it("原消息滚过顶部时显示摘要状态，回到原位置时恢复", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  let callback: IntersectionObserverCallback | undefined;
  class Observer {
    constructor(next: IntersectionObserverCallback) { callback = next; }
    observe() {}
    disconnect() {}
  }
  vi.stubGlobal("IntersectionObserver", Observer);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    await act(async () => root.render(
      <div className="extreme-core-chat">
        <MessageList messages={[{ id: "u1", role: "user", text: "第一行\n第二行\n第三行\n第四行" }]} asking={false} tasks={{}} />
      </div>,
    ));
    const preview = holder.querySelector<HTMLElement>(".extreme-core-turn-preview")!;
    expect(preview.dataset.past).toBe("false");
    await act(async () => callback?.([{ isIntersecting: true, boundingClientRect: { top: 10, bottom: 80 }, rootBounds: { top: 28 } } as IntersectionObserverEntry], {} as IntersectionObserver));
    expect(preview.dataset.past).toBe("false");
    await act(async () => callback?.([{ isIntersecting: false, boundingClientRect: { top: -50, bottom: 20 }, rootBounds: { top: 28 } } as IntersectionObserverEntry], {} as IntersectionObserver));
    expect(preview.dataset.past).toBe("true");
    await act(async () => callback?.([{ isIntersecting: true, boundingClientRect: { top: 10, bottom: 80 }, rootBounds: { top: 28 } } as IntersectionObserverEntry], {} as IntersectionObserver));
    expect(preview.dataset.past).toBe("false");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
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
    const command = text.indexOf("检查 Nginx 配置");
    const after = text.indexOf("发现 80 端口没有监听");
    expect(first).toBeGreaterThanOrEqual(0);
    expect(command).toBeGreaterThan(first);
    expect(after).toBeGreaterThan(command);
    // 折叠行：操作名 + 状态 + 耗时；命令与输出在展开里。
    const row = view.holder.querySelector("[data-step-part]");
    expect(row?.textContent).toContain("检查 Nginx 配置");
    expect(row?.textContent).toContain("已完成");
    expect(row?.textContent).toContain("1 秒");
    expect(row?.textContent).not.toContain("nginx -t");
    // 常驻的「正在使用工具 · N 次」与重复的「仍在执行」都不再出现。
    expect(text).not.toContain("正在使用工具");
    expect(text).not.toContain("仍在执行");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("执行前说明与内部纠错默认不上屏，详细模式才显示", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const parts: MessagePart[] = [
    { kind: "note", id: "n1", groupId: "g1", text: "我先检查一下 Nginx 是否在运行。" },
    { kind: "step", id: "s0", taskId: "task-1", stepIndex: 0, groupId: "g1" },
    { kind: "step", id: "s1", taskId: "task-1", stepIndex: 1, internal: true, label: "内部调整：参数不合法" },
  ];
  // 默认（collapsed）：模型自己的说明与平台内部纠错都不出现在正文里。
  useExtremeSettingsStore.setState({ toolDetails: "collapsed" });
  const view = await render([{ id: "a1", role: "assistant", text: "", parts }]);
  try {
    const text = view.holder.textContent ?? "";
    expect(text).not.toContain("我先检查一下 Nginx 是否在运行");
    expect(text).not.toContain("内部调整");
    // 真实执行的那一步照常显示。
    expect(text).toContain("检查 Nginx 配置");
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
    expect(group?.textContent).toContain("2 个操作 · 1 个完成 · 1 个未执行");
    expect(group?.querySelector(".extreme-core-step-icon .text-success")).toBeNull();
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
    expect(group.textContent).toContain("2 个子任务 · 1 个失败 · 1 个完成");
    expect(group.querySelector(".extreme-core-step-duration")?.textContent).toBe("5 秒");
    await act(async () => group.click());
    expect(view.holder.textContent).not.toContain("internal child details");
    const child = view.holder.querySelector<HTMLButtonElement>('[data-step-index="2"] .extreme-core-step-head')!;
    await act(async () => child.click());
    expect(view.holder.textContent).toContain("internal child details");
  } finally {
    await view.cleanup();
    await i18n.changeLanguage(language);
  }
});

it("shows one stage hint: running row, then '整理结果', hidden once prose starts", async () => {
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
    expect(view.holder.textContent).toContain("运行中");
    expect(view.holder.textContent).not.toContain("正在整理结果");

    // 命令结束、模型还没开始写：只留一行轻量提示。
    await view.rerender(
      <MessageList
        messages={[message]}
        asking
        tasks={{ "task-1": taskOf([stepOf({ state: "success" })]) }}
      />,
    );
    // 提示延迟 200ms 出现（避免快命令闪一下），等过阈值再断言。
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 240));
    });
    expect(view.holder.textContent).toContain("正在整理结果");
    expect(view.holder.textContent).not.toContain("运行中");

    // 正文一开始长，提示就收起。
    const withProse: ExtremeMessage = {
      ...message,
      text: "我先检查 Nginx 配置。端口没有监听，",
      parts: [
        ...parts,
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
