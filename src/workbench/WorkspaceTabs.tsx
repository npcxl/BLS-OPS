import { useEffect, useRef } from "react";
import {
  Activity,
  Columns2,
  CommandCenterIcon,
  FileDescriptionIcon,
  GearIcon,
  House,
  Plus,
  RocketIcon,
  Rows2,
  Server,
  SparklesIcon,
  SquareMinus,
  Stack3Icon,
  Table2,
  TerminalIcon,
  UnorderedListIcon,
  WorldIcon,
  X,
  XCircle,
  type IconComponent,
} from "@/components/icons";
import { ContextMenu, useContextMenu } from "@/components/ui/context-menu";
import { useTranslation } from "react-i18next";
import { useDatabaseStore } from "@/stores/database-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { cn } from "@/lib/cn";
import type { NavModule, WorkbenchPane, WorkspaceTab, WorkspaceTabType } from "@/workbench/types";
import { DbEngineIcon } from "@/workbench/views/database/DbEngineIcon";

/** 页签图标 = 左侧菜单同一套（its-hover），保证"页签和菜单图标一致"。 */
type TabIcon = IconComponent | typeof TerminalIcon;

const MODULE_ICONS: Record<NavModule, TabIcon> = {
  ssh: TerminalIcon,
  servers: Server,
  services: WorldIcon,
  logs: FileDescriptionIcon,
  projects: Stack3Icon,
  commands: CommandCenterIcon,
  database: Table2,
  deploy: RocketIcon,
  tasks: UnorderedListIcon,
  ai: SparklesIcon,
  settings: GearIcon,
};

/**
 * 每种标签页的图标。用 `Record` 而不是 `Partial` + 兜底：
 * 新增 tab 类型时这里漏配会直接编译失败，而不是静默回退成终端图标
 * （数据库标签就曾因此显示成 `>_`）。
 */
const TAB_ICONS: Record<WorkspaceTabType, TabIcon> = {
  home: House,
  // `module` 真实图标由 `tab.module` 决定，这里只是缺省值。
  module: GearIcon,
  terminal: TerminalIcon,
  server: Server,
  // 监控不在左侧菜单里，用 lucide Activity。
  monitor: Activity,
  service: WorldIcon,
  logs: FileDescriptionIcon,
  project: Stack3Icon,
  command_center: CommandCenterIcon,
  workflow: UnorderedListIcon,
  deployment: RocketIcon,
  // 真实渲染按引擎取品牌图标（见下方 DbEngineIcon）；这里只作拿不到引擎时的兜底。
  database: Table2,
};

export function tabIcon(tab: WorkspaceTab): TabIcon {
  if (tab.type === "module") {
    return tab.module ? MODULE_ICONS[tab.module] : GearIcon;
  }
  return TAB_ICONS[tab.type];
}

/**
 * Per-pane tab strip — spec §10, §12.
 */
