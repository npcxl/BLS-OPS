import { memo, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  Folder,
  FolderInput,
  Pencil,
  Plug,
  ScrollText,
  Sparkles,
  SquareCheckBig,
  Star,
  Trash2,
} from "@/components/icons";
import type { ServerGroupRecord, ServerRecord } from "@/api/types/servers";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { cn } from "@/lib/cn";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { enterExtremeForServer } from "@/workbench/views/terminal/extreme-core/enter-extreme";
import { UNGROUPED_LABEL } from "./sections";
import type { ManageKind } from "./use-server-list";

export interface ServerRowProps {
  server: ServerRecord;
  /** All groups, so the context menu can offer "移动到分组". */
  groups: ServerGroupRecord[];
  /** Primary action: row click. Meaning depends on the sidebar's module. */
  onOpen: (server: ServerRecord) => void;
  onEdit: (server: ServerRecord) => void;
  onDelete: (server: ServerRecord) => void;
  onToggleFavorite: (server: ServerRecord) => void;
  onMoveToGroup: (server: ServerRecord, groupId: string | null) => void;
  /** 这台机器正开在右边的标签里：行保持一层选中底色，一眼能认出"现在在哪台"。 */
  active?: boolean;
}

/**
 * One server line: name, target, favorite star and the shared context menu.
 *
 * The star is a *sibling* of the open button and stops propagation, so
 * starring a server never also opens a session on it — the two used to share a
 * hit area, which made the favorite toggle unusable.
 */
