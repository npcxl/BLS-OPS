import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { emptySpec } from "../automation/request";
import { TaskSidebar } from "../TaskSidebar";
import type { ExtremeWorkspace } from "../workspace-history";

function entry(id: string, title: string, serverId: string): ExtremeWorkspace {
  return {
    id,
    serverId,
    server: serverId,
    host: `${serverId}.example`,
    serverKey: serverId,
    sessionId: `ssh-${serverId}`,
    folders: [],
    messages: [],
    draft: "",
    title,
    updatedAt: Date.now(),
  };
}

const entries = [entry("w1", "任务一", "s1"), entry("w2", "任务二", "s2")];

function renderRail(onOpenWorkspacePane = vi.fn(), options: Partial<React.ComponentProps<typeof TaskSidebar>> = {}) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  act(() => {
    root.render(
      <TaskSidebar
        entries={entries}
        currentId="w1"
        currentTitle="任务一"
        busy={false}
        onNew={() => undefined}
        onOpen={() => undefined}
        onRename={() => undefined}
        onDelete={() => undefined}
        outputStyle="auto"
        onOutputStyleChange={() => undefined}
        hasContext={false}
        onOpenWorkspacePane={onOpenWorkspacePane}
        {...options}
      />,
    );
  });
  return { holder, root, onOpenWorkspacePane };
}

