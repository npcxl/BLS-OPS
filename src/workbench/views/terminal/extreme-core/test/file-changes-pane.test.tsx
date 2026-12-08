import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { FileChangeDetail, FileChangeSummary } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import { FileChangesPane } from "../FileChangesPane";

/**
 * 右栏「文件变更」的渲染约束：
 * * 正文来自**后端返回的 hunk**（不是前端猜的）；
 * * 只显示当前对话的记录；
 * * 没有 Diff 的操作如实标成"未采集"，不画假的增删。
 */
const list = vi.fn();
const detail = vi.fn();
/** 本轮净变化：默认「没有可用数据」，让老用例继续走逐条历史。 */
const net = vi.fn();

vi.mock("@/api/ops-api", () => ({
  opsApi: {
    aiAgentFileChanges: (...args: unknown[]) => list(...args),
    aiAgentFileChangesNet: (...args: unknown[]) => net(...args),
    aiAgentFileChangeDetail: (...args: unknown[]) => detail(...args),
  },
}));

function change(patch: Partial<FileChangeSummary> = {}): FileChangeSummary {
  return {
    id: "c1",
    taskId: "task-1",
    callId: "call-0-0",
    stepIndex: 0,
    workspaceId: "w1",
    server: "prod",
    serverId: "s1",
    path: "/etc/nginx/conf.d/ops.conf",
    tool: "write_file",
    status: "written",
    stage: "actual",
    created: false,
    binary: false,
    tooLarge: false,
    additions: 2,
    deletions: 1,
    diffReady: true,
    backupPath: "/etc/nginx/conf.d/ops.conf.bls-bak.1",
    backupVerified: true,
    canOpen: true,
    uncollected: false,
    note: null,
    createdAt: 1,
    updatedAt: 2,
    ...patch,
  };
}

function detailOf(summary: FileChangeSummary): FileChangeDetail {
  return {
    summary,
    before: { exists: true, path: summary.path, sha: "a", size: 4, binary: false, tooLarge: false },
    after: { exists: true, path: summary.path, sha: "b", size: 8, binary: false, tooLarge: false },
    diff: {
      additions: 2,
      deletions: 1,
      unchanged: 10,
      tooLarge: false,
      hunks: [
        {
          oldStart: 1,
          oldLines: 2,
          newStart: 1,
          newLines: 3,
          lines: [
            { kind: "context", text: "server {", oldNo: 1, newNo: 1 },
            { kind: "del", text: "    listen 80;", oldNo: 2, newNo: null },
            { kind: "add", text: "    listen 8080;", oldNo: null, newNo: 2 },
            { kind: "add", text: "    server_name ops.local;", oldNo: null, newNo: 3 },
          ],
        },
      ],
      note: null,
    },
    beforeText: "server {\n    listen 80;\n}\n",
    afterText: "server {\n    listen 8080;\n    server_name ops.local;\n}\n",
    limits: [],
    redacted: false,
  };
}

async function renderPane(node: React.ReactElement) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await act(async () => root.render(node));
  // 摘要与正文都是异步加载：多让几轮微任务，等 setState 落地。
  for (let index = 0; index < 6; index += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
  return {
    holder,
    cleanup: async () => {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    },
  };
}

beforeEach(() => {
  list.mockReset();
  detail.mockReset();
  net.mockReset();
  // 默认：内存里没有本轮记录（重启后看历史），面板回落逐条记录。
  net.mockResolvedValue({ available: false, rows: [], unchanged: 0 });
  useExtremeStore.setState({ fileChanges: {}, changeViews: {}, tasks: {} });
  // happy-dom 没有实现滚动：点文件时不能因此抛错。
  Element.prototype.scrollIntoView = vi.fn();
});

afterEach(() => {
  useExtremeStore.setState({ fileChanges: {}, changeViews: {}, tasks: {} });
});

