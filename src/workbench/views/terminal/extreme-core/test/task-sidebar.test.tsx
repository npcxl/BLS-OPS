import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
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

  it("任务分组收起后保留当前对话和工作区入口", () => {
    const { holder, root, onOpenWorkspacePane } = renderRail();
    try {
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).toContain("任务二");
      expect(holder.textContent).toContain("新建任务");

      const toggle = holder.querySelector<HTMLButtonElement>(
        '[data-testid="task-group-toggle"]',
      )!;
      act(() => toggle.click());
      expect(toggle.getAttribute("aria-expanded")).toBe("false");
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).not.toContain("任务二");
      expect(holder.textContent).toContain("任务列表已收起");

      act(() => holder.querySelector<HTMLButtonElement>('[data-testid="rail-pane-files"]')!.click());
      expect(onOpenWorkspacePane).toHaveBeenCalledWith("files");

      act(() => toggle.click());
      expect(holder.textContent).toContain("任务二");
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

  it("记住任务分组折叠状态，重进左栏仍保持", () => {
    const first = renderRail();
    const toggle = first.holder.querySelector<HTMLButtonElement>(
      '[data-testid="task-group-toggle"]',
    )!;
    act(() => toggle.click());
    act(() => first.root.unmount());
    first.holder.remove();

    const second = renderRail();
    try {
      expect(second.holder.textContent).toContain("任务一");
      expect(second.holder.textContent).not.toContain("任务二");
      expect(
        second.holder
          .querySelector('[data-testid="task-group-toggle"]')!
          .getAttribute("aria-expanded"),
      ).toBe("false");
    } finally {
      act(() => second.root.unmount());
      second.holder.remove();
    }
  });

  it("新建任务时左栏收起，只留图标与新建入口", () => {
    // 新任务的默认收起由创建入口写进 store（这里直接模拟那一次初始化）。
    useExtremeStore.setState({ railCollapsed: true, railByWorkspace: { w1: true } });
    const { holder, root } = renderRail();
    try {
      const aside = holder.querySelector("aside")!;
      expect(aside.getAttribute("data-collapsed")).toBe("true");
      // 收起态仍能新建任务、也能展开回列表。
      expect(holder.querySelector('[aria-label="新建任务"]')).toBeTruthy();
      expect(holder.querySelector('[aria-label="展开会话列表"]')).toBeTruthy();
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });

  it("收起任务侧栏后仍可打开工作区，管理菜单独立显示", () => {
    const { holder, root } = renderRail();
    try {
      const collapse = holder.querySelector<HTMLButtonElement>('[aria-label="收起侧栏"]')!;
      act(() => collapse.click());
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

  it("支持双击重命名、置顶对话持久化与多任务轻量搜索", () => {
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

      // 1. 超过 6 条任务时展示搜索框，可按标题或服务器过滤
      const searchInput = holder.querySelector<HTMLInputElement>('[data-testid="task-sidebar-search"]')!;
      expect(searchInput).toBeTruthy();
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      act(() => {
        setter.call(searchInput, "prod-db");
        searchInput.dispatchEvent(new Event("input", { bubbles: true }));
      });
      expect(holder.textContent).toContain("MySQL 慢查询优化");
      expect(holder.textContent).not.toContain("Redis 内存告警");

      // 按 Escape 清空搜索恢复全部任务
      act(() => {
        searchInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      });
      expect(holder.textContent).toContain("Redis 内存告警");

      // 2. 双击任务行直接进入重命名，回车提交
      const redisOption = Array.from(holder.querySelectorAll<HTMLButtonElement>('[role="option"]'))
        .find((el) => el.textContent?.includes("Redis 内存告警"))!;
      act(() => {
        redisOption.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
      });
      const renameInput = holder.querySelector<HTMLInputElement>('input[aria-label="对话名称"]')!;
      expect(renameInput).toBeTruthy();
      act(() => {
        setter.call(renameInput, "Redis 主从内存排查");
        renameInput.dispatchEvent(new Event("input", { bubbles: true }));
      });
      act(() => {
        renameInput.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      });
      expect(onRename).toHaveBeenCalledWith("w2", "Redis 主从内存排查");

      // 3. 置顶对话后出现在顶部「已置顶」分组，重挂载后依然保持
      const menuButtons = holder.querySelectorAll<HTMLButtonElement>('[aria-label="会话操作"]');
      act(() => menuButtons[2].click());
      const pinMenuItem = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'))
        .find((el) => el.textContent?.includes("置顶对话"))!;
      act(() => pinMenuItem.click());
      expect(holder.querySelector('[data-testid="task-pinned-header"]')).toBeTruthy();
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

  it("提供反重力风格任务历史入口、状态筛选、工作区快捷菜单与服务器快捷新建", () => {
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

      // 顶部「任务历史」入口可见并带待关注角标，点击触发回调
      const historyBtn = holder.querySelector<HTMLButtonElement>('[data-testid="rail-history"]')!;
      expect(historyBtn).toBeTruthy();
      expect(historyBtn.textContent).toContain("任务历史");
      expect(historyBtn.textContent).toContain("1");
      act(() => historyBtn.click());
      expect(onOpenHistory).toHaveBeenCalledTimes(1);

      // 状态筛选胶囊：切到「运行中」只展示 w1，切回「全部」恢复
      const activeFilter = holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-active"]')!;
      act(() => activeFilter.click());
      expect(holder.textContent).toContain("任务一");
      expect(holder.textContent).not.toContain("任务二");
      act(() => holder.querySelector<HTMLButtonElement>('[data-testid="task-filter-all"]')!.click());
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