export const ServerRow = memo(function ServerRow({
  server,
  groups,
  onOpen,
  onEdit,
  onDelete,
  onToggleFavorite,
  onMoveToGroup,
  active = false,
}: ServerRowProps) {
  const { t } = useTranslation();
  const menu = useContextMenu();
  const openTab = useWorkbenchStore((s) => s.openTab);
  const openOrFocusServerTab = useWorkbenchStore((s) => s.openOrFocusServerTab);
  /**
   * 右键按住的行要留底色。
   *
   * 页面内菜单能看 `menu.props.open`，但桌面窗口菜单（Tauri）不进这个 state，
   * 所以右键那一刻自己记一笔，下一次左键 / Esc 再撤掉 —— 否则用户在原生菜单
   * 里点「打开终端」时，根本看不出自己是右键了哪一行。
   */
  const [rightHeld, setRightHeld] = useState(false);

  useEffect(() => {
    if (!rightHeld) return undefined;
    const clear = () => setRightHeld(false);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") clear();
    };
    window.addEventListener("pointerdown", clear, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [rightHeld]);

  const openTerminal = () =>
    openOrFocusServerTab({
      id: crypto.randomUUID(),
      type: "terminal",
      title: server.name,
      subtitle: `${server.host}:${server.port}`,
      serverId: server.id,
      sessionId: crypto.randomUUID(),
    });

  // Monitoring and the P3 modules each get their own tab and session: they run
  // read-only exec channels and must not disturb an open shell.
  const openMonitor = () =>
    openTab({
      id: crypto.randomUUID(),
      type: "monitor",
      title: server.name,
      subtitle: `${server.host}:${server.port}`,
      serverId: server.id,
      sessionId: crypto.randomUUID(),
    });

  const openManage = (kind: ManageKind) =>
    openTab({
      id: crypto.randomUUID(),
      type: kind,
      title: server.name,
      subtitle: `${server.host}:${server.port}`,
      serverId: server.id,
      sessionId: crypto.randomUUID(),
    });

  const favoriteLabel = server.favorite ? t("Unfavorite") : t("Favorite");
  const favoriteAriaLabel = server.favorite
    ? t("Unfavorite {{name}}", { name: server.name })
    : t("Favorite {{name}}", { name: server.name });

  const items: ContextMenuItem[] = [
    { id: "connect", label: t("Open terminal"), icon: Plug, onSelect: openTerminal },
    { id: "extreme", label: t("在超能模式中打开"), icon: Sparkles, onSelect: () => void enterExtremeForServer(server) },
    { id: "monitor", label: t("Open monitor"), icon: Activity, onSelect: openMonitor },
    { id: "sep-manage", separator: true },
    {
      id: "services",
      label: t("Service manager"),
      icon: SquareCheckBig,
      onSelect: () => openManage("service"),
    },
    { id: "logs", label: t("Log center"), icon: ScrollText, onSelect: () => openManage("logs") },
    { id: "sep-fav", separator: true },
    {
      id: "favorite",
      label: favoriteLabel,
      icon: Star,
      onSelect: () => onToggleFavorite(server),
    },
    {
      id: "move",
      label: t("Move to group"),
      icon: FolderInput,
      // A dedicated command instead of the full edit dialog: moving is the
      // common case and should not require a form round-trip.
      children: [
        {
          id: "move-ungrouped",
          label: t(UNGROUPED_LABEL),
          icon: Folder,
          hint: server.group_id ? undefined : t("Current"),
          onSelect: () => onMoveToGroup(server, null),
        },
        ...groups.map((group) => ({
          id: `move-${group.id}`,
          label: group.name,
          icon: Folder,
          hint: server.group_id === group.id ? t("Current") : undefined,
          onSelect: () => onMoveToGroup(server, group.id),
        })),
      ],
    },
    { id: "edit", label: t("Edit server"), icon: Pencil, onSelect: () => onEdit(server) },
    { id: "sep-delete", separator: true },
    { id: "delete", label: t("Delete server"), icon: Trash2, danger: true, onSelect: () => onDelete(server) },
  ];

  const rowMenu = menu.onContextMenu(() => items);

  return (
    <div
      data-testid={`server-row-${server.id}`}
      aria-selected={active}
      data-menu-open={menu.props.open || rightHeld ? "true" : undefined}
      className="page-tree-row group/row w-full"
      onContextMenu={(event) => {
        setRightHeld(true);
        rowMenu(event);
      }}
    >
      <button
        type="button"
        data-testid={`server-open-${server.id}`}
        data-server-row-open
        className="flex min-w-0 flex-1 flex-col gap-0.5 rounded-[6px] py-1.5 pl-3 text-left outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent/50"
        onClick={() => onOpen(server)}
        onKeyDown={(event) => {
          // Same arrow-key traversal as the database tree: rows are one list,
          // even when they are split across favorite/group sections.
          if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
          const root =
            event.currentTarget.closest<HTMLElement>("[data-server-list]") ?? document;
          const rows = Array.from(
            root.querySelectorAll<HTMLButtonElement>("[data-server-row-open]"),
          );
          if (rows.length === 0) return;
          event.preventDefault();
          const index = rows.indexOf(event.currentTarget);
          const nextIndex =
            event.key === "Home"
              ? 0
              : event.key === "End"
                ? rows.length - 1
                : event.key === "ArrowDown"
                  ? Math.min(rows.length - 1, index + 1)
                  : Math.max(0, index - 1);
          rows[nextIndex]?.focus();
        }}
      >
        <span className="flex items-center gap-1.5">
          <span className="truncate text-12 font-medium text-fg">{server.name}</span>
          {server.proxy_jump_id && (
            <span className="shrink-0 rounded-[6px] bg-fg/[0.06] px-1.5 py-px text-10 text-fg-subtle">
              {t("Jump")}
            </span>
          )}
        </span>
        <span className="truncate text-11 text-fg-subtle">
          {server.username}@{server.host}:{server.port}
        </span>
      </button>

      <button
        type="button"
        data-testid={`server-favorite-${server.id}`}
        aria-label={favoriteAriaLabel}
        aria-pressed={server.favorite}
        title={favoriteLabel}
        className={cn(
          "shrink-0 rounded p-1 transition-opacity duration-150",
          server.favorite
            ? "text-warning opacity-100"
            : "text-fg-subtle opacity-0 group-hover/row:opacity-100",
        )}
        onClick={(event) => {
          // Without this the click also bubbles into the row's own handlers.
          event.stopPropagation();
          onToggleFavorite(server);
        }}
      >
        <Star size={14} strokeWidth={1.75} fill={server.favorite ? "currentColor" : "none"} />
      </button>

      <ContextMenu {...menu.props} title={server.name} />
    </div>
  );
});
