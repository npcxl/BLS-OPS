import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentPlan } from "@/api/types/agent";
import {
  DEFAULT_EXTREME_SETTINGS,
  useExtremeSettingsStore,
} from "@/stores/extreme-settings-store";
import { queuedSend, type QueuedSend } from "../send-queue";
import { ComposerDockTray, resetComposerDockMemory } from "../ComposerDockTray";

function samplePlan(doneFirst = true): { taskId: string; plan: AgentPlan } {
  return {
    taskId: "task-plan-1",
    plan: {
      understanding: "统一 UI 风格",
      summary: "分批统一",
      prerequisites: [],
      revision: 1,
      createdAt: 1,
      updatedAt: 2,
      steps: [
        {
          id: "s1",
          title: "收口设计 Token 与全局工具类",
          action: "整理 CSS 变量",
          verify: "构建通过",
          state: doneFirst ? "done" : "running",
        },
        {
          id: "s2",
          title: "统一基础 UI 组件",
          action: "更新 Button / Select / Input",
          verify: "单测通过",
          state: doneFirst ? "running" : "pending",
        },
        {
          id: "s3",
          title: "第一批：窗口壳层与任务栏",
          action: "调整侧栏",
          verify: "视觉一致",
          state: "pending",
        },
      ],
    },
  };
}

function makeQueueItem(id: string, text: string): QueuedSend {
  return queuedSend({
    id,
    workspaceId: "ws-1",
    text,
    attachments: [],
    selection: { providerId: "p1", model: "m", effort: "auto", contextBudget: null },
    context: "session",
    output: "auto",
    picked: [],
  });
}