export function WorkspaceTabs({
  pane,
  focused = true,
  split = false,
}: {
  pane: WorkbenchPane;
  focused?: boolean;
  split?: boolean;
}) {
  const { t } = useTranslation();
  const setActiveTab = useWorkbenchStore((s) => s.setActiveTab);
  const closeTab = useWorkbenchStore((s) => s.closeTab);
  const closeOtherTabs = useWorkbenchStore((s) => s.closeOtherTabs);
  const closeAllTabs = useWorkbenchStore((s) => s.closeAllTabs);
  const splitPane = useWorkbenchStore((s) => s.splitPane);
  const openTab = useWorkbenchStore((s) => s.openTab);
  // 数据库标签的图标/标题按连接配置实时取值，而不是在开标签时存快照 —— 改名或
  // 换引擎后标签不用重开也会跟着变。
  const dbProfiles = useDatabaseStore((s) => s.profiles);

  const menu = useContextMenu();
  const tabStripRef = useRef<HTMLDivElement>(null);

  // Keep the active tab visible when a new tab is opened or the active pane changes.
  useEffect(() => {
    const strip = tabStripRef.current;
    if (!strip) return;
    const activeTab = strip.querySelector<HTMLElement>('[aria-selected="true"]');
    activeTab?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [pane.activeTabId, pane.tabs.length]);

  // Translate vertical wheel / trackpad horizontal gesture into horizontal
  // scroll so the strip scrolls even when its scrollbar is intentionally hidden.
  const onWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    if (el.scrollWidth <= el.clientWidth) return;
    // Trackpads emit deltaX for sideways swipes; mouse wheels emit deltaY.
    const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    if (delta === 0) return;
    e.preventDefault();
    el.scrollLeft += delta;
  };

  // Drag-to-scroll: grab the strip and fling it sideways. Uses document-level
  // listeners (NOT setPointerCapture, which would hijack the whole pointer
  // route and can leave the terminal unable to receive focus/keystrokes).
  const dragRef = useRef<{ el: HTMLDivElement; startX: number; startLeft: number; moved: boolean } | null>(null);
  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const el = e.currentTarget;
    if (el.scrollWidth <= el.clientWidth) return;
    dragRef.current = { el, startX: e.clientX, startLeft: el.scrollLeft, moved: false };
  };
  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag) return;
      const dx = e.clientX - drag.startX;
      if (Math.abs(dx) > 2) drag.moved = true;
      drag.el.scrollLeft = drag.startLeft - dx;
    };
    const onUp = () => {
      const drag = dragRef.current;
      if (!drag) return;
      const moved = drag.moved;
      dragRef.current = null;
      // Suppress the click that follows a drag so we don't switch tabs.
      if (moved) {
        const target = drag.el;
        const swallow = (ev: Event) => {
          ev.stopPropagation();
          ev.preventDefault();
          target.removeEventListener("click", swallow, true);
        };
        target.addEventListener("click", swallow, true);
      }
    };
    document.addEventListener("pointermove", onMove);
    document.addEventListener("pointerup", onUp);
    return () => {
      document.removeEventListener("pointermove", onMove);
      document.removeEventListener("pointerup", onUp);
    };
  }, []);

  const tabMenu = (tab: WorkspaceTab) =>
    menu.onContextMenu(() => [
      { id: "close", label: t("Close"), icon: X, onSelect: () => closeTab(pane.id, tab.id) },
      {
        id: "close-others",
        label: t("Close other tabs"),
        icon: SquareMinus,
        disabled: pane.tabs.length <= 1,
        onSelect: () => closeOtherTabs(pane.id, tab.id),
      },
      {
        id: "close-all",
        label: t("Close all tabs"),
        icon: XCircle,
        disabled: pane.tabs.length <= 1,
        onSelect: () => closeAllTabs(pane.id),
      },
      { id: "sep-1", separator: true },
      { id: "split-v", label: t("Split right"), icon: Columns2, onSelect: () => splitPane(pane.id, "horizontal") },
      { id: "split-h", label: t("Split down"), icon: Rows2, onSelect: () => splitPane(pane.id, "vertical") },
    ]);

  return (
    <div
      className={cn(
        "flex h-[var(--page-toolbar-height)] shrink-0 items-center gap-1.5 border-b border-line px-[var(--page-inline)] transition-colors",
        split && !focused ? "bg-fg/[0.02]" : "bg-transparent",
      )}
    >
      <div
        ref={tabStripRef}
        role="tablist"
        aria-label={t("Workspace tabs")}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto overscroll-x-contain [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
      >
        {pane.tabs.map((tab) => {
          const active = tab.id === pane.activeTabId;
          const Icon = tabIcon(tab);
          const dbProfile =
            tab.type === "database" && tab.profileId
              ? dbProfiles.find((item) => item.id === tab.profileId)
              : undefined;
          // tab.title 可能是 i18n key（store 的 "Home"/"New Terminal"/模块名），
          // 也可能是动态文案（服务器名）——t() 未命中时原样返回，两边都安全。
          // 数据库标签用户填的是什么名字就显示什么，改名后这里也会跟着变。
          const label = dbProfile ? dbProfile.name : t(tab.title);
          return (
            <div
              key={tab.id}
              id={`work-tab-${pane.id}-${tab.id}`}
              role="tab"
              aria-selected={active}
              aria-controls={`work-panel-${pane.id}-${tab.id}`}
              tabIndex={active ? 0 : -1}
              title={tab.subtitle ? `${label} · ${tab.subtitle}` : label}
              className={cn(
                "group relative flex h-[26px] max-w-[200px] shrink-0 cursor-pointer items-center gap-1.5 rounded-control px-2.5 text-11 select-none outline-none transition-colors duration-150",
                active
                  ? split && !focused
                    ? "bg-fg/[0.055] font-medium text-fg-muted"
                    : "bg-fg/[0.09] font-medium text-fg"
                  : "text-fg-muted hover:bg-fg/[0.055] hover:text-fg",
              )}
              onClick={() => setActiveTab(pane.id, tab.id)}
              onKeyDown={(event) => {
                if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
                event.preventDefault();
                const index = pane.tabs.findIndex((item) => item.id === tab.id);
                const nextIndex =
                  event.key === "Home"
                    ? 0
                    : event.key === "End"
                      ? pane.tabs.length - 1
                      : (index + (event.key === "ArrowRight" ? 1 : -1) + pane.tabs.length) % pane.tabs.length;
                const next = pane.tabs[nextIndex];
                if (!next) return;
                setActiveTab(pane.id, next.id);
                document.getElementById(`work-tab-${pane.id}-${next.id}`)?.focus();
              }}
              onAuxClick={(e) => {
                if (e.button === 1) closeTab(pane.id, tab.id);
              }}
              onContextMenu={tabMenu(tab)}
            >
              {dbProfile ? (
                <DbEngineIcon engine={dbProfile.engine} connected size={13} />
              ) : (
                <Icon size={13} className="shrink-0 opacity-80" />
              )}
              <span className="truncate">{label}</span>
              {tab.dirty && (
                <span
                  role="img"
                  aria-label={t("Unsaved changes")}
                  title={t("Unsaved changes")}
                  className="h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
                />
              )}
              <button
                type="button"
                aria-label={t("Close {{title}}", { title: label })}
                className={cn(
                  "ml-0.5 shrink-0 rounded-badge p-0.5 text-fg-subtle transition-colors hover:bg-fg/10 hover:text-fg focus-visible:opacity-100",
                  active ? "opacity-70 group-hover:opacity-100" : "opacity-0 group-hover:opacity-100",
                )}
                onClick={(e) => {
                  e.stopPropagation();
                  closeTab(pane.id, tab.id);
                }}
              >
                <X size={12} />
              </button>
            </div>
          );
        })}
      </div>
      <button
        type="button"
        aria-label={t("New terminal tab")}
        title={t("New terminal tab")}
        className="flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-control text-fg-subtle transition-colors hover:bg-fg/[0.08] hover:text-fg"
        onClick={() => openTab({ id: crypto.randomUUID(), type: "terminal", title: t("New Terminal") })}
      >
        <Plus size={14} />
      </button>

      <ContextMenu {...menu.props} />
    </div>
  );
}
