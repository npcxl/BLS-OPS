import { memo, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Automation } from "@/api/work-automation";
import { AutomationMenu } from "./automation/AutomationMenu";
import { SecurityMenu } from "./security/SecurityMenu";
import type { Watch } from "@/api/security-center";
import {
  BrandChromeIcon,
  ChevronDown,
  Copy,
  CopyPlus,
  FileDiff,
  FileText,
  History,
  Sparkles,
  ListOrdered,
  ScrollText,
  Quote,
  FolderOpen,
  MoreHorizontal,
  Pencil,
  Pin,
  PinOff,
  Terminal,
  Trash2,
  X,
} from "@/components/icons";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { useExtremeStore, type WorkspacePane } from "@/stores/extreme-store";
import type { OutputStyle } from "./chat-context";
import { dayTime, previewSnippet } from "./format-time";
import { displayTitle, type ExtremeWorkspace } from "./workspace-history";
import type { WorkspaceAttention } from "./workspace-attention";
import { ServerFolderRow, TaskSectionHeading, useSectionFold, useServerFolds, type SidebarSection } from "./TaskSidebarGroups";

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
  { id: "browser", label: "内置浏览器", icon: BrandChromeIcon },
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

const ROW_STATUS = {
  waiting: { label: "待确认", className: "bg-warning" },
  question: { label: "待补充", className: "bg-warning" },
  upload_failed: { label: "上传失败", className: "bg-danger" },
  send_failed: { label: "发送失败", className: "bg-danger" },
  disconnected: { label: "连接中断", className: "bg-warning" },
  running: {
    label: "运行中",
    className: "border border-accent/35 border-t-accent animate-spin",
  },
  failed: { label: "失败", className: "bg-danger" },
  unread: { label: "有新结果", className: "bg-accent" },
} as const;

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
  reconnectServerId,
  unreadIds,
  outputStyle,
  onOutputStyleChange,
  hasContext,
  onClearCurrent,
  hidden = false,
  onShowChat,
  onOpenHistory,
  onOpenAutomations,
  automationJobs,
  automationOpen,
  securityOpen,
  securityWatches,
  onOpenSecurity,
  onNewOnDatabase,
  onNewOnServer,
  onOpenWorkspacePane,
  activePaneTab,
  paneShown = false,
  pendingChanges = 0,
  logLive = false,
  preview = false,
  onPreviewEnter,
  onPreviewLeave,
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
  /** 需要用户回到对话处理的状态。 */
  attentionById?: Record<string, WorkspaceAttention>;
  reconnectServerId?: string | null;
  /** 后台对话有新结果：小圆点，点开即清。 */
  unreadIds?: Set<string>;
  /** 当前会话的输出偏好（从底栏移到了会话菜单）。 */
  outputStyle: OutputStyle;
  onOutputStyleChange: (style: OutputStyle) => void;
  /** 当前会话是否有可清空的内容。 */
  hasContext: boolean;
  onClearCurrent?: () => void;
  hidden?: boolean;
  /** 正在管理页时点当前对话：回到聊天，不重新加载会话。 */
  onShowChat?: () => void;
  /** 打开历史任务与产物面板（反重力 Inbox / History 入口）。 */
  onOpenHistory?: () => void;
  onOpenAutomations?: (id: string | null) => void;
  automationJobs?: Automation[];
  automationOpen?: boolean;
  securityOpen?: boolean;
  securityWatches?: Watch[];
  onOpenSecurity?: (id: string | null) => void;
  /** 在指定服务器上直接新建一条任务。 */
  onNewOnDatabase?: (profileId: string, name: string) => void;
  onNewOnServer?: (serverId: string) => void;
  /** 快捷打开右侧工作区面板（终端 / 远程文件 / 实时日志 / 文件变更 / 浏览器）。 */
  onOpenWorkspacePane?: (tab: WorkspacePane) => void;
  activePaneTab?: WorkspacePane | null;
  paneShown?: boolean;
  pendingChanges?: number;
  logLive?: boolean;
  preview?: boolean;
  onPreviewEnter?: () => void;
  onPreviewLeave?: () => void;
}) {
  const { t } = useTranslation();
  const current = entries.find((entry) => entry.id === currentId);
  const [pinnedIds, setPinnedIds] = useState<Set<string>>(readPinnedTasks);
  const pinnedSection = useSectionFold("pinned");
  const taskSection = useSectionFold("tasks");
  const [taskFilter, setTaskFilter] = useState<TaskFilter>("all");
  const [workspaceMenuCollapsed, setWorkspaceMenuCollapsed] = useState(readWorkspaceMenuCollapsed);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [confirming, setConfirming] = useState<ExtremeWorkspace | null>(null);
  const [clearing, setClearing] = useState(false);
  const [blocked, setBlocked] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const renameSettledRef = useRef(false);
  const editingInitialRef = useRef<{
    id: string;
    customTitle: string;
    display: string;
  } | null>(null);
  const menu = useContextMenu();
  /* 左栏开合是所有对话共享的界面偏好。 */
  const railCollapsed = useExtremeStore((state) => state.railCollapsed);
  const collapsed = railCollapsed && !preview;
  const setRailCollapsed = useExtremeStore((state) => state.setRailCollapsed);

  // 开关位于外侧导航栏，收起时清除隐藏的筛选条件。
  useEffect(() => {
    if (railCollapsed) setTaskFilter("all");
  }, [railCollapsed]);

  const toggleWorkspaceMenu = () => {
    setWorkspaceMenuCollapsed((prev) => {
      const next = !prev;
      writeWorkspaceMenuCollapsed(next);
      return next;
    });
  };

  const togglePin = (id: string) => {
    if (!pinnedIds.has(id) && pinnedSection.folded) pinnedSection.change(false);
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

  const groupKey = (entry?: ExtremeWorkspace) => entry?.databaseProfileId
    ? `database:${entry.databaseProfileId}` : entry?.serverId ?? "unlinked";
  const subtitle = (entry: ExtremeWorkspace) => {
    if (entry.databaseProfileId) return entry.server;
    if (!entry.serverId) return t("未关联服务器");
    return duplicatedNames.has(entry.server) && entry.host
      ? `${entry.server} · ${entry.host}`
      : entry.server;
  };

  const rawTitleOf = (entry: ExtremeWorkspace) =>
    (entry.id === currentId ? currentTitle : displayTitle(entry)).trim();

  const titleOf = (entry: ExtremeWorkspace) => rawTitleOf(entry) || t("新任务");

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
  // 数量归零时保留用户选中的状态，只有主动收起侧栏才清除隐藏筛选。
  const effectiveTaskFilter = collapsed ? "all" : taskFilter;
  const showActive = activeCount > 0 || effectiveTaskFilter === "active";
  const showAttention = attentionCount > 0 || effectiveTaskFilter === "attention";
  const { folded: foldedServers, toggle: toggleServer } =
    useServerFolds(currentId, groupKey(current), effectiveTaskFilter);

  const visible = effectiveTaskFilter === "all"
    ? entries
    : entries.filter(({ id }) =>
        effectiveTaskFilter === "active"
          ? runningIds?.has(id)
          : attentionById?.[id] || unreadIds?.has(id),
      );

  const pinnedVisible = visible.filter((entry) => pinnedIds.has(entry.id));
  const unpinnedVisible = visible.filter((entry) => !pinnedIds.has(entry.id));

  const grouped = new Map<string, ExtremeWorkspace[]>();
  for (const entry of unpinnedVisible) {
    const key = groupKey(entry);
    grouped.set(key, [...(grouped.get(key) ?? []), entry]);
  }
  // 服务器分组按名称稳定排序（未关联放最后；同名服务器按最近活跃排前），避免不同服务器任务交替活动时整组上下互跳。
  const sortedGroups = [...grouped.entries()].sort(([keyA, groupA], [keyB, groupB]) => {
    if (keyA === "unlinked" && keyB !== "unlinked") return 1;
    if (keyB === "unlinked" && keyA !== "unlinked") return -1;
    const labelA = (groupA[0]?.server || keyA).toLowerCase();
    const labelB = (groupB[0]?.server || keyB).toLowerCase();
    return (
      labelA.localeCompare(labelB, "en", { numeric: true }) ||
      (groupB[0]?.updatedAt || 0) - (groupA[0]?.updatedAt || 0) ||
      keyA.localeCompare(keyB, "en", { numeric: true })
    );
  });
  const rows: (
    | { kind: "section"; section: SidebarSection }
    | { kind: "group"; key: string; entry: ExtremeWorkspace }
    | { kind: "entry"; entry: ExtremeWorkspace; pinned: boolean }
  )[] = [];
  if (pinnedVisible.length) {
    if (!collapsed) rows.push({ kind: "section", section: "pinned" });
    if (!pinnedSection.folded) {
      rows.push(...pinnedVisible.map((entry) => ({ kind: "entry" as const, entry, pinned: true })));
    }
  }
  if (!collapsed) rows.push({ kind: "section", section: "tasks" });
  if (!taskSection.folded) {
    for (const [key, group] of sortedGroups) {
      if (!collapsed) rows.push({ kind: "group", key, entry: group[0] });
      if (collapsed || !foldedServers.has(key)) {
        rows.push(...group.map((entry) => ({ kind: "entry" as const, entry, pinned: false })));
      }
    }
  }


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
    const profileId = entry.databaseProfileId;
    if (profileId && onNewOnDatabase) {
      quickItems.push({
        id: "new-on-database", label: t("在此数据库新建任务"), icon: CopyPlus, disabled: busy,
        onSelect: () => onNewOnDatabase(profileId, entry.server),
      });
    } else if (entry.serverId && onNewOnServer) {
      const targetServerId = entry.serverId;
      quickItems.push({
        id: "new-on-server",
        label: t("在此服务器新建任务"),
        icon: CopyPlus,
        disabled: busy,
        onSelect: () => onNewOnServer(targetServerId),
      });
    }
    if (onOpenHistory && !profileId) {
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
      if (!profileId) base.push({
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
      className={cn("extreme-core-task-rail extreme-core-frosted shrink-0 flex-col overflow-hidden", (hidden || collapsed) ? "hidden" : "flex")}
      hidden={hidden || collapsed}
      data-collapsed={collapsed ? "true" : "false"}
      data-floating={preview ? "true" : undefined}
      onPointerEnter={preview ? onPreviewEnter : undefined}
      onPointerLeave={preview ? onPreviewLeave : undefined}
      aria-label={t("任务")}
    >
      {!collapsed && (
        <>
          <div className="flex shrink-0 items-center px-2 pb-3 pt-4">
            <button
              type="button"
              onClick={onNew}
              disabled={busy}
              className="group flex h-9 min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-lg px-2 text-left text-[16px] font-semibold text-fg transition-colors hover:bg-surface-hover active:bg-fg/[0.085] focus-visible:outline-2 focus-visible:outline-accent disabled:cursor-not-allowed disabled:opacity-45 max-[561px]:gap-1 max-[561px]:px-1 max-[561px]:text-13"
            >
              <span className="truncate">{t("新聊天")}</span>
              <Pencil size={16} className="shrink-0 text-fg-muted transition-colors group-hover:text-fg" />
            </button>
          </div>
          {onOpenAutomations && <AutomationMenu jobs={automationJobs ?? []} open={!!automationOpen}
            onSelect={onOpenAutomations} />}
          {onOpenSecurity && <SecurityMenu watches={securityWatches ?? []} open={!!securityOpen}
            onSelect={onOpenSecurity} />}
          {(showActive || showAttention) && (
            <div className="flex shrink-0 px-2 pb-2">
              <div
                className="inline-flex flex-wrap items-center gap-0.5 rounded-[7px] bg-fg/[0.04] p-0.5"
                role="group"
                aria-label={t("任务状态筛选")}
              >
                {(
                  [
                    ["all", t("全部"), entries.length],
                    ...(showActive ? [["active", t("运行中"), activeCount] as const] : []),
                    ...(showAttention ? [["attention", t("待关注"), attentionCount] as const] : []),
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
        </>
      )}

      {!collapsed && current && current.folders.length > 0 && (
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
          collapsed ? "flex flex-col items-center gap-0.5 py-1" : "px-1.5 pb-3",
        )}
        role="listbox"
        aria-label={t("任务")}
      >
        {visible.length === 0 && effectiveTaskFilter !== "all" && (
          <li role="status" className="px-3 py-4 text-center text-11 text-fg-subtle">
            {t(effectiveTaskFilter === "active" ? "暂无运行中的任务" : "暂无待关注的任务")}
          </li>
        )}
        {rows.map((row) => {
          if (row.kind === "section") {
            return (
              <TaskSectionHeading
                key={row.section}
                section={row.section}
                fold={row.section === "pinned" ? pinnedSection : taskSection}
              />
            );
          }
          if (row.kind === "group") {
            const id = row.entry.serverId;
            const profileId = row.entry.databaseProfileId;
            return (
              <ServerFolderRow
                key={`group-${row.key}`}
                label={subtitle(row.entry)}
                expanded={!foldedServers.has(row.key)}
                onToggle={() => toggleServer(row.key)}
                reconnecting={Boolean(id && id === reconnectServerId)}
                database={Boolean(profileId)}
                engine={row.entry.databaseEngine}
                onNew={profileId && onNewOnDatabase
                  ? () => onNewOnDatabase(profileId, row.entry.server)
                  : id && onNewOnServer ? () => onNewOnServer(id) : undefined}
                busy={busy}
              />
            );
          }
          const entry = row.entry;
          const isPinned = row.pinned;
          const active = !automationOpen && !securityOpen && entry.id === currentId;
          const title = titleOf(entry);
          const serverLabel = subtitle(entry);
          const running = runningIds?.has(entry.id);
          const reason = attentionById?.[entry.id];
          const attention = running && reason === "failed" ? undefined : reason;
          const status = attention ?? (running ? "running" : unreadIds?.has(entry.id) ? "unread" : null);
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
              <li key={entry.id} className="px-0.5 py-px">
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
                  className="block h-9 w-full rounded-md border border-line bg-surface-2 px-1.5 text-12 text-fg outline-none focus:border-accent"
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
                      if (!active || attention) onOpen(entry.id);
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
            <li key={entry.id} className="group relative py-px">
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
                  if (!active || attention) onOpen(entry.id);
                  else onShowChat?.();
                }}
                onDoubleClick={(event) => {
                  event.preventDefault();
                  startRename(entry);
                }}
                onContextMenu={menu.onContextMenu(() => items(entry))}
                className={cn(
                  "extreme-core-task-item grid h-9 w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-2 rounded-lg pr-7 text-left focus-visible:outline-2 focus-visible:outline-accent",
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
                {attention ? (
                  <span className="flex items-center gap-1 whitespace-nowrap text-10 text-fg-muted" aria-hidden="true">
                    {statusMark}{statusLabel}
                  </span>
                ) : (
                  <span className="grid size-3 place-items-center">{statusMark}</span>
                )}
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
                const active = paneShown && activePaneTab === id;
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

      <ContextMenu {...menu.props} title={t("对话")} />
    </aside>
  );
}

/** 侧栏只在"对话列表 / 当前标题"变化时才需要重渲染（流式回答不该带着它一起转）。 */
export const TaskSidebar = memo(TaskSidebarInner);
