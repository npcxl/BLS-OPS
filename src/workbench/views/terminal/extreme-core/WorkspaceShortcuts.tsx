import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  BrandChromeIcon, ChevronDown, FileDiff, FolderOpen, ScrollText, Terminal,
} from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import type { WorkspacePane } from "@/stores/extreme-store";
import type { DatabaseTab } from "./database-workspace";
import { databaseTabs } from "./database-tabs";

/** 「工作区」快捷菜单折叠状态。 */
const WORKSPACE_MENU_COLLAPSED_KEY = "bls-ops.extreme-workspace-menu-collapsed.v1";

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

export interface DatabaseMenu {
  tab: DatabaseTab;
  redis: boolean;
  listening: boolean;
  open: (tab: DatabaseTab) => void;
}

/** 同一组工作区入口，按当前任务绑定对应的右栏操作。 */
export function WorkspaceShortcuts({
  collapsed, paneShown, onOpenWorkspacePane, activePaneTab, pendingChanges, logLive, database,
}: {
  collapsed: boolean;
  paneShown: boolean;
  onOpenWorkspacePane?: (tab: WorkspacePane) => void;
  activePaneTab?: WorkspacePane | null;
  pendingChanges: number;
  logLive: boolean;
  database?: DatabaseMenu;
}) {
  const { t } = useTranslation();
  const [workspaceMenuCollapsed, setWorkspaceMenuCollapsed] = useState(readWorkspaceMenuCollapsed);
  const toggleWorkspaceMenu = () => {
    setWorkspaceMenuCollapsed((prev) => {
      const next = !prev;
      writeWorkspaceMenuCollapsed(next);
      return next;
    });
  };

  if (!database && !onOpenWorkspacePane) return null;
  const items = database
    ? databaseTabs(database.redis).map(({ id, icon, shortcut }) => ({
        id, icon, label: shortcut, open: () => database.open(id),
      }))
    : WORKSPACE_SHORTCUTS.map(item => ({ ...item, open: () => onOpenWorkspacePane?.(item.id) }));
  const activeId = database?.tab ?? activePaneTab;
  const liveId = database ? "monitor" : "logs";
  const live = database?.listening ?? logLive;
  return (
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
          {workspaceMenuCollapsed && live && pendingChanges === 0 && (
            <span className="size-1.5 shrink-0 rounded-full bg-success" aria-hidden="true" />
          )}
        </button>
      )}
      {(collapsed || !workspaceMenuCollapsed) && (
        <div className={collapsed ? "flex flex-col items-center gap-1" : "space-y-0.5"}>
          {items.map(({ id, label, icon: Icon, open }) => {
            const active = paneShown && activeId === id;
            const button = (
              <button
                key={id}
                type="button"
                data-testid={`rail-pane-${id}`}
                aria-pressed={active}
                aria-label={t(label)}
                onClick={open}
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
                {id === liveId && live && (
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
  );
}
