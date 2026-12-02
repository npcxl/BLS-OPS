import { memo, useEffect, useMemo, useRef, useState, type MouseEventHandler } from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Copy,
  CopyPlus,
  FileDiff,
  FileText,
  Globe,
  History,
  Inbox,
  Sparkles,
  ListOrdered,
  ScrollText,
  Quote,
  FolderOpen,
  MoreHorizontal,
  MemoryStick,
  Pencil,
  Pin,
  PinOff,
  Plug,
  Plus,
  Search,
  Settings,
  ShieldCheck,
  Terminal,
  Trash2,
  X,
} from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { useExtremeStore, type WorkspacePane } from "@/stores/extreme-store";
import type { OutputStyle } from "./chat-context";
import { dayTime, previewSnippet } from "./format-time";
import { displayTitle, type ExtremeWorkspace } from "./workspace-history";

/** 「任务」分组的折叠状态：只收列表，不影响新建任务和后台运行。 */
const TASKS_COLLAPSED_KEY = "bls-ops.extreme-task-group-collapsed.v1";
/** 「工作区」快捷菜单折叠状态。 */
const WORKSPACE_MENU_COLLAPSED_KEY = "bls-ops.extreme-workspace-menu-collapsed.v1";
/** 置顶对话集合（只记 workspaceId，独立持久化，不改后端 schema）。 */
const PINNED_TASKS_KEY = "bls-ops.extreme-pinned-tasks.v1";

type TaskFilter = "all" | "active" | "attention";

const WORKSPACE_SHORTCUTS: { id: WorkspacePane; label: string; icon: typeof Terminal }[] = [
  { id: "terminal", label: "远程终端", icon: Terminal },
  { id: "files", label: "远程文件", icon: FolderOpen },
  { id: "logs", label: "实时日志", icon: ScrollText },
  { id: "changes", label: "文件变更", icon: FileDiff },
  { id: "browser", label: "内置浏览器", icon: Globe },
];

function readWorkspaceMenuCollapsed(): boolean {
  try {
    return localStorage.getItem(WORKSPACE_MENU_COLLAPSED_KEY) === "1";
  } catch {
    return false;
  }
}

function writeWorkspaceMenuCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(WORKSPACE_MENU_COLLAPSED_KEY, collapsed ? "1" : "0");
  } catch {
    // Keep in memory.
  }
}

function readPinnedTasks(): Set<string> {
  try {
    const raw = JSON.parse(localStorage.getItem(PINNED_TASKS_KEY) ?? "[]");
    return new Set(Array.isArray(raw) ? raw.filter((item): item is string => typeof item === "string") : []);
  } catch {
    return new Set();
  }
}

function writePinnedTasks(pinned: Set<string>) {
  try {
    localStorage.setItem(PINNED_TASKS_KEY, JSON.stringify([...pinned]));
  } catch {
    // 存不了就只在本次会话里生效。
  }
}

/** 左栏底部三个管理入口。 */
export type RailPage = "settings" | "permissions" | "mcp" | "memory";

const RAIL_PAGES: { id: RailPage; label: string; icon: typeof Settings }[] = [
  { id: "memory", label: "记忆", icon: MemoryStick },
  { id: "settings", label: "设置", icon: Settings },
  { id: "permissions", label: "权限", icon: ShieldCheck },
  { id: "mcp", label: "MCP", icon: Plug },
];

const ROW_STATUS = {
  waiting: { label: "待确认", className: "bg-warning" },
  running: {
    label: "运行中",
    className: "border border-accent/35 border-t-accent motion-safe:animate-spin",
  },
  failed: { label: "失败", className: "bg-danger" },
  unread: { label: "有新结果", className: "bg-accent" },
} as const;

function readTasksCollapsed(): boolean {
  try {
    return localStorage.getItem(TASKS_COLLAPSED_KEY) === "1";
  } catch {
    return false;
  }
}

function writeTasksCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(TASKS_COLLAPSED_KEY, collapsed ? "1" : "0");
  } catch {
    // 存不了就只在本次会话里生效。
  }
}

/** 收起时图标上显示的首字符（中文取第一个字，英文取首字母）。 */
function initialOf(title: string): string {
  const trimmed = title.trim();
  if (!trimmed) return "·";
  return Array.from(trimmed)[0].toUpperCase();
}

/**
 * 侧栏里经常被省略号截断的文字（标题 / 服务器名）。
 *
 * 悬停预览统一走整行的预览卡（见 `previewOf`），不再给每段文字单独挂
 * Tooltip —— 两层提示会同时冒出来，互相盖住。
 */

/**
 * 左栏：**所有服务器**的对话列表。
 *
 * 每项两行：对话标题（用户改过就用名字，否则取第一条用户消息）+ 服务器名。
 * 服务器同名时补地址 / 账号，否则两台都叫「生产」的机器根本分不清。
 *
 * 右键菜单（复用项目统一组件）：重命名 / 删除对话。删除**不动任务** ——
 * 正在跑或等确认的对话先拦下，避免把用户回看进度的入口删掉。
 */