it("renders the unified diff returned by the backend", async () => {
  const summary = change();
  useExtremeStore.setState({ fileChanges: { [summary.id]: summary } });
  list.mockResolvedValue([summary]);
  detail.mockResolvedValue(detailOf(summary));

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("/etc/nginx/conf.d/ops.conf");
    expect(text).toContain("listen 8080");
    expect(text).toContain("+2");
    expect(text).toContain("-1");
    // 回读之后的记录标「实际变更」（不是模型的说法）。
    expect(text).toContain("实际变更");
    // 两个列的行号：删除行只有旧行号，新增行只有新行号。
    const del = holder.querySelector("[data-kind='del']");
    expect(del?.textContent).toContain("listen 80");
    expect(del?.textContent).not.toContain("listen 8080");
    const add = holder.querySelector("[data-kind='add']");
    expect(add?.textContent).toContain("listen 8080");
    // 已验证的备份显示"已备份"，未验证的只能是"计划备份"。
    expect(text).toContain("已备份");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("uses the compact codex-style diff layout", async () => {
  const summary = change();
  useExtremeStore.setState({ fileChanges: { [summary.id]: summary } });
  list.mockResolvedValue([summary]);
  detail.mockResolvedValue(detailOf(summary));

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    // 顶栏：轮次胶囊带增删总数，切换入口收在胶囊里（不再叠一排标签）。
    const chip = holder.querySelector("[aria-haspopup='menu']");
    expect(chip?.textContent).toContain("+2");
    expect(chip?.textContent).toContain("-1");
    expect(holder.querySelector(".extreme-core-pane-tabs")).toBeNull();

    // 文件头吸顶；正文只有旧 / 新两列行号与代码（无 + / - 字符列、无 @@ 行）。
    const header = holder.querySelector("section > div");
    expect(header?.className).toContain("sticky");
    const rows = holder.querySelectorAll(".extreme-core-diff-row");
    expect(rows.length).toBe(4);
    expect(rows[0]?.children.length).toBe(3);
    expect(holder.textContent).not.toContain("@@");

    // 未修改的长段折叠成一条可展开的带。
    expect(holder.querySelector(".extreme-core-diff-gap")?.getAttribute("aria-expanded")).toBe(
      "false",
    );
    expect(holder.textContent).toContain("行未修改");

    // 文件树的筛选框就在树面板里，不是在正文上方。
    const aside = holder.querySelector("aside");
    expect(aside?.querySelector("input[aria-label='按路径筛选文件']")).toBeTruthy();
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("never shows files from another conversation", async () => {
  const mine = change({ id: "mine", workspaceId: "w1", path: "/etc/a.conf" });
  const other = change({ id: "other", workspaceId: "w2", path: "/etc/b.conf" });
  useExtremeStore.setState({ fileChanges: { mine, other } });
  list.mockResolvedValue([mine]);
  detail.mockResolvedValue(detailOf(mine));

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("/etc/a.conf");
    expect(text).not.toContain("/etc/b.conf");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("marks shell writes as uncollected instead of drawing a fake diff", async () => {
  const shell = change({
    id: "shell",
    path: "",
    tool: "run_shell",
    status: "uncollected",
    stage: "none",
    additions: 0,
    deletions: 0,
    diffReady: false,
    canOpen: false,
    uncollected: true,
    note: "普通 shell 命令……该操作未采集文件差异",
  });
  useExtremeStore.setState({ fileChanges: { shell } });
  list.mockResolvedValue([shell]);

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("未采集差异");
    // shell 记录不画假 Diff；原因就写在行内 note 里，不再重复一句空态。
    expect(text).toContain("该操作未采集文件差异");
    expect(detail).not.toHaveBeenCalled();
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("offers a pending view and jumps to a file from the tree", async () => {
  const pending = change({
    id: "p1",
    status: "proposed",
    stage: "proposed",
    canOpen: false,
    backupVerified: false,
  });
  const other = change({ id: "p2", path: "/var/www/app/index.html" });
  useExtremeStore.setState({ fileChanges: { p1: pending, p2: other } });
  list.mockResolvedValue([pending, other]);
  detail.mockImplementation((id: string) => Promise.resolve(detailOf(id === "p1" ? pending : other)));

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      focus={{ taskId: "task-1", changeId: "p2", nonce: 1 }}
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    // 从聊天点进来：定位到指定文件（文件树里该项被选中）。
    const selected = holder.querySelector("[data-selected='true']");
    expect(selected?.textContent).toContain("index.html");

    // 顶栏胶囊是"待确认 / 历史运行"的切换入口（和上一轮 Diff 一起收在这里）。
    const chip = holder.querySelector("[aria-haspopup='menu']") as HTMLElement | null;
    expect(chip).toBeTruthy();
    await act(async () => {
      chip!.click();
    });
    const pendingItem = [...holder.querySelectorAll("[role='menuitemradio']")].find((node) =>
      (node.textContent ?? "").includes("待确认的变更"),
    ) as HTMLElement | undefined;
    expect(pendingItem).toBeTruthy();
    await act(async () => {
      pendingItem!.click();
    });

    const text = holder.textContent ?? "";
    expect(text).toContain("待确认的变更");
    expect(text).toContain("拟修改");
    // 切到待确认：只剩还没放行的那份，已写入的不再混进来。
    expect(text).toContain("ops.conf");
    expect(text).not.toContain("index.html");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/** 列表接口失败：显示「加载失败」+ 原因 + 重试，不能吞成"暂无变更"。 */
it("shows the list failure with a retry instead of an empty panel", async () => {
  list.mockRejectedValueOnce(new Error("连接已断开"));
  list.mockResolvedValue([]);

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("加载失败");
    expect(text).toContain("连接已断开");
    expect(text).not.toContain("暂无变更");

    const retry = [...holder.querySelectorAll("button")].find((node) =>
      (node.textContent ?? "").includes("重试"),
    ) as HTMLButtonElement | undefined;
    expect(retry).toBeTruthy();
    await act(async () => {
      retry!.click();
    });
    for (let index = 0; index < 6; index += 1) {
      await act(async () => {
        await Promise.resolve();
      });
    }
    expect(holder.textContent ?? "").toContain("暂无变更");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/**
 * 净变化成功但为空：明确说「本轮无文件净变化」，**不能**再把逐步记录画出来。
 *
 * 这正是 `available` 存在的理由：空数组 ≠ 算不出来。
 */
it("shows the empty net result instead of falling back to step records", async () => {
  const untouched = change({
    id: "c1",
    status: "unchanged",
    stage: "actual",
    additions: 0,
    deletions: 0,
    diffReady: false,
  });
  useExtremeStore.setState({ fileChanges: { c1: untouched } });
  list.mockResolvedValue([untouched]);
  net.mockResolvedValue({ available: true, rows: [], unchanged: 1 });

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("本轮无文件净变化");
    expect(text).toContain("原样保存或改回原样");
    // 关键：被隐藏的那条记录不能再冒出来。
    expect(holder.querySelector("[data-change-id]")).toBeNull();
    expect(text).not.toContain("ops.conf");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/** 零行变化：不画 `+0 -0`，改成原因文字（新增空文件 / 二进制已修改…）。 */
it("never renders +0 / -0 and uses the reason text instead", async () => {
  const record = change({ id: "c1" });
  useExtremeStore.setState({ fileChanges: { c1: record } });
  list.mockResolvedValue([record]);
  const empty = change({
    id: "net:task-1:/etc/nginx/conf.d/ops.conf",
    status: "written",
    created: true,
    additions: 0,
    deletions: 0,
    diffReady: true,
    reason: "新增空文件",
  });
  net.mockResolvedValue({ available: true, rows: [empty], unchanged: 0 });
  detail.mockResolvedValue({
    ...detailOf(empty),
    diff: { additions: 0, deletions: 0, unchanged: 0, tooLarge: false, hunks: [], note: null },
  });

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    const text = holder.textContent ?? "";
    expect(text).toContain("新增空文件");
    expect(text).not.toContain("+0");
    expect(text).not.toContain("-0");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/** 确认后 actual Diff 到达（updatedAt 变大）：详情必须重新拉，不能留旧预览。 */
  it("supports collapsing and expanding individual file cards without losing selection", async () => {
    const a = change({ id: "c1", path: "/etc/nginx/a.conf" });
    const b = change({ id: "c2", path: "/etc/nginx/b.conf" });
    useExtremeStore.setState({ fileChanges: { c1: a, c2: b } });
    list.mockResolvedValue([a, b]);
    detail.mockImplementation((id: string) => Promise.resolve(detailOf(id === "c1" ? a : b)));

    const language = i18n.language;
    await i18n.changeLanguage("zh-CN");
    const { holder, cleanup } = await renderPane(
      <FileChangesPane
        workspaceId="w1"
        serverName="prod"
        sessionId="ssh-1"
        onOpenRemotePath={() => undefined}
      />,
    );
    try {
      const firstToggle = holder.querySelector<HTMLButtonElement>('[data-change-id="c1"] button[aria-expanded]')!;
      expect(firstToggle.getAttribute("aria-expanded")).toBe("true");
      await act(async () => firstToggle.click());
      expect(firstToggle.getAttribute("aria-expanded")).toBe("false");
      expect(holder.querySelector('[data-change-id="c1"] .extreme-core-diff')).toBeNull();
      // 点击树中对应文件会自动展开并滚动到位。
      const treeBtn = Array.from(holder.querySelectorAll<HTMLButtonElement>("aside button")).find(
        (btn) => btn.textContent?.includes("a.conf"),
      )!;
      await act(async () => treeBtn.click());
      expect(firstToggle.getAttribute("aria-expanded")).toBe("true");
      expect(holder.querySelector('[data-change-id="c1"] .extreme-core-diff')).toBeTruthy();
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/** 确认后 actual Diff 到达（updatedAt 变大）：详情必须重新拉，不能留旧预览。 */
it("refetches the detail when the actual diff supersedes the preview", async () => {
  const proposed = change({ id: "c9", stage: "proposed", status: "proposed", updatedAt: 2 });
  useExtremeStore.setState({ fileChanges: { [proposed.id]: proposed } });
  list.mockResolvedValue([proposed]);
  detail.mockResolvedValue(detailOf(proposed));

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderPane(
    <FileChangesPane
      workspaceId="w1"
      serverName="prod"
      sessionId="ssh-1"
      onOpenRemotePath={() => undefined}
    />,
  );
  try {
    expect(detail).toHaveBeenCalledTimes(1);

    const actual = change({ id: "c9", stage: "actual", status: "written", updatedAt: 9 });
    detail.mockResolvedValue(detailOf(actual));
    // 净变化由后端按最新记录重算：这轮返回的就是 actual 那一版。
    list.mockResolvedValue([actual]);
    await act(async () => {
      useExtremeStore.getState().mergeFileChange(actual);
    });
    for (let index = 0; index < 6; index += 1) {
      await act(async () => {
        await Promise.resolve();
      });
    }
    expect(detail).toHaveBeenCalledTimes(2);
    expect(holder.textContent ?? "").toContain("实际变更");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

/** 点击「打开全部 Diff」时（focus.showAll）：跨多轮展示全部变更文件，并自动展开所有折叠文件。 */
it("shows all changed files across runs and expands collapsed diffs when focus.showAll triggers", async () => {
  const r1File = change({
    id: "c-r1",
    taskId: "task-1",
    path: "/srv/db/schema.sql",
    createdAt: 10,
    updatedAt: 10,
  });
  const r2File = change({
    id: "c-r2",
    taskId: "task-2",
    path: "/srv/app/config.yaml",
    createdAt: 20,
    updatedAt: 20,
  });
  useExtremeStore.setState({
    fileChanges: { [r1File.id]: r1File, [r2File.id]: r2File },
  });
  list.mockResolvedValue([r1File, r2File]);
  detail.mockImplementation(async (_id: string) =>
    detailOf(_id === r1File.id ? r1File : r2File),
  );

  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    // 1) 初始定位到单轮 task-1：只能看到 schema.sql
    await act(async () =>
      root.render(
        <FileChangesPane
          workspaceId="w1"
          serverName="prod"
          sessionId="ssh-1"
          focus={{ taskId: "task-1", changeId: "c-r1", nonce: 1 }}
          onOpenRemotePath={() => undefined}
        />,
      ),
    );
    for (let i = 0; i < 6; i += 1) {
      await act(async () => {
        await Promise.resolve();
      });
    }
    expect(holder.querySelector('[data-change-id="c-r1"]')).toBeTruthy();
    expect(holder.querySelector('[data-change-id="c-r2"]')).toBeNull();

    /*
     * 先让「从聊天点进来」的自动定位跑完（focus.changeId 会延迟 60ms 滚到该文件，
     * 并把已经折叠的文件重新展开）。不等完就点折叠，会与它抢跑：机器慢时刚折叠
     * 又被展开，断言就会看到 true。
     */
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 120));
    });

    // 折叠 schema.sql，验证「打开全部 Diff」会重新全部展开。
    const toggle = holder.querySelector<HTMLButtonElement>('[data-change-id="c-r1"] button[aria-expanded]')!;
    await act(async () => toggle.click());
    // 重新查询：点击后组件可能重建节点，旧引用上的属性不会跟着更新。
    expect(
      holder
        .querySelector('[data-change-id="c-r1"] button[aria-expanded]')
        ?.getAttribute("aria-expanded"),
    ).toBe("false");

    // 2) 触发 focus.showAll（「打开全部 Diff」）：切到「全部变更」，两轮文件全部展示且均展开
    await act(async () =>
      root.render(
        <FileChangesPane
          workspaceId="w1"
          serverName="prod"
          sessionId="ssh-1"
          focus={{ showAll: true, nonce: 2 }}
          onOpenRemotePath={() => undefined}
        />,
      ),
    );
    for (let i = 0; i < 6; i += 1) {
      await act(async () => {
        await Promise.resolve();
      });
    }
    expect(holder.textContent ?? "").toContain("全部变更");
    expect(holder.querySelector('[data-change-id="c-r1"]')).toBeTruthy();
    expect(holder.querySelector('[data-change-id="c-r2"]')).toBeTruthy();
    expect(
      holder
        .querySelector<HTMLButtonElement>('[data-change-id="c-r1"] button[aria-expanded]')
        ?.getAttribute("aria-expanded"),
    ).toBe("true");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
    await i18n.changeLanguage(language);
  }
});