describe("超能左栏", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  afterEach(() => {
    localStorage.clear();
    document.body.innerHTML = "";
    // 左栏开合现在记在 store 里：用例之间复位，避免互相影响。
    useExtremeStore.setState({ railCollapsed: false, railByWorkspace: {} });
  });

  it("自动化任务仅有历史记录时，左侧数量仍与全部一致", () => {
    const rail = renderRail(vi.fn(), {
      onOpenAutomations: vi.fn(),
      automationJobs: (["success", "failed", "missed"] as const).map(status => ({
        id: status, spec: emptySpec("w1", "s1", "zh-CN"), status,
        dueAt: 0, revision: 1, result: "", updatedAt: Date.now(),
      })),
    });
    try {
      const menu = Array.from(rail.holder.querySelectorAll("button"))
        .find(button => button.textContent?.startsWith("自动化任务"));
      expect(menu?.textContent).toBe("自动化任务3");
    } finally {
      act(() => rail.root.unmount());
      rail.holder.remove();
    }
  });

  it("自动化与安全只显示任务数量，点击整行进入列表，不再展开子菜单", () => {
    const onOpenSecurity = vi.fn();
    const onOpenAutomations = vi.fn();
    const options: Partial<React.ComponentProps<typeof TaskSidebar>> = {
      onOpenSecurity, onOpenAutomations, securityOpen: true,
      securityWatches: [{ id: "watch", serverId: "s1", path: "/var/log/auth.log", source: "auth",
        enabled: 1, threshold: 20, ai: 0, mail: 0, lastRead: 0, lastEvent: 0, issue: "" }],
      automationJobs: [{ id: "job", spec: { ...emptySpec("w1", "s1", "zh-CN"), title: "日常巡检" },
        status: "scheduled", dueAt: 0, revision: 1, result: "", updatedAt: Date.now() },
        { id: "past", spec: emptySpec("w1", "s1", "zh-CN"), status: "success", dueAt: 0, revision: 1, result: "", updatedAt: Date.now() }],
    };
    localStorage.setItem("bls-ops.extreme-sidebar-security-folded.v1", "0");
    const rail = renderRail(vi.fn(), options);
    try {
      const buttons = Array.from(rail.holder.querySelectorAll("button"));
      const security = buttons.find(b => b.textContent === "安全中心1")!;
      const automation = buttons.find(b => b.textContent === "自动化任务2")!;
      expect(security.getAttribute("aria-current")).toBe("page");
      expect(automation.hasAttribute("aria-expanded")).toBe(false);
      expect(rail.holder.querySelector('[aria-label*="自动化任务"],[aria-label*="安全中心"]')).toBeNull();
      expect(rail.holder.textContent).not.toContain("auth.log");
      expect(rail.holder.textContent).not.toContain("日常巡检");
      act(() => security.click());
      act(() => automation.click());
      expect(onOpenSecurity).toHaveBeenCalledWith(null);
      expect(onOpenAutomations).toHaveBeenCalledWith(null);
    } finally {
      act(() => rail.root.unmount());
      rail.holder.remove();
    }
  });

  it("任务标题独立折叠服务器和会话，工作区仍可访问", () => {
    const { holder, root, onOpenWorkspacePane } = renderRail();
    try {
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).toContain("任务二");
      expect(holder.textContent).toContain("新聊天");

      const heading = holder.querySelector<HTMLButtonElement>('[data-testid="task-group-toggle"]')!;
      expect(heading.textContent).toBe("任务");
      expect(heading.getAttribute("aria-expanded")).toBe("true");
      expect(holder.querySelector('[data-testid="task-pinned-header"]')).toBeNull();
      act(() => heading.click());
      expect(heading.getAttribute("aria-expanded")).toBe("false");
      expect(holder.querySelectorAll('[role="option"]')).toHaveLength(0);
      act(() => heading.click());
      expect(holder.querySelectorAll('[role="option"]')).toHaveLength(2);

      act(() => holder.querySelector<HTMLButtonElement>('[data-testid="rail-pane-files"]')!.click());
      expect(onOpenWorkspacePane).toHaveBeenCalledWith("files");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("同一服务器的重连状态只在分组右侧显示一次，保留对话自己的状态", () => {
    const { holder, root } = renderRail(vi.fn(), {
      entries: [...entries, entry("w3", "任务三", "s1")],
      reconnectServerId: "s1",
      runningIds: new Set(["w1"]),
      attentionById: { w3: "waiting" },
      onNewOnServer: vi.fn(),
    });
    try {
      const status = holder.querySelector('[data-server-status="reconnecting"]');
      const group = status?.closest("button");
      expect(group?.textContent).toBe("s1重连中");
      expect(holder.textContent?.match(/重连中/g)).toHaveLength(1);
      expect(holder.querySelector('[data-task-status="reconnecting"]')).toBeNull();
      expect(holder.querySelector('[data-task-status="running"]')).toBeTruthy();
      expect(holder.querySelector('[data-task-status="waiting"]')).toBeTruthy();
      act(() => group!.click());
      expect(group?.getAttribute("aria-expanded")).toBe("false");
      expect(group?.textContent).toBe("s1重连中");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("按服务器分组并分别记住折叠状态", () => {
    const first = renderRail();
    const group = Array.from(first.holder.querySelectorAll<HTMLButtonElement>("button"))
      .find((button) => button.textContent?.trim() === "s1")!;
    expect(group.getAttribute("aria-expanded")).toBe("true");
    act(() => group.click());
    expect(first.holder.textContent).not.toContain("任务一");
    expect(first.holder.textContent).toContain("任务二");
    act(() => first.root.unmount());
    first.holder.remove();
    const second = renderRail();
    try {
      expect(second.holder.textContent).not.toContain("任务一");
      expect(second.holder.textContent).toContain("任务二");
    } finally {
      act(() => second.root.unmount());
      second.holder.remove();
    }
  });

  it.each([false, true])("旧版折叠偏好不会隐藏会话，悬浮模式 %s", (preview) => {
    localStorage.setItem("bls-ops.extreme-task-group-collapsed.v1", "1");
    useExtremeStore.setState({ railCollapsed: preview });
    const { holder, root } = renderRail(vi.fn(), { preview });
    try {
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).toContain("任务二");
      expect(holder.querySelector('[data-testid="task-group-toggle"]')?.getAttribute("aria-expanded")).toBe("true");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("置顶在任务上方，两个分组独立记住开合状态，悬浮预览同步", () => {
    localStorage.setItem("bls-ops.extreme-pinned-tasks.v1", JSON.stringify(["w2"]));
    const first = renderRail();
    try {
      const headings = first.holder.querySelectorAll<HTMLButtonElement>("aside h2 button");
      expect([...headings].map((el) => el.textContent)).toEqual(["置顶", "任务"]);
      const text = first.holder.textContent!;
      expect(text.indexOf("任务二")).toBeLessThan(text.indexOf("任务", text.indexOf("任务二") + 3));
      act(() => headings[0].click());
      expect(first.holder.textContent).not.toContain("任务二");
      expect(first.holder.textContent).toContain("任务一");
      act(() => headings[1].click());
      expect(first.holder.querySelectorAll('[role="option"]')).toHaveLength(0);
    } finally {
      act(() => first.root.unmount());
      first.holder.remove();
    }
    useExtremeStore.setState({ railCollapsed: true });
    const second = renderRail(vi.fn(), { preview: true });
    try {
      const headings = second.holder.querySelectorAll<HTMLButtonElement>("aside h2 button");
      expect([...headings].map((el) => el.getAttribute("aria-expanded"))).toEqual(["false", "false"]);
      act(() => headings[0].click());
      expect(second.holder.textContent).toContain("任务二");
      expect(second.holder.textContent).not.toContain("任务一");
    } finally {
      act(() => second.root.unmount());
      second.holder.remove();
    }
  });

  it("收起侧栏后不再重复挂载新建和历史入口", () => {
    useExtremeStore.setState({ railCollapsed: true, railByWorkspace: { w1: true } });
    const { holder, root } = renderRail();
    try {
      const aside = holder.querySelector("aside")!;
      expect(aside.getAttribute("data-collapsed")).toBe("true");
      expect(aside.hidden).toBe(true);
      expect(holder.querySelector('[aria-label="新建任务"]')).toBeNull();
      expect(holder.textContent).not.toContain("新聊天");
      expect(holder.querySelector('[aria-label="展开会话列表"]')).toBeNull();
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("收起任务侧栏后仍可打开工作区，管理菜单独立显示", () => {
    const { holder, root } = renderRail();
    try {
      expect(holder.querySelector('[aria-label="收起侧栏"]')).toBeNull();
      act(() => useExtremeStore.getState().setRailCollapsed(true));
      const aside = holder.querySelector("aside")!;
      expect(aside.getAttribute("data-collapsed")).toBe("true");
      expect(aside.querySelector('[data-testid="rail-pane-files"]')).not.toBeNull();
      expect(aside.querySelector('nav[aria-label="管理"]')).toBeNull();
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("重命名支持回车单次提交、Esc 取消不触发失焦保存、无改动不锁死默认标题", () => {
    const onRename = vi.fn();
    const untitled: ExtremeWorkspace = {
      ...entry("w-empty", "", "s1"),
      title: undefined,
    };
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const render = () => {
      act(() => {
        root.render(
          <TaskSidebar
            entries={[untitled, entries[1]]}
            currentId="w-empty"
            currentTitle=""
            busy={false}
            onNew={() => undefined}
            onOpen={() => undefined}
            onRename={onRename}
            onDelete={() => undefined}
            outputStyle="auto"
            onOutputStyleChange={() => undefined}
            hasContext={false}
          />,
        );
      });
    };
    try {
      render();
      // 打开未命名任务的菜单并点击重命名
      const menuButtons = holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]');
      act(() => menuButtons[0].click());
      const renameMenuItem = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("重命名"))!;
      act(() => renameMenuItem.click());

      const input = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
      expect(input).toBeTruthy();
      // 未命名空白任务不预填“新任务”
      expect(input.value).toBe("");

      // 未改内容直接失焦：不应调用 onRename
      act(() => {
        input.dispatchEvent(new FocusEvent("blur", { bubbles: true }));
      });
      expect(onRename).not.toHaveBeenCalled();

      // 再次重命名，输入新名字后按 Esc 取消：绝不能保存
      act(() => holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]')[0].click());
      const renameItem2 = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("重命名"))!;
      act(() => renameItem2.click());
      const input2 = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      act(() => {
        setter.call(input2, "不应保存");
        input2.dispatchEvent(new Event("input", { bubbles: true }));
      });
      act(() => {
        input2.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      });
      expect(onRename).not.toHaveBeenCalled();

      // 再次重命名，输入新名字后按 Enter：只提交一次
      act(() => holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]')[0].click());
      const renameItem3 = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("重命名"))!;
      act(() => renameItem3.click());
      const input3 = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
      act(() => {
        setter.call(input3, "正式名称");
        input3.dispatchEvent(new Event("input", { bubbles: true }));
      });
      act(() => {
        input3.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      });
      expect(onRename).toHaveBeenCalledTimes(1);
      expect(onRename).toHaveBeenCalledWith("w-empty", "正式名称");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("删除运行中任务的拦删提示在任务结束后自动清除", () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const render = (blockedIds: Set<string>) => {
      act(() => {
        root.render(
          <TaskSidebar
            entries={entries}
            currentId="w1"
            currentTitle="任务一"
            busy={false}
            blockedIds={blockedIds}
            onNew={() => undefined}
            onOpen={() => undefined}
            onRename={() => undefined}
            onDelete={() => undefined}
            outputStyle="auto"
            onOutputStyleChange={() => undefined}
            hasContext={false}
          />,
        );
      });
    };
    try {
      render(new Set(["w1"]));
      act(() => holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]')[0].click());
      const deleteItem = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("删除对话"))!;
      act(() => deleteItem.click());
      expect(holder.querySelector('[role="status"]')?.textContent).toContain("先处理它");

      // 任务结束后 blockedIds 清空，提示自动消失
      render(new Set());
      expect(holder.querySelector('[role="status"]')).toBeNull();
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("多任务时不显示侧栏搜索框，保留双击重命名与置顶对话持久化", () => {
    const onRename = vi.fn();
    const manyEntries = [
      entry("w1", "Nginx 反向代理排查", "prod-web"),
      entry("w2", "Redis 内存告警", "prod-cache"),
      entry("w3", "MySQL 慢查询优化", "prod-db"),
      entry("w4", "Docker 磁盘清理", "prod-web"),
      entry("w5", "证书自动续期", "edge-gw"),
      entry("w6", "K8s Pod 重启分析", "prod-k8s"),
    ];
    const holder = document.body.appendChild(document.createElement("div"));
    let root = createRoot(holder);
    const render = () => {
      act(() => {
        root.render(
          <TaskSidebar
            entries={manyEntries}
            currentId="w1"
            currentTitle="Nginx 反向代理排查"
            busy={false}
            onNew={() => undefined}
            onOpen={() => undefined}
            onRename={onRename}
            onDelete={() => undefined}
            outputStyle="auto"
            onOutputStyleChange={() => undefined}
            hasContext={false}
          />,
        );
      });
    };

    try {
      render();

      // 1. 达到原有的 6 条阈值后仍直接显示全部会话。
      expect(holder.querySelector("aside input")).toBeNull();
      expect(holder.querySelectorAll('[role="option"]')).toHaveLength(manyEntries.length);

      // 2. 双击任务行直接进入重命名，回车提交
      const redisOption = Array.from(holder.querySelectorAll<HTMLButtonElement>('[role="option"]'))
        .find((el) => el.textContent?.includes("Redis 内存告警"))!;
      act(() => {
        redisOption.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
      });
      const renameInput = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
      expect(renameInput).toBeTruthy();
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      act(() => {
        setter.call(renameInput, "Redis 主从内存排查");
        renameInput.dispatchEvent(new Event("input", { bubbles: true }));
      });
      act(() => {
        renameInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      });
      expect(onRename).toHaveBeenCalledWith("w2", "Redis 主从内存排查");

      // 3. 置顶对话后出现在顶部「置顶」分组，重挂载后依然保持
      const menuButtons = holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]');
      act(() => menuButtons[2].click());
      const pinMenuItem = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("置顶对话"))!;
      act(() => pinMenuItem.click());
      expect(holder.querySelector('[data-testid="task-pinned-header"] span')?.textContent).toBe("置顶");
      const firstOption = holder.querySelector<HTMLButtonElement>('[role="option"]')!;
      expect(firstOption.getAttribute("data-pinned")).toBe("true");

      act(() => root.unmount());
      root = createRoot(holder);
      render();
      expect(holder.querySelector('[data-testid="task-pinned-header"]')).toBeTruthy();
      expect(holder.querySelector<HTMLButtonElement>('[role="option"]')?.getAttribute("data-pinned")).toBe("true");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it.each([false, true])("固定和悬浮侧栏只保留一个带书写图标的新聊天入口，悬浮模式 %s", (preview) => {
    useExtremeStore.setState({ railCollapsed: preview });
    const onNew = vi.fn();
    const { holder, root } = renderRail(vi.fn(), { preview, onNew, onOpenHistory: vi.fn() });
    try {
      const buttons = [...holder.querySelectorAll("aside button")];
      const create = buttons.filter((btn) => btn.textContent?.trim() === "新聊天");
      expect(create).toHaveLength(1);
      expect(holder.querySelector("aside h1")).toBeNull();
      expect(holder.textContent).not.toContain("任务历史");
      expect(holder.textContent).not.toContain("新建任务");
      expect(create[0].querySelector("svg")).toBeTruthy();
      act(() => create[0].querySelector("svg")!.dispatchEvent(new MouseEvent("click", { bubbles: true })));
      expect(onNew).toHaveBeenCalledTimes(1);
      expect(useExtremeStore.getState().railCollapsed).toBe(preview);
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("保留状态筛选、工作区快捷菜单、历史操作与服务器快捷新建", () => {
    const onOpenHistory = vi.fn();
    const onOpenWorkspacePane = vi.fn();
    const onNewOnServer = vi.fn();
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);

    try {
      act(() => {
        root.render(
          <TaskSidebar
            entries={entries}
            currentId="w1"
            currentTitle="任务一"
            busy={false}
            runningIds={new Set(["w1"])}
            attentionById={{ w2: "waiting" }}
            onNew={() => undefined}
            onOpen={() => undefined}
            onRename={() => undefined}
            onDelete={() => undefined}
            outputStyle="auto"
            onOutputStyleChange={() => undefined}
            hasContext={false}
            onOpenHistory={onOpenHistory}
            onNewOnServer={onNewOnServer}
            onOpenWorkspacePane={onOpenWorkspacePane}
            activePaneTab="logs"
            paneShown
            pendingChanges={3}
            logLive
          />,
        );
      });

      expect(holder.querySelector('[data-testid="rail-history"]')).toBeNull();
      expect(holder.querySelector('[data-testid="task-filter-attention"]')?.textContent).toContain("1");

      // 状态筛选胶囊：切到「运行中」只展示 w1，切回「全部」恢复
      const activeFilter = holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-active"]')!;
      act(() => activeFilter.click());
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).not.toContain("任务二");
      const server = [...holder.querySelectorAll("button")].find((button) => button.textContent === "s1")!;
      act(() => server.click());
      expect(holder.textContent).not.toContain("任务一");
      act(() => holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-all"]')!.click());
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).toContain("任务二");

      // 工作区快捷菜单：高亮当前日志面板、展示变更待确认角标、支持折叠
      const logsShortcut = holder.querySelector<HTMLButtonElement>('[data-testid="rail-pane-logs"]')!;
      expect(logsShortcut.getAttribute("aria-pressed")).toBe("true");
      const changesShortcut = holder.querySelector<HTMLButtonElement>('[data-testid="rail-pane-changes"]')!;
      expect(changesShortcut.textContent).toContain("3");
      act(() => changesShortcut.click());
      expect(onOpenWorkspacePane).toHaveBeenCalledWith("changes");

      const wsToggle = holder.querySelector<HTMLButtonElement>('[data-testid="workspace-menu-toggle"]')!;
      act(() => wsToggle.click());
      expect(wsToggle.getAttribute("aria-expanded")).toBe("false");
      expect(holder.querySelector('[data-testid="rail-pane-logs"]')).toBeNull();

      // 任务上下文菜单包含「在此服务器新建任务」并触发回调
      const menuButtons = holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]');
      act(() => menuButtons[0].click());
      const newOnServerItem = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("在此服务器新建任务"))!;
      expect(newOnServerItem).toBeTruthy();
      act(() => newOnServerItem.click());
      expect(onNewOnServer).toHaveBeenCalledWith("s1");
      act(() => menuButtons[0].click());
      const history = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("查看历史与产物"))!;
      act(() => history.click());
      expect(onOpenHistory).toHaveBeenCalledTimes(1);
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it.each([
    ["active", "运行中", "暂无运行中的任务"],
    ["attention", "待关注", "暂无待关注的任务"],
  ] as const)("%s 归零仍保留筛选和返回入口，恢复后沿用置顶及服务器折叠", (key, label, empty) => {
    localStorage.setItem("bls-ops.extreme-pinned-tasks.v1", JSON.stringify(["w1"]));
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const externalAction = vi.fn();
    const workspaces = [...entries, entry("w3", "任务三", "s3")];
    const other = key === "active" ? "attention" : "active";
    const render = (matches: boolean, otherActive: boolean) => {
      const running = key === "active" ? (matches ? ["w1", "w2"] : []) : (otherActive ? ["w3"] : []);
      const attention = key === "attention" ? (matches ? "w1" : "") : (otherActive ? "w3" : "");
      act(() => root.render(
        <TaskSidebar entries={workspaces} currentId="w3" currentTitle="任务三" busy={false}
          runningIds={new Set(running)} attentionById={attention ? { [attention]: "waiting" } : {}}
          unreadIds={new Set(key === "attention" && matches ? ["w1", "w2"] : [])}
          onNew={externalAction} onOpen={externalAction} onShowChat={externalAction}
          onRename={externalAction} onDelete={externalAction} onOutputStyleChange={externalAction}
          outputStyle="auto" hasContext={false} />,
      ));
    };
    const filter = (name: string) => holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-' + name + '"]');
    const options = () => [...holder.querySelectorAll('[role="option"]')];
    try {
      render(true, true);
      act(() => filter(key)!.click());
      expect(filter(key)?.textContent).toBe(label + "2");
      expect(options()).toHaveLength(2);
      expect(options()[0].getAttribute("data-pinned")).toBe("true");
      expect(options()[1].textContent).toContain("任务二");
      const server = [...holder.querySelectorAll("button")].find(b => b.textContent === "s2")!;
      act(() => server.click());
      expect(options()).toHaveLength(1);

      for (const hasOther of [true, false]) {
        render(false, hasOther);
        expect(filter(key)?.getAttribute("aria-pressed")).toBe("true");
        expect(filter(key)?.textContent).toBe(label + "0");
        expect(Boolean(filter(other))).toBe(hasOther);
        expect(filter("all")?.textContent).toBe("全部3");
        expect(options()).toHaveLength(0);
        expect(holder.querySelector('[role="status"]')?.textContent).toBe(empty);
      }

      render(true, false);
      expect(filter(key)?.getAttribute("aria-pressed")).toBe("true");
      expect(filter(key)?.textContent).toBe(label + "2");
      expect(holder.textContent).not.toContain(empty);
      expect(options()).toHaveLength(1);
      expect(options()[0].textContent).toContain("任务一");
      expect(holder.textContent).toContain("s2");
      render(false, false);
      act(() => filter("all")!.click());
      expect(filter("all")).toBeNull();
      expect(options()).toHaveLength(3);
      expect(options()[2].getAttribute("aria-selected")).toBe("true");

      render(true, false);
      act(() => filter(key)!.click());
      act(() => useExtremeStore.getState().setRailCollapsed(true));
      act(() => useExtremeStore.getState().setRailCollapsed(false));
      expect(filter("all")?.getAttribute("aria-pressed")).toBe("true");
      expect(options()).toHaveLength(3);
      expect(externalAction).not.toHaveBeenCalled();
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("不同服务器任务活跃时间变化时，左侧服务器分组顺序保持稳定不上下跳动", () => {
    const holder = document.body.appendChild(document.createElement("div"));
    const root = createRoot(holder);
    const aliyunOld = { ...entry("w-ali", "查看 docker", "aliyun"), updatedAt: 1000 };
    const jdNew = { ...entry("w-jd", "查看 k8s", "jd-001"), updatedAt: 9000 };
    const unlinked = {
      ...entry("w-none", "历史记录", "unlinked"),
      serverId: null,
      server: "",
      updatedAt: 9999,
    };
    try {
      act(() => {
        root.render(
          <TaskSidebar
            entries={[unlinked, jdNew, aliyunOld]}
            currentId="w-ali"
            currentTitle="查看 docker"
            busy={false}
            onNew={() => undefined}
            onOpen={() => undefined}
            onRename={() => undefined}
            onDelete={() => undefined}
            outputStyle="auto"
            onOutputStyleChange={() => undefined}
            hasContext={false}
          />,
        );
      });
      const text = holder.textContent ?? "";
      expect(text.indexOf("aliyun")).toBeGreaterThan(-1);
      expect(text.indexOf("jd-001")).toBeGreaterThan(text.indexOf("aliyun"));
      expect(text.indexOf("未关联服务器")).toBeGreaterThan(text.indexOf("jd-001"));
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });
});