function TaskSidebarInner({
  entries,
  currentId,
  currentTitle,
  busy,
  onNew,
  onOpen,
  onRename,
  onDelete,
  blockedIds,
  runningIds,
  attentionById,
  unreadIds,
  outputStyle,
  onOutputStyleChange,
  hasContext,
  onClearCurrent,
  activePage,
  onOpenPage,
  onPageMouseDown,
  onShowChat,
  onOpenHistory,
  onNewOnServer,
  onOpenWorkspacePane,
  activePaneTab,
  paneShown = false,
  pendingChanges = 0,
  logLive = false,
}: {
  entries: ExtremeWorkspace[];
  currentId: string | null;
  /** 当前对话的标题（由页面算好传进来）。 */
  currentTitle: string;
  busy: boolean;
  onNew: () => void;
  onOpen: (id: string) => void;
  onRename: (id: string, title: string) => void;
  onDelete: (id: string) => void;
  /** 这些对话里还有在跑 / 等确认的任务：不允许删除。 */
  blockedIds?: Set<string>;
  /** 这些对话里有任务正在推进：列表上点一个小状态点。 */
  runningIds?: Set<string>;
  /** 需要关注的状态：待确认 / 失败。只在有值时画标记。 */
  attentionById?: Record<string, "waiting" | "failed">;
  /** 后台对话有新结果：小圆点，点开即清。 */
  unreadIds?: Set<string>;
  /** 当前会话的输出偏好（从底栏移到了会话菜单）。 */
  outputStyle: OutputStyle;
  onOutputStyleChange: (style: OutputStyle) => void;
  /** 当前会话是否有可清空的内容。 */
  hasContext: boolean;
  onClearCurrent?: () => void;
  /** 主内容区当前打开的管理页；null = 聊天。 */
  activePage?: RailPage | null;
  onOpenPage?: (page: RailPage) => void;
  onPageMouseDown?: MouseEventHandler<HTMLButtonElement>;
  /** 正在管理页时点当前对话：回到聊天，不重新加载会话。 */
  onShowChat?: () => void;
  /** 打开历史任务与产物面板（反重力 Inbox / History 入口）。 */
  onOpenHistory?: () => void;
  /** 在指定服务器上直接新建一条任务。 */
  onNewOnServer?: (serverId: string) => void;
  /** 快捷打开右侧工作区面板（终端 / 远程文件 / 实时日志 / 文件变更 / 浏览器）。 */
  onOpenWorkspacePane?: (tab: WorkspacePane) => void;
  activePaneTab?: WorkspacePane | null;
  paneShown?: boolean;
  pendingChanges?: number;
  logLive?: boolean;
}) {
  const { t } = useTranslation();
  const current = entries.find((entry) => entry.id === currentId);
  const [foldedServers, setFoldedServers] = useState<Set<string>>(() => {
    try { return new Set(JSON.parse(localStorage.getItem("bls-ops.extreme-server-groups.v1") ?? "[]")); }
    catch { return new Set(); }
  });
  const [pinnedIds, setPinnedIds] = useState<Set<string>>(readPinnedTasks);
  const [searchQuery, setSearchQuery] = useState("");
  const [taskFilter, setTaskFilter] = useState<TaskFilter>("all");
  const [workspaceMenuCollapsed, setWorkspaceMenuCollapsed] = useState(readWorkspaceMenuCollapsed);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [confirming, setConfirming] = useState<ExtremeWorkspace | null>(null);
  const [clearing, setClearing] = useState(false);
  const [blocked, setBlocked] = useState<string | null>(null);
  const [tasksCollapsed, setTasksCollapsed] = useState(readTasksCollapsed);
  const inputRef = useRef<HTMLInputElement>(null);
  const previousCurrentId = useRef(currentId);
  const renameSettledRef = useRef(false);
  const editingInitialRef = useRef<{
    id: string;
    customTitle: string;
    display: string;
  } | null>(null);
  const menu = useContextMenu();
  useEffect(() => {
    if (previousCurrentId.current === currentId) return;
    previousCurrentId.current = currentId;
    const serverKey = entries.find((entry) => entry.id === currentId)?.serverId ?? "unlinked";
    setFoldedServers((current) => {
      if (!current.has(serverKey)) return current;
      const next = new Set(current);
      next.delete(serverKey);
      try { localStorage.setItem("bls-ops.extreme-server-groups.v1", JSON.stringify([...next])); } catch { /* Keep in memory. */ }
      return next;
    });
  }, [currentId, entries]);
  /*
   * 左栏开合**按任务**记在 store 里。
   *
   * 这里不再监听 welcome：空白任务切走再切回时 welcome 仍然是 true，
   * 以前那个 effect 会把用户手动展开的左栏又折回去。新建时的默认收起
   * 由 `addWorkspace` / `ensureWorkspace` 只写一次。
   */
  const collapsed = useExtremeStore((state) => state.railCollapsed);
  const storeSetRailCollapsed = useExtremeStore((state) => state.setRailCollapsed);

  /** 收/展左栏。收起时顺带把筛选放回「全部」，否则列表被一个看不见的条件限制着。 */
  const setRailCollapsed = (next: boolean) => {
    if (next) {
      setSearchQuery("");
      setTaskFilter("all");
    }
    storeSetRailCollapsed(next);
  };

  /** 只折叠任务列表（不动左栏宽度，也不影响运行中的任务）。 */
  const setTasksFolded = (next: boolean) => {
    if (next) {
      setSearchQuery("");
      setTaskFilter("all");
    }
    writeTasksCollapsed(next);
    setTasksCollapsed(next);
  };

  const toggleWorkspaceMenu = () => {
    setWorkspaceMenuCollapsed((prev) => {
      const next = !prev;
      writeWorkspaceMenuCollapsed(next);
      return next;
    });
  };

  const togglePin = (id: string) => {
    setPinnedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      writePinnedTasks(next);
      return next;
    });
  };

  /**
   * 真正需要补地址的是「两台不同机器取了同一个名字」。
   *
   * 以前按**会话条目数**计数：同一台服务器开两条对话就算「重名」，于是那一台
   * 下面的每一条都拖上同一串 `· root@47.94.20…`（完全相同的噪音），而只有一条
   * 对话的服务器反倒不显示 —— 表现就是列表里"有的带地址有的不带"。
   * 现在按 `serverId` 去重后计数：只有同名的不同连接才需要地址消歧。
   */
  const duplicatedNames = useMemo(() => {
    const idsByName = new Map<string, Set<string>>();
    for (const entry of entries) {
      if (!entry.serverId) continue;
      const ids = idsByName.get(entry.server) ?? new Set<string>();
      ids.add(entry.serverId);
      idsByName.set(entry.server, ids);
    }
    return new Set(
      [...idsByName.entries()].filter(([, ids]) => ids.size > 1).map(([name]) => name),
    );
  }, [entries]);

  // 拦删提示在任务结束或对话消失后自动收起，不永久挂在侧栏。
  useEffect(() => {
    if (!blocked) return;
    if (!blockedIds?.has(blocked) || !entries.some((entry) => entry.id === blocked)) {
      setBlocked(null);
    }
  }, [blocked, blockedIds, entries]);

  // 正在重命名的对话若被删除，同步退出编辑态。
  useEffect(() => {
    if (!editing) return;
    if (!entries.some((entry) => entry.id === editing)) {
      renameSettledRef.current = true;
      editingInitialRef.current = null;
      setEditing(null);
    }
  }, [editing, entries]);

  // 从桌面右键菜单切回主窗口时，确保输入框稳定获得焦点并全选。
  useEffect(() => {
    if (!editing) return;
    const focusAndSelect = () => {
      const el = inputRef.current;
      if (!el) return;
      el.focus();
      el.select();
    };
    focusAndSelect();
    const raf = requestAnimationFrame(focusAndSelect);
    return () => cancelAnimationFrame(raf);
  }, [editing]);

  const subtitle = (entry: ExtremeWorkspace) => {
    if (!entry.serverId) return t("未关联服务器");
    return duplicatedNames.has(entry.server) && entry.host
      ? `${entry.server} · ${entry.host}`
      : entry.server;
  };

  const rawTitleOf = (entry: ExtremeWorkspace) =>
    (entry.id === currentId ? currentTitle : displayTitle(entry)).trim();

  const titleOf = (entry: ExtremeWorkspace) => rawTitleOf(entry) || t("新任务");

  /*
   * 分组收起时只留当前对话：列表收起来，但"我在哪、怎么回去"还在；
   * 其余任务继续在后台跑，展开即恢复完整列表。
   */
  const showSearch = !collapsed && !tasksCollapsed && entries.length >= 6;
  const normalizedQuery = showSearch ? searchQuery.trim().toLowerCase() : "";

  const attentionCount = useMemo(
    () =>
      entries.filter(
        (entry) =>
          Boolean(attentionById?.[entry.id]) || Boolean(unreadIds?.has(entry.id)),
      ).length,
    [entries, attentionById, unreadIds],
  );
  const activeCount = useMemo(
    () => entries.filter((entry) => Boolean(runningIds?.has(entry.id))).length,
    [entries, runningIds],
  );
  const showTaskFilters = !collapsed && !tasksCollapsed && (activeCount > 0 || attentionCount > 0);
  const effectiveTaskFilter: TaskFilter = showTaskFilters ? taskFilter : "all";

  const visible = tasksCollapsed
    ? current
      ? [current]
      : []
    : entries.filter((entry) => {
        if (effectiveTaskFilter === "active" && !runningIds?.has(entry.id)) {
          return false;
        }
        if (
          effectiveTaskFilter === "attention" &&
          !attentionById?.[entry.id] &&
          !unreadIds?.has(entry.id)
        ) {
          return false;
        }
        if (!normalizedQuery) return true;
        const hay = [titleOf(entry), entry.server, entry.host].filter(Boolean).join(" ").toLowerCase();
        return hay.includes(normalizedQuery);
      });

  const pinnedVisible = tasksCollapsed ? [] : visible.filter((entry) => pinnedIds.has(entry.id));
  const unpinnedVisible = tasksCollapsed ? visible : visible.filter((entry) => !pinnedIds.has(entry.id));

  const grouped = new Map<string, ExtremeWorkspace[]>();
  for (const entry of unpinnedVisible) {
    const key = entry.serverId ?? "unlinked";
    grouped.set(key, [...(grouped.get(key) ?? []), entry]);
  }
  const rows: (
    | { kind: "pinned-header"; count: number }
    | { kind: "group"; key: string; entry: ExtremeWorkspace }
    | { kind: "entry"; entry: ExtremeWorkspace; pinned: boolean }
  )[] = [];
  if (pinnedVisible.length > 0) {
    if (!collapsed && !tasksCollapsed) {
      rows.push({ kind: "pinned-header", count: pinnedVisible.length });
    }
    rows.push(...pinnedVisible.map((entry) => ({ kind: "entry" as const, entry, pinned: true })));
  }
  for (const [key, group] of grouped) {
    if (!collapsed && !tasksCollapsed) rows.push({ kind: "group", key, entry: group[0] });
    if (collapsed || tasksCollapsed || normalizedQuery || effectiveTaskFilter !== "all" || !foldedServers.has(key)) {
      rows.push(...group.map((entry) => ({ kind: "entry" as const, entry, pinned: false })));
    }
  }

  const toggleServer = (key: string) => {
    setFoldedServers((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key); else next.add(key);
      try { localStorage.setItem("bls-ops.extreme-server-groups.v1", JSON.stringify([...next])); } catch { /* Keep in memory. */ }
      return next;
    });
  };

  /**
   * 悬停预览卡（对齐豆包的会话列表）：标题 + 内容摘要 + 「今天 14:01」。
   *
   * 摘要取 `entry.messages` 的最后一条正文：当前对话的实时镜像可能比落库
   * 略新，但预览只需要"大概聊了什么"的新鲜度，不值得为它引入实时消息流。
   * 旧记录没有 updatedAt（=0）时不显示时间，不拿"现在"冒充。
   */
  const previewOf = (entry: ExtremeWorkspace, statusLabel?: string) => {
    const snippet = previewSnippet(entry.messages);
    const time = dayTime(entry.updatedAt, t);
    return (
      <span className="flex w-[248px] flex-col gap-1">
        <span className="break-words text-12 font-medium leading-4 text-fg">{titleOf(entry)}</span>
        {snippet && (
          <span className="line-clamp-4 break-words text-11 leading-4 text-fg-muted">{snippet}</span>
        )}
        <span className="text-10 leading-4 text-fg-subtle">
          {subtitle(entry)}
          {time ? ` · ${time}` : ""}
          {statusLabel ? ` · ${statusLabel}` : ""}
        </span>
      </span>
    );
  };

  const startRename = (entry: ExtremeWorkspace) => {
    setConfirming(null);
    // 收起状态放不下输入框：先展开再改名。
    setRailCollapsed(false);
    const display = rawTitleOf(entry);
    renameSettledRef.current = false;
    editingInitialRef.current = {
      id: entry.id,
      customTitle: entry.title?.trim() ?? "",
      display,
    };
    setEditing(entry.id);
    // 不预填「新任务」占位词，避免未发消息的对话失焦后被锁死成自定义标题「新任务」。
    setDraft(display);
  };

  const cancelRename = () => {
    renameSettledRef.current = true;
    editingInitialRef.current = null;
    setEditing(null);
  };

  const commitRename = () => {
    if (!editing || renameSettledRef.current) return;
    renameSettledRef.current = true;
    const id = editing;
    const next = draft.trim();
    const initial = editingInitialRef.current;
    editingInitialRef.current = null;
    setEditing(null);
    // 未做改动不触发写入（也不把自动派生标题锁成硬编码自定义标题）。
    if (initial && initial.id === id) {
      if (!initial.customTitle && next === initial.display) return;
      if (initial.customTitle && next === initial.customTitle) return;
    }
    onRename(id, next);
  };

  const askDelete = (entry: ExtremeWorkspace) => {
    if (blockedIds?.has(entry.id)) {
      // 提示要看得见：收起时先展开，否则 48px 里塞不下一句完整的话。
      setRailCollapsed(false);
      setBlocked(entry.id);
      setConfirming(null);
      return;
    }
    setBlocked(null);
    setConfirming(entry);
  };

  /**
   * 会话菜单。
   *
   * 输出偏好与「清空」只对**当前会话**有意义（它们改的是当前镜像），所以
   * 只在这一行出现；删除与重命名对所有会话都可用。
   */
  const items = (entry: ExtremeWorkspace): ContextMenuItem[] => {
    const isPinned = pinnedIds.has(entry.id);
    const base: ContextMenuItem[] = [
      {
        id: "pin",
        label: isPinned ? t("取消置顶") : t("置顶对话"),
        icon: isPinned ? PinOff : Pin,
        onSelect: () => togglePin(entry.id),
      },
      {
        id: "rename",
        label: t("重命名"),
        icon: Pencil,
        onSelect: () => startRename(entry),
      },
      {
        id: "copy-title",
        label: t("复制任务名称"),
        icon: Copy,
        onSelect: () => {
          void copyTextWithFeedback(titleOf(entry));
        },
      },
    ];
    const quickItems: ContextMenuItem[] = [];
    if (entry.serverId && onNewOnServer) {
      const targetServerId = entry.serverId;
      quickItems.push({
        id: "new-on-server",
        label: t("在此服务器新建任务"),
        icon: CopyPlus,
        disabled: busy,
        onSelect: () => onNewOnServer(targetServerId),
      });
    }
    if (onOpenHistory) {
      quickItems.push({
        id: "open-history",
        label: t("查看历史与产物"),
        icon: History,
        onSelect: () => onOpenHistory(),
      });
    }
    if (quickItems.length > 0) {
      base.push({ separator: true }, ...quickItems);
    }
    if (entry.id === currentId) {
      base.push({ separator: true });
      base.push({
        id: "output",
        label: t("输出偏好"),
        icon: FileText,
        children: (
          [
            ["auto", t("自动"), Sparkles],
            ["brief", t("简洁结论"), Quote],
            ["detailed", t("详细说明"), ScrollText],
            ["structured", t("结构化结果"), ListOrdered],
          ] as [OutputStyle, string, typeof FileText][]
        ).map(([style, label, icon]) => ({
          id: `output-${style}`,
          label,
          icon,
          hint: outputStyle === style ? "✓" : undefined,
          onSelect: () => onOutputStyleChange(style),
        })),
      });
      if (hasContext && onClearCurrent) {
        base.push({
          id: "clear",
          label: t("清空对话与附件"),
          icon: X,
          onSelect: () => setClearing(true),
        });
      }
    }
    base.push(
      { separator: true },
      {
        id: "delete",
        label: t("删除对话"),
        icon: Trash2,
        danger: true,
        onSelect: () => askDelete(entry),
      },
    );
    return base;
  };

  return (
    <aside
      className="extreme-core-task-rail extreme-core-frosted flex shrink-0 flex-col overflow-hidden"
      data-collapsed={collapsed ? "true" : "false"}
      aria-label={t("任务")}
    >
      {collapsed ? (
        <div className="flex flex-col items-center gap-1 px-1.5 py-2">
          <Tooltip label={t("展开会话列表")} side="right" delay={140}>
            <button
              type="button"
              aria-label={t("展开会话列表")}
              onClick={() => setRailCollapsed(false)}
              className="grid size-6 place-items-center rounded-[6px] text-fg-subtle transition-colors duration-[120ms] ease-out hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
            >
              <ChevronRight size={13} />
            </button>
          </Tooltip>
          <Tooltip label={t("新建任务")} side="right" delay={140}>
            <button
              type="button"
              aria-label={t("新建任务")}
              disabled={busy}
              onClick={onNew}
              className="grid size-7 place-items-center rounded-[8px] text-fg-muted transition-colors duration-[120ms] ease-out hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent disabled:pointer-events-none disabled:opacity-40"
            >
              <Plus size={14} />
            </button>
          </Tooltip>
          {onOpenHistory && (
            <Tooltip label={t("任务历史")} side="right" delay={140}>
              <button
                type="button"
                data-testid="rail-history"
                aria-label={t("任务历史")}
                onClick={onOpenHistory}
                className="relative grid size-7 place-items-center rounded-[8px] text-fg-muted transition-colors duration-[120ms] ease-out hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
              >
                <Inbox size={14} />
                {attentionCount > 0 && (
                  <span className="absolute right-1 top-1 size-1.5 rounded-full bg-accent" aria-hidden="true" />
                )}
              </button>
            </Tooltip>
          )}
        </div>
      ) : (
        <>
          {/* 顶部主菜单区（参考 Antigravity：新建任务 + 任务历史/收件箱）。 */}
          <div className="flex items-center gap-1 px-2 pb-0.5 pt-2">
            <Button
              variant="ghost"
              size="xs"
              onClick={onNew}
              disabled={busy}
              className="min-w-0 flex-1 justify-start"
            >
              <Plus size={13} /> {t("新建任务")}
            </Button>
            <Tooltip label={t("收起侧栏")}>
              <button
                type="button"
                aria-label={t("收起侧栏")}
                onClick={() => setRailCollapsed(true)}
                className="grid size-5 shrink-0 place-items-center rounded-[4px] text-fg-subtle transition-colors duration-[120ms] ease-out hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
              >
                <ChevronLeft size={13} />
              </button>
            </Tooltip>
          </div>
          {onOpenHistory && (
            <div className="px-1.5 pb-1">
              <button
                type="button"
                data-testid="rail-history"
                onClick={onOpenHistory}
                className="flex w-full items-center gap-2 rounded-[6px] px-2 py-1.5 text-left text-12 text-fg-muted transition-colors duration-[120ms] ease-out hover:bg-fg/[0.055] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
              >
                <Inbox size={13} className="shrink-0" />
                <span className="min-w-0 flex-1 truncate">{t("任务历史")}</span>
                {attentionCount > 0 && (
                  <span className="shrink-0 rounded-full bg-fg/[0.085] px-1.5 py-0.5 text-10 leading-none tabular-nums text-fg-muted">
                    {attentionCount}
                  </span>
                )}
              </button>
            </div>
          )}
          <div className="px-2 pb-1">
            <button
              type="button"
              onClick={() => setTasksFolded(!tasksCollapsed)}
              aria-expanded={!tasksCollapsed}
              aria-label={tasksCollapsed ? t("展开任务列表") : t("收起任务列表")}
              data-testid="task-group-toggle"
              className="flex w-full min-w-0 items-center gap-1 rounded-[6px] px-1 py-1 text-left text-fg-subtle transition-colors duration-[120ms] ease-out hover:bg-fg/[0.055] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
            >
              <ChevronDown
                size={12}
                className={cn(
                  "shrink-0 transition-transform duration-[140ms] ease-out motion-reduce:transition-none",
                  tasksCollapsed && "-rotate-90",
                )}
              />
              <span className="min-w-0 flex-1 truncate text-12 font-medium text-fg">
                {t("任务")}
              </span>
              <span className="shrink-0 text-10 tabular-nums text-fg-subtle">
                {entries.length}
              </span>
            </button>
          </div>
          {showTaskFilters && (
            <div className="px-2 pb-1.5">
              <div
                className="inline-flex items-center gap-0.5 rounded-[7px] bg-fg/[0.04] p-0.5"
                role="group"
                aria-label={t("任务状态筛选")}
              >
                {(
                  [
                    ["all", t("全部"), entries.length],
                    ...(activeCount > 0 ? [["active", t("运行中"), activeCount] as const] : []),
                    ...(attentionCount > 0 ? [["attention", t("待关注"), attentionCount] as const] : []),
                  ] as const
                ).map(([key, label, count]) => (
                  <button
                    key={key}
                    type="button"
                    data-testid={`task-filter-${key}`}
                    aria-pressed={effectiveTaskFilter === key}
                    onClick={() => setTaskFilter(key)}
                    className={cn(
                      "inline-flex h-5 cursor-pointer items-center gap-1 rounded-[5px] px-1.5 text-10 leading-none transition-colors",
                      effectiveTaskFilter === key
                        ? "bg-surface-2 font-medium text-fg shadow-[0_1px_2px_rgba(0,0,0,0.06)]"
                        : "text-fg-subtle hover:text-fg",
                    )}
                  >
                    <span>{label}</span>
                    <span className="tabular-nums opacity-65">{count}</span>
                  </button>
                ))}
              </div>
            </div>
          )}
          {showSearch && (
            <div className="px-2 pb-1.5">
              <div className="relative flex items-center">
                <Search
                  size={12}
                  className="pointer-events-none absolute left-2 text-fg-subtle"
                />
                <input
                  type="text"
                  value={searchQuery}
                  data-testid="task-sidebar-search"
                  aria-label={t("搜索任务")}
                  placeholder={t("搜索任务或服务器…")}
                  onChange={(event) => setSearchQuery(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Escape" && searchQuery) {
                      event.preventDefault();
                      setSearchQuery("");
                    }
                  }}
                  className="h-7 w-full rounded-md border border-line/60 bg-surface-1/75 pl-6 pr-6 text-11 text-fg placeholder:text-fg-subtle outline-none transition-colors focus:border-accent/60 focus:bg-surface-2/85"
                />
                {searchQuery && (
                  <button
                    type="button"
                    aria-label={t("清空搜索")}
                    onClick={() => setSearchQuery("")}
                    className="absolute right-1.5 grid size-4 place-items-center rounded text-fg-subtle hover:bg-fg/10 hover:text-fg"
                  >
                    <X size={11} />
                  </button>
                )}
              </div>
            </div>
          )}
        </>
      )}

      {!collapsed && tasksCollapsed && (
        <p className="px-3 pb-1.5 text-10 leading-4 text-fg-subtle">
          {entries.length > 1
            ? t("任务列表已收起，还有 {{n}} 个任务在后台", {
                n: entries.length - (current ? 1 : 0),
              })
            : t("任务列表已收起")}
        </p>
      )}

      {!collapsed && !tasksCollapsed && current && current.folders.length > 0 && (
        <ul className="max-h-24 overflow-auto border-b border-line/60 px-3 pb-2 text-11 text-fg-muted">
          {current.folders.map((folder) => (
            <li key={folder} title={folder} className="flex items-center gap-1.5 py-0.5">
              <FolderOpen size={12} className="shrink-0" />
              <span className="truncate">
                {/* 不用 `Array.prototype.at`：项目的 TS lib 没到 ES2022。 */}
                {(() => {
                  const parts = folder.split(/[\\/]/).filter(Boolean);
                  return parts[parts.length - 1] ?? folder;
                })()}
              </span>
            </li>
          ))}
        </ul>
      )}

      {confirming && (
        <ConfirmDialog
          open
          title={t("删除对话")}
          description={t("删除「{{title}}」？（{{server}}）", {
            title: titleOf(confirming),
            server: subtitle(confirming) || t("未关联服务器"),
          })}
          confirmLabel={t("删除")}
          cancelLabel={t("取消")}
          risk="irreversible"
          onCancel={() => setConfirming(null)}
          onConfirm={() => {
            const { id } = confirming;
            setConfirming(null);
            if (blockedIds?.has(id)) {
              setBlocked(id);
              return;
            }
            if (pinnedIds.has(id)) togglePin(id);
            onDelete(id);
          }}
        />
      )}

      {clearing && (
        <ConfirmDialog
          open
          title={t("清空对话")}
          description={t(
            "清空「{{title}}」的消息与附件？服务器上的暂存副本会保留，可在「附件」里单独清理。",
            { title: currentTitle },
          )}
          confirmLabel={t("清空")}
          cancelLabel={t("取消")}
          risk="irreversible"
          onCancel={() => setClearing(false)}
          onConfirm={() => {
            setClearing(false);
            onClearCurrent?.();
          }}
        />
      )}

      {blocked && (
        <div
          role="status"
          className="mx-2 mb-2 flex items-start gap-1.5 rounded-md border border-warning/40 bg-warning/10 px-2 py-1.5 text-11 text-warning"
        >
          <p className="min-w-0 flex-1">
            {t("这条对话里还有任务在运行或等确认：先处理它（或点停止），再删除对话。")}
          </p>
          <button
            type="button"
            aria-label={t("关闭提示")}
            onClick={() => setBlocked(null)}
            className="grid size-4 shrink-0 place-items-center rounded text-warning/80 hover:bg-warning/15 hover:text-warning"
          >
            <X size={11} />
          </button>
        </div>
      )}

      <ul
        className={cn(
          "min-h-0 flex-1 overflow-y-auto",
          // 收起时不留左右内边距：48px 减去滚动条后还要放得下 32px 图标。
          collapsed ? "flex flex-col items-center gap-0.5 py-1" : "px-1.5 py-1",
        )}
        role="listbox"
        aria-label={t("任务")}
      >
        {rows.length === 0 && (normalizedQuery || effectiveTaskFilter !== "all") && (
          <li className="px-3 py-4 text-center text-11 text-fg-subtle">
            {t("没有匹配的任务")}
          </li>
        )}
        {rows.map((row) => {
          if (row.kind === "pinned-header") {
            return (
              <li
                key="pinned-header"
                data-testid="task-pinned-header"
                className="flex items-center gap-1.5 px-2 pb-0.5 pt-1 text-10 font-medium text-fg-subtle"
              >
                <Pin size={11} className="shrink-0" />
                <span>{t("已置顶")}</span>
                <span className="tabular-nums opacity-75">{row.count}</span>
              </li>
            );
          }
          if (row.kind === "group") {
            const groupServerId = row.entry.serverId;
            return (
              <li key={`group-${row.key}`} className="group/srv relative pt-2">
                <button
                  type="button"
                  aria-expanded={normalizedQuery || effectiveTaskFilter !== "all" ? true : !foldedServers.has(row.key)}
                  onClick={() => toggleServer(row.key)}
                  className={cn(
                    "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-12 text-fg-muted hover:bg-fg/[0.055] hover:text-fg",
                    groupServerId && onNewOnServer && "pr-7",
                  )}
                >
                  <ChevronDown
                    size={12}
                    className={cn(
                      "shrink-0 transition-transform",
                      !normalizedQuery && effectiveTaskFilter === "all" && foldedServers.has(row.key) && "-rotate-90",
                    )}
                  />
                  <FolderOpen size={14} className="shrink-0" />
                  <span className="min-w-0 flex-1 truncate">{subtitle(row.entry)}</span>
                </button>
                {groupServerId && onNewOnServer && (
                  <Tooltip label={t("在此服务器新建任务")}>
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={t("在此服务器新建任务")}
                      onClick={(event) => {
                        event.stopPropagation();
                        onNewOnServer(groupServerId);
                      }}
                      className="pointer-events-none absolute right-1 top-1/2 grid size-5 -translate-y-1/2 translate-y-[calc(-50%+4px)] place-items-center rounded text-fg-subtle opacity-0 transition hover:bg-fg/10 hover:text-fg focus-visible:pointer-events-auto focus-visible:opacity-100 group-hover/srv:pointer-events-auto group-hover/srv:opacity-100 disabled:opacity-30"
                    >
                      <Plus size={12} />
                    </button>
                  </Tooltip>
                )}
              </li>
            );
          }
          const entry = row.entry;
          const isPinned = row.pinned;
          const active = entry.id === currentId;
          const title = titleOf(entry);
          const serverLabel = subtitle(entry);
          const attention = attentionById?.[entry.id];
          const status =
            attention === "waiting" ? "waiting" :
              runningIds?.has(entry.id) ? "running" :
                attention === "failed" ? "failed" :
                  unreadIds?.has(entry.id) ? "unread" : null;
          const indicator = status ? ROW_STATUS[status] : null;
          const statusLabel = indicator ? t(indicator.label) : undefined;
          const rowLabel = [title, serverLabel, statusLabel].filter(Boolean).join(" · ");
          const statusMark = indicator && (
            <span
              aria-hidden="true"
              data-task-status={status}
              className={cn(
                "block shrink-0 rounded-full",
                status === "running" ? "size-2.5" : "size-1.5",
                indicator.className,
              )}
            />
          );
          if (editing === entry.id) {
            return (
              <li key={entry.id} className="px-0.5 py-0.5">
                <input
                  ref={inputRef}
                  autoFocus
                  maxLength={80}
                  value={draft}
                  placeholder={t("输入对话名称（留空恢复默认）")}
                  aria-label={t("对话名称")}
                  onChange={(event) => setDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                    if (event.key === "Enter") {
                      event.preventDefault();
                      commitRename();
                    } else if (event.key === "Escape") {
                      event.preventDefault();
                      cancelRename();
                    }
                  }}
                  onBlur={commitRename}
                  className="w-full rounded-md border border-line bg-surface-2 px-1.5 py-1 text-12 text-fg outline-none focus:border-accent"
                />
              </li>
            );
          }
          if (collapsed) {
            return (
              <li key={entry.id} className="flex justify-center">
                <Tooltip
                  side="right"
                  delay={400}
                  label={previewOf(entry, statusLabel)}
                >
                  <button
                    type="button"
                    role="option"
                    aria-selected={active}
                    aria-label={rowLabel}
                    onClick={() => {
                      // 点当前这条只是把焦点放回来：不重载，阅读位置保持原样；
                      // 如果正停在管理页，这一步负责切回聊天。
                      if (!active) onOpen(entry.id);
                      else onShowChat?.();
                    }}
                    onContextMenu={menu.onContextMenu(() => items(entry))}
                    className={cn(
                      "extreme-core-task-item relative grid size-8 place-items-center rounded-lg text-12 font-medium text-fg-muted focus-visible:outline-2 focus-visible:outline-accent",
                    )}
                    data-active={active ? "true" : undefined}
                  >
                    <span aria-hidden="true">{initialOf(title)}</span>
                    {statusMark && (
                      <span className="absolute right-0.5 top-0.5 grid size-3 place-items-center">
                        {statusMark}
                      </span>
                    )}
                  </button>
                </Tooltip>
              </li>
            );
          }
          return (
            // 行与行之间留 4px 缝：悬停底色是圆角块，贴着排会连成一片，
            // 分不清悬停的是哪一条（收起态另有 gap，不用这段内边距）。
            <li key={entry.id} className={cn("group relative", !collapsed && "py-0.5")}>
              {/* 整行一张预览卡（豆包式）：标题/摘要/时间都在卡里，行内不再单独挂提示。 */}
              <Tooltip label={previewOf(entry, statusLabel)} side="right" delay={400}>
              <button
                type="button"
                role="option"
                aria-selected={active}
                aria-label={rowLabel}
                onClick={() => {
                  // 点当前这条不改 store：刚滚到一半的位置不该被"重新打开"顶掉；
                  // 从管理页回来时只切视图。
                  if (!active) onOpen(entry.id);
                  else onShowChat?.();
                }}
                onDoubleClick={(event) => {
                  event.preventDefault();
                  startRename(entry);
                }}
                onContextMenu={menu.onContextMenu(() => items(entry))}
                className={cn(
                  "extreme-core-task-item grid w-full grid-cols-[minmax(0,1fr)_12px] items-center gap-2 rounded-lg py-2 pr-7 text-left focus-visible:outline-2 focus-visible:outline-accent",
                  isPinned ? "pl-3" : "pl-8",
                )}
                data-active={active ? "true" : undefined}
                data-pinned={isPinned ? "true" : undefined}
              >
                <span className="flex min-w-0 items-center gap-1.5">
                  {isPinned && (
                    <Pin size={11} className="shrink-0 text-accent/80" aria-hidden="true" />
                  )}
                  <span
                    className={cn("min-w-0 flex-1 truncate text-12 leading-4 transition-colors duration-150", active ? "font-medium text-fg" : "text-fg-muted group-hover:text-fg")}
                  >
                    {title}
                  </span>
                </span>
                <span className="grid size-3 place-items-center">{statusMark}</span>
              </button>
              </Tooltip>
              {/* 悬停才出现：行内一直留着右侧留白，菜单按钮浮上去不会挤动文字。 */}
              <Tooltip label={t("会话操作")}>
                <button
                  type="button"
                  aria-label={t("会话操作")}
                  aria-haspopup="menu"
                  onClick={(event) => {
                    event.stopPropagation();
                    const rect = event.currentTarget.getBoundingClientRect();
                    // 菜单右对齐到按钮、贴着下沿展开：和工具栏「⋯」一致。
                    menu.openAt(Math.max(8, rect.right - 184), rect.bottom + 4, items(entry));
                  }}
                  className="pointer-events-none absolute right-1.5 top-1/2 grid size-6 -translate-y-1/2 place-items-center rounded-md text-fg-subtle opacity-0 transition duration-150 ease-out hover:bg-fg/10 hover:text-fg focus-visible:pointer-events-auto focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-accent group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:opacity-100"
                >
                  <MoreHorizontal size={13} />
                </button>
              </Tooltip>
            </li>
          );
        })}
      </ul>

      {/*
       * 工作区快捷入口（参考 Antigravity 侧栏工作区菜单：终端 / 文件 / 日志 / 变更 / 浏览器）。
       * 可折叠，点击直接切到右侧对应面板，当前已打开的面板同步高亮。
       */}
      {onOpenWorkspacePane && (
        <div
          className={cn(
            "shrink-0 border-t border-line/60",
            collapsed ? "flex flex-col items-center gap-1 px-1.5 py-1.5" : "px-1.5 py-1.5",
          )}
        >
          {!collapsed && (
            <button
              type="button"
              data-testid="workspace-menu-toggle"
              aria-expanded={!workspaceMenuCollapsed}
              onClick={toggleWorkspaceMenu}
              className="mb-0.5 flex w-full items-center gap-1 rounded-[6px] px-1.5 py-1 text-left text-11 font-medium text-fg-subtle transition-colors duration-[120ms] hover:bg-fg/[0.055] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
            >
              <ChevronDown
                size={11}
                className={cn(
                  "shrink-0 transition-transform duration-[140ms]",
                  workspaceMenuCollapsed && "-rotate-90",
                )}
              />
              <span className="min-w-0 flex-1 truncate">{t("工作区")}</span>
              {workspaceMenuCollapsed && pendingChanges > 0 && (
                <span className="shrink-0 rounded-full bg-warning/15 px-1.5 py-0.5 text-10 leading-none tabular-nums text-warning">
                  {pendingChanges}
                </span>
              )}
              {workspaceMenuCollapsed && logLive && pendingChanges === 0 && (
                <span className="size-1.5 shrink-0 rounded-full bg-success" aria-hidden="true" />
              )}
            </button>
          )}
          {(collapsed || !workspaceMenuCollapsed) && (
            <div className={collapsed ? "flex flex-col items-center gap-1" : "space-y-0.5"}>
              {WORKSPACE_SHORTCUTS.map(({ id, label, icon: Icon }) => {
                const active = paneShown && !activePage && activePaneTab === id;
                const button = (
                  <button
                    key={id}
                    type="button"
                    data-testid={`rail-pane-${id}`}
                    aria-pressed={active}
                    aria-label={t(label)}
                    onClick={() => onOpenWorkspacePane(id)}
                    className={cn(
                      "relative transition-colors duration-[120ms] ease-out focus-visible:outline-2 focus-visible:outline-accent",
                      collapsed
                        ? "grid size-7 place-items-center rounded-[8px]"
                        : "flex w-full items-center gap-2 rounded-[6px] px-2 py-1.5 text-left text-12",
                      active
                        ? "bg-fg/[0.085] font-medium text-fg hover:bg-fg/[0.105]"
                        : "text-fg-muted hover:bg-fg/[0.055] hover:text-fg",
                    )}
                  >
                    <Icon size={collapsed ? 14 : 13} className="shrink-0" />
                    {!collapsed && <span className="min-w-0 flex-1 truncate">{t(label)}</span>}
                    {id === "logs" && logLive && (
                      <span
                        className={cn(
                          "rounded-full bg-success",
                          collapsed ? "absolute right-1 top-1 size-1.5" : "size-1.5 shrink-0",
                        )}
                        aria-hidden="true"
                      />
                    )}
                    {id === "changes" && pendingChanges > 0 && (
                      collapsed ? (
                        <span
                          className="absolute right-1 top-1 size-1.5 rounded-full bg-warning"
                          aria-hidden="true"
                        />
                      ) : (
                        <span className="shrink-0 rounded-full bg-warning/15 px-1.5 py-0.5 text-10 leading-none tabular-nums text-warning">
                          {pendingChanges}
                        </span>
                      )
                    )}
                  </button>
                );
                return collapsed ? (
                  <Tooltip key={id} label={t(label)} side="right" delay={140}>
                    {button}
                  </Tooltip>
                ) : (
                  button
                );
              })}
            </div>
          )}
        </div>
      )}

      {/*
       * 底部管理入口固定在最下方：任务列表单独滚动，入口永远可见。
       * 打开的是超能主内容区的页面，不离开当前对话。
       */}
      <nav
        className={cn(
          "shrink-0 border-t border-line/60",
          collapsed ? "flex flex-col items-center gap-1 px-1.5 py-2" : "space-y-0.5 p-1.5",
        )}
        aria-label={t("管理")}
      >
        {RAIL_PAGES.map(({ id, label, icon: Icon }) => {
          const active = activePage === id;
          const button = (
            <button
              key={id}
              type="button"
              data-testid={`rail-${id}`}
              aria-current={active ? "page" : undefined}
              aria-label={t(label)}
              onMouseDown={onPageMouseDown}
              onClick={() => onOpenPage?.(id)}
              className={cn(
                "transition-colors duration-[120ms] ease-out focus-visible:outline-2 focus-visible:outline-accent",
                collapsed
                  ? "grid size-7 place-items-center rounded-[8px]"
                  : "flex w-full items-center gap-2 rounded-[6px] px-2 py-1.5 text-left text-12",
                active
                  ? "bg-fg/[0.085] font-medium text-fg hover:bg-fg/[0.105]"
                  : "text-fg-muted hover:bg-fg/[0.055] hover:text-fg",
              )}
            >
              <Icon size={collapsed ? 14 : 13} className="shrink-0" />
              {!collapsed && <span className="min-w-0 flex-1 truncate">{t(label)}</span>}
            </button>
          );
          return collapsed ? (
            <Tooltip key={id} label={t(label)} side="right" delay={140}>
              {button}
            </Tooltip>
          ) : (
            button
          );
        })}
      </nav>

      <ContextMenu {...menu.props} title={t("对话")} />
    </aside>
  );
}

/** 侧栏只在"对话列表 / 当前标题"变化时才需要重渲染（流式回答不该带着它一起转）。 */
export const TaskSidebar = memo(TaskSidebarInner);