describe("ComposerDockTray（Antigravity 输入框停靠托盘）", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    resetComposerDockMemory();
    useExtremeSettingsStore.setState({ ...DEFAULT_EXTREME_SETTINGS });
    document.body.innerHTML = "";
  });

  it("展示任务列表与变更文件胶囊，点击步骤可定位，手动收起后更新不重新弹开", async () => {
    useExtremeSettingsStore.setState({ planCard: "expand" });
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const onFocusStep = vi.fn();
    const onOpenChangesPane = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const props = {
      planCard: samplePlan(true),
      planOperations: [
        { id: "a", kind: "tool", state: "success", sourceTool: "run_shell", title: "inspect", detail: "", planStepId: "s1" },
        { id: "b", kind: "tool", state: "running", sourceTool: "run_shell", title: "inspect", detail: "", planStepId: "s2" },
        { id: "g", kind: "tool", state: "running", sourceTool: "parallel_readonly_agents", title: "parallel", detail: "", planStepId: "s2" },
        { id: "c", kind: "tool", state: "running", sourceTool: "child_agent", title: "child", detail: "" },
      ] as const,
      planTaskStatus: "running" as const,
      onFocusStep,
      queueItems: [] as QueuedSend[],
      running: true,
      onMoveUp: vi.fn(),
      onEdit: vi.fn(),
      onDrop: vi.fn(),
      onRetry: vi.fn(),
      changedFilesCount: 2,
      onOpenChangesPane,
    };

    try {
      await act(async () => {
        root.render(<ComposerDockTray {...props} />);
      });

      const planTab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!;
      expect(planTab.textContent).toContain("计划步骤");
      expect(planTab.textContent).toContain("1/3");
      expect(planTab.textContent).toContain("2 次调用");
      expect(planTab.textContent).toContain("1 个子任务");
      expect(planTab.getAttribute("aria-expanded")).toBe("true");
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();

      // 点击步骤定位
      const stepBtn = Array.from(holder.querySelectorAll("button")).find((btn) =>
        btn.textContent?.includes("统一基础 UI 组件"),
      )!;
      await act(async () => stepBtn.click());
      expect(onFocusStep).toHaveBeenCalledWith("task-plan-1", "s2");

      // 点击变更文件胶囊
      const changesTab = holder.querySelector<HTMLButtonElement>(
        '[data-testid="dock-tab-changes"]',
      )!;
      expect(changesTab.textContent).toContain("变更文件");
      expect(changesTab.textContent).toContain("2");
      await act(async () => changesTab.click());
      expect(onOpenChangesPane).toHaveBeenCalledTimes(1);

      // 点击任务列表胶囊收起，步骤推进时保持收起不抢焦点
      await act(async () => planTab.click());
      expect(planTab.getAttribute("aria-expanded")).toBe("false");
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeNull();

      // The same dock stays mounted when switching conversations.
      await act(async () => {
        root.render(<ComposerDockTray {...props} workspaceId="b" planCard={{ ...samplePlan(), taskId: "plan-b" }} />);
      });
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      await act(async () => {
        root.render(<ComposerDockTray {...props} workspaceId="a" planCard={samplePlan(false)} />);
      });
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeNull();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("旧部署使用同一托盘，点击展开不执行，确认入口只在待确认时出现", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const onConfirm = vi.fn();
    const props = {
      planCard: null, queueItems: [], onMoveUp: vi.fn(), onEdit: vi.fn(), onDrop: vi.fn(), onRetry: vi.fn(),
      deployment: {
        taskId: "legacy", executing: false, onConfirm,
        steps: [{ id: "a", kind: "verify" as const, title: "验证站点", state: "pending" as const, detail: "" }],
      },
    };
    try {
      await act(async () => root.render(<ComposerDockTray {...props} />));
      const tab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!;
      expect(tab.getAttribute("aria-expanded")).toBe("false");
      expect(tab.textContent).toContain("待确认");
      await act(async () => tab.click());
      expect(onConfirm).not.toHaveBeenCalled();
      const confirm = Array.from(holder.querySelectorAll("button")).find(b => b.textContent === "确认执行部署");
      await act(async () => confirm!.click());
      expect(onConfirm).toHaveBeenCalledTimes(1);
      await act(async () => root.render(
        <ComposerDockTray {...props} deployment={{ ...props.deployment, executing: true }} />,
      ));
      expect(holder.textContent).not.toContain("确认执行部署");
      expect(holder.querySelectorAll('[data-testid="dock-plan-body"]')).toHaveLength(1);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("按主计划展示进度，替代步骤下可定位失败记录且不增加分母", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const onFocusStep = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const card = samplePlan(true);
    const [one, two, three] = card.plan.steps;
    card.plan.steps = [
      { ...one, phase: "准备" },
      { ...two, phase: "实施", state: "failed", superseded: true },
      { ...two, phase: "实施", id: "alternative", fallbackFor: two.id, title: "改用备用方案" },
      { ...three, phase: "实施" },
    ];
    try {
      await act(async () => root.render(<ComposerDockTray planCard={card} planTaskStatus="running"
        queueItems={[]} onMoveUp={vi.fn()} onEdit={vi.fn()} onDrop={vi.fn()} onRetry={vi.fn()} onFocusStep={onFocusStep} />));
      const tab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!;
      expect(tab.textContent).toContain("主计划1/2");
      expect(tab.textContent).toContain("3 个子步骤");
      expect(tab.getAttribute("aria-expanded")).toBe("false");
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeNull();
      await act(async () => tab.click());
      const phase = holder.querySelector('[data-plan-phase="实施"]')!;
      expect(phase.textContent).toContain("改用备用方案");
      expect(phase.textContent).toContain("0/2");
      expect(phase.querySelector("details")?.open).toBe(false);
      await act(async () => phase.querySelector<HTMLButtonElement>("details button")!.click());
      expect(onFocusStep).toHaveBeenCalledWith(card.taskId, two.id);
      await act(async () => phase.querySelector("button")!.click());
      expect(phase.textContent).not.toContain("备用方案");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("详细模式按任务状态自动开合，并持久保留手动选择", async () => {
    useExtremeSettingsStore.setState({ toolDetails: "expanded", planCard: "expand" });
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    let root = createRoot(holder);
    const props = {
      planCard: samplePlan(), queueItems: [] as QueuedSend[],
      onMoveUp: vi.fn(), onEdit: vi.fn(), onDrop: vi.fn(), onRetry: vi.fn(),
    };
    try {
      await act(async () => root.render(<ComposerDockTray {...props} planTaskStatus="running" />));
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      await act(async () => root.render(<ComposerDockTray {...props} planTaskStatus="done" />));
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeNull();
      await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!.click());
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      await act(async () => root.unmount());
      root = createRoot(holder);
      await act(async () => root.render(<ComposerDockTray {...props} planTaskStatus="done" />));
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      await act(async () => root.render(<ComposerDockTray {...props} planTaskStatus="running" />));
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("队列消息优先级高于任务列表：发送队列消息时自动切到并展开队列 Tab，支持手动切换与清空回退", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const onSteerNow = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const base = {
      planCard: samplePlan(true),
      planTaskStatus: "running" as const,
      onFocusStep: vi.fn(),
      running: true,
      waitingLabel: "统一 UI 组件",
      onMoveUp: vi.fn(),
      onEdit: vi.fn(),
      onDrop: vi.fn(),
      onRetry: vi.fn(),
      onSteerNow,
    };

    try {
      // 初始只有任务列表，手动收起它
      useExtremeSettingsStore.setState({ planCard: "expand" });
      await act(async () => {
        root.render(<ComposerDockTray {...base} queueItems={[]} />);
      });
      const planTab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!;
      expect(planTab.getAttribute("aria-expanded")).toBe("true");
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      await act(async () => planTab.click());
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeNull();

      // 用户发送第一条队列消息：自动切到队列消息 Tab 并展开
      const q1 = makeQueueItem("q1", "顺便检查 Nginx 监听端口");
      await act(async () => {
        root.render(<ComposerDockTray {...base} queueItems={[q1]} />);
      });
      const tray = holder.querySelector<HTMLElement>('[data-testid="composer-dock-tray"]')!;
      expect(tray.getAttribute("data-active-tab")).toBe("queue");
      expect(holder.querySelector('[data-testid="send-queue-panel"]')).toBeTruthy();
      expect(holder.textContent).toContain("顺便检查 Nginx 监听端口");
      expect(holder.querySelector('[data-testid="dock-tab-queue"]')?.textContent).toContain("1");

      // 用户可以点击「任务列表」Tab 手动切回看进度
      await act(async () => {
        holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!.click();
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");
      expect(holder.querySelector('[data-testid="dock-plan-body"]')).toBeTruthy();
      expect(holder.querySelector('[data-testid="send-queue-panel"]')).toBeNull();

      // 再发送第二条队列消息：再次优先切回「队列消息」并展开
      const q2 = makeQueueItem("q2", "再查一下证书有效期");
      await act(async () => {
        root.render(<ComposerDockTray {...base} queueItems={[q1, q2]} />);
      });
      expect(tray.getAttribute("data-active-tab")).toBe("queue");
      expect(holder.querySelector('[data-testid="send-queue-panel"]')).toBeTruthy();
      expect(holder.querySelector('[data-testid="dock-tab-queue"]')?.textContent).toContain("2");

      // 点击队列项「立即补充」正常工作
      const steerBtn = holder.querySelector<HTMLButtonElement>(
        'button[aria-label="立即补充给当前任务"]',
      )!;
      await act(async () => steerBtn.click());
      expect(onSteerNow).toHaveBeenCalledWith(q1);

      const file = makeQueueItem("file", "检查附件");
      file.attachments.push({ id: "a", name: "log.txt", size: 32 });
      const picked = makeQueueItem("picked", "检查选定材料");
      picked.picked.push({ kind: "path", id: "/app", label: "app", detail: "/app" });
      await act(async () => root.render(<ComposerDockTray {...base} queueItems={[file, picked]} />));
      expect(holder.querySelector('button[aria-label="立即补充给当前任务"]')).toBeNull();
      expect(holder.querySelector('[data-queue-id="file"] [aria-label="有附件，将在本轮完成后发送"]')?.textContent).toBe("结束后发送");
      expect(holder.querySelector('[data-queue-id="picked"] [aria-label="含引用材料，将在本轮完成后发送"]')?.textContent).toBe("结束后发送");

      // 队列全部派发清空后：队列 Tab 消失，自动回退到任务列表 Tab
      await act(async () => {
        root.render(<ComposerDockTray {...base} queueItems={[]} />);
      });
      expect(holder.querySelector('[data-testid="dock-tab-queue"]')).toBeNull();
      expect(tray.getAttribute("data-active-tab")).toBe("plan");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("变更文件支持托盘内联展开预览与点击直达 Diff，队列消息支持行内原地编辑", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const onSelectChangedFile = vi.fn();
    const onOpenChangesPane = vi.fn();
    const onInlineEdit = vi.fn();
    const q1 = makeQueueItem("q-inline", "检查 nginx 配置");
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);

    try {
      await act(async () => {
        root.render(
          <ComposerDockTray
            planCard={samplePlan(true)}
            planTaskStatus="running"
            queueItems={[q1]}
            running
            onMoveUp={vi.fn()}
            onEdit={vi.fn()}
            onInlineEdit={onInlineEdit}
            onDrop={vi.fn()}
            onRetry={vi.fn()}
            changedFiles={[
              {
                id: "chg-1",
                taskId: "task-plan-1",
                path: "/etc/nginx/conf.d/app.conf",
                additions: 12,
                deletions: 3,
                status: "proposed",
              },
              {
                id: "chg-2",
                taskId: "task-plan-1",
                path: "/etc/systemd/system/app.service",
                additions: 4,
                deletions: 0,
                created: true,
              },
            ]}
            onSelectChangedFile={onSelectChangedFile}
            onOpenChangesPane={onOpenChangesPane}
          />,
        );
      });

      // 队列消息点击编辑进入行内输入框，回车直接原地保存
      const editBtn = holder.querySelector<HTMLButtonElement>('button[aria-label="编辑"], button[aria-label="Edit"]')!;
      await act(async () => editBtn.click());
      const inlineInput = holder.querySelector<HTMLTextAreaElement>(
        '[data-testid="queue-inline-input-q-inline"]',
      )!;
      expect(inlineInput).toBeTruthy();
      expect(inlineInput.value).toBe("检查 nginx 配置");
      await act(async () => {
        inlineInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", shiftKey: true, bubbles: true }));
      });
      expect(onInlineEdit).not.toHaveBeenCalled();

      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
      await act(async () => {
        setter.call(inlineInput, "检查 nginx 配置并校验语法");
        inlineInput.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await act(async () => {
        inlineInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      });
      expect(onInlineEdit).toHaveBeenCalledWith("q-inline", "检查 nginx 配置并校验语法");
      expect(holder.querySelector('[data-testid="queue-inline-input-q-inline"]')).toBeNull();

      // 点击「变更文件」胶囊在托盘内展开文件列表
      const changesTab = holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-changes"]')!;
      await act(async () => changesTab.click());
      expect(changesTab.getAttribute("aria-expanded")).toBe("true");
      const changesBody = holder.querySelector('[data-testid="dock-changes-body"]')!;
      expect(changesBody).toBeTruthy();
      expect(changesBody.textContent).toContain("app.conf");
      expect(changesBody.textContent).toContain("+12");
      expect(changesBody.textContent).toContain("-3");
      expect(changesBody.textContent).toContain("待确认");

      // 点击具体文件直达右侧 Diff 对应项
      const firstFile = holder.querySelector<HTMLButtonElement>('[data-testid="dock-change-item-chg-1"]')!;
      await act(async () => firstFile.click());
      expect(onSelectChangedFile).toHaveBeenCalledWith("task-plan-1", "chg-1");

      // 点击「打开全部 Diff」打开右侧变更面板
      const openAllBtn = holder.querySelector<HTMLButtonElement>('[data-testid="dock-changes-open-all"]')!;
      await act(async () => openAllBtn.click());
      expect(onOpenChangesPane).toHaveBeenCalledTimes(1);
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("任务列表只展示纯步骤，前置与结束说明收纳在右侧「说明」浮层中", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const planWithNotes = samplePlan(true);
    planWithNotes.plan.prerequisites = [
      "/opt/bls-ops/dist 为当前线上产物，不会被删除",
      "保留项为最新备份 dist.bak-20261202-1105",
    ];
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);

    try {
      await act(async () => {
        root.render(
          <ComposerDockTray
            planCard={planWithNotes}
            planTaskStatus="done"
            queueItems={[]}
            onMoveUp={vi.fn()}
            onEdit={vi.fn()}
            onDrop={vi.fn()}
            onRetry={vi.fn()}
          />,
        );
      });

      // 展开任务列表：列表正文里只有步骤，不再堆砌说明文字
      await act(async () => {
        holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!.click();
      });
      const planBody = holder.querySelector('[data-testid="dock-plan-body"]')!;
      expect(planBody.textContent).toContain("统一基础 UI 组件");
      expect(planBody.textContent).not.toContain("不会被删除");
      expect(planBody.textContent).not.toContain("状态待核对");

      // 点击底部右侧「说明」胶囊弹出清晰分条浮层，按 Esc 收起
      const trigger = holder.querySelector<HTMLButtonElement>('[data-testid="dock-plan-notes-trigger"]')!;
      expect(trigger).toBeTruthy();
      expect(trigger.textContent).toContain("说明");
      expect(trigger.textContent).toContain("3");
      await act(async () => trigger.click());

      const popover = holder.querySelector('[data-testid="dock-plan-notes-popover"]')!;
      expect(popover).toBeTruthy();
      expect(popover.textContent).toContain("任务已结束，部分步骤状态待核对");
      expect(popover.textContent).toContain("/opt/bls-ops/dist 为当前线上产物，不会被删除");
      expect(popover.textContent).toContain("保留项为最新备份 dist.bak-20261202-1105");

      await act(async () => {
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      });
      expect(holder.querySelector('[data-testid="dock-plan-notes-popover"]')).toBeNull();
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });

  it("用户选定页签后，后台入队、新计划和切对话只更新计数与数据，不抢切页签；仅当前页签不可用或前台主动入队时切换", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const q1 = makeQueueItem("q-bg-1", "队列项一");
    const q2 = makeQueueItem("q-bg-2", "后台新增队列项二");
    const planA = samplePlan(true);
    const planB = { ...samplePlan(false), taskId: "task-plan-2" };

    const baseProps = {
      workspaceId: "ws-a",
      foregroundEnqueueNonce: 0,
      planCard: planA,
      planTaskStatus: "running" as const,
      queueItems: [q1],
      running: true,
      onMoveUp: vi.fn(),
      onEdit: vi.fn(),
      onDrop: vi.fn(),
      onRetry: vi.fn(),
    };

    try {
      await act(async () => {
        root.render(<ComposerDockTray {...baseProps} />);
      });
      const tray = holder.querySelector<HTMLElement>('[data-testid="composer-dock-tray"]')!;
      // 用户主动选择「任务列表」页签
      await act(async () => {
        holder.querySelector<HTMLButtonElement>('[data-testid="dock-tab-plan"]')!.click();
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");

      // 1) 后台入队（queueItems 增长，但 foregroundEnqueueNonce 未递增）：保留「任务列表」页签，仅更新队列计数
      await act(async () => {
        root.render(<ComposerDockTray {...baseProps} queueItems={[q1, q2]} />);
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");
      expect(holder.querySelector('[data-testid="dock-tab-queue"]')?.textContent).toContain("2");

      // 2) 新计划到达（planTaskId 变化）：仍保留用户选定的「任务列表」页签
      await act(async () => {
        root.render(<ComposerDockTray {...baseProps} planCard={planB} queueItems={[q1, q2]} />);
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");

      // 3) 切换对话到 ws-b（ws-b 也有计划和队列）：不抢切到队列，保留「任务列表」
      await act(async () => {
        root.render(
          <ComposerDockTray
            {...baseProps}
            workspaceId="ws-b"
            planCard={planA}
            queueItems={[q1]}
          />,
        );
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");

      // 4) 切回 ws-a 后前台主动入队（foregroundEnqueueNonce 递增）：按产品承诺切到队列并展开
      await act(async () => {
        root.render(
          <ComposerDockTray
            {...baseProps}
            workspaceId="ws-a"
            foregroundEnqueueNonce={1}
            planCard={planB}
            queueItems={[q1, q2]}
          />,
        );
      });
      expect(tray.getAttribute("data-active-tab")).toBe("queue");
      expect(holder.querySelector('[data-testid="send-queue-panel"]')).toBeTruthy();

      // 5) 切到没有队列的 ws-c：当前队列页签不可用，自动回退到可用计划页签
      await act(async () => {
        root.render(
          <ComposerDockTray
            {...baseProps}
            workspaceId="ws-c"
            foregroundEnqueueNonce={1}
            planCard={planA}
            queueItems={[]}
          />,
        );
      });
      expect(tray.getAttribute("data-active-tab")).toBe("plan");
    } finally {
      await act(async () => root.unmount());
      holder.remove();
    }
  });
});
