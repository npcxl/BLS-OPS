import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight, ChevronsLeft, FolderPlus, Plus, RefreshCw, Star } from "@/components/icons";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { IconButton } from "@/components/ui/mac-button";
import { EmptyState } from "@/components/ui/empty-state";
import { ErrorState } from "@/components/ui/error-state";
import { LoadingState } from "@/components/ui/loading";
import { ErrorText } from "@/components/ui/modal";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { cn } from "@/lib/cn";
import { useDomainStore } from "@/stores/domain-store";
import { openNewServerTab } from "./open-server-setup";
import { useWorkbenchStore } from "@/stores/workbench-store";
import type { ServerGroupRecord, ServerRecord } from "@/api/types/servers";
import { NewGroupInput } from "./NewGroupInput";
import { SectionTitle } from "./SectionTitle";
import { ServerForm } from "./ServerForm";
import { ServerGroupSectionView } from "./ServerGroupSection";
import { ServerRow } from "./ServerRow";
import { serverSectionsInOrder } from "./sections";
import { useServerListActions, useServerSections } from "./use-server-list";

/**
 * The whole server list — favorites, groups, 未分组, plus the group CRUD and
 * the context-menu actions. Every sidebar renders this.
 *
 * A sidebar is responsible for exactly two things: the title, and what happens
 * when a server is clicked (see `onOpenServer`). Everything else — ordering,
 * favorites, groups, moving, renaming, deleting — lives here once, so the
 * terminal rail and the 项目 / 服务 / 日志 rails cannot drift apart again.
 */
export function ServerListTree({
  title,
  onOpenServer,
}: {
  title: string;
  /** Primary row action. The sidebar decides which module it targets. */
  onOpenServer: (server: ServerRecord) => void;
}) {
  const servers = useDomainStore((s) => s.servers);
  const groups = useDomainStore((s) => s.groups);
  const removeServer = useDomainStore((s) => s.deleteServer);
  const setSidebarCollapsed = useWorkbenchStore((s) => s.setSidebarCollapsed);
  /**
   * 右边当前聚焦分屏里打开的那台机器。分屏后 `rootPane.tabs` 为空，必须递归找到
   * `focusedPaneId`（或首个叶子分屏）的活动标签，否则分屏后侧栏高亮会消失。
   */
  const activeServerId = useWorkbenchStore((s) => {
    const findLeaf = (pane: typeof s.rootPane): typeof s.rootPane | null => {
      if (!pane.children?.length) return pane.id === s.focusedPaneId ? pane : null;
      for (const child of pane.children) {
        const hit = findLeaf(child);
        if (hit) return hit;
      }
      return null;
    };
    const firstLeaf = (pane: typeof s.rootPane): typeof s.rootPane =>
      pane.children?.length ? firstLeaf(pane.children[0]) : pane;
    const pane = findLeaf(s.rootPane) ?? firstLeaf(s.rootPane);
    const active = pane.tabs.find((tab) => tab.id === pane.activeTabId);
    return active?.serverId ?? null;
  });
  const { t } = useTranslation();

  const sections = useServerSections();
  const { error, setError, clearError, refresh, toggleFavorite, moveToGroup, createGroup, renameGroup, deleteGroup } =
    useServerListActions();

  const [loading, setLoading] = useState(true);
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [favoritesFolded, setFavoritesFolded] = useState(false);
  const [renamingGroupId, setRenamingGroupId] = useState<string | null>(null);
  const [creatingGroup, setCreatingGroup] = useState(false);
  const [editing, setEditing] = useState<ServerRecord | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ServerRecord | null>(null);
  const [groupDeleteTarget, setGroupDeleteTarget] = useState<ServerGroupRecord | null>(null);
  /** Right-click on blank list area — mirrors the header icon row. */
  const backgroundMenu = useContextMenu();

  const load = useCallback(async () => {
    setLoading(true);
    try {
      // Servers and groups together: the sections are built from both, so
      // refreshing only one leaves stale buckets on screen.
      await refresh();
    } finally {
      setLoading(false);
    }
  }, [refresh]);

  useEffect(() => {
    void load();
  }, [load]);

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    const target = deleteTarget;
    try {
      await removeServer(target.id);
      setDeleteTarget(null);
      clearError();
    } catch (cause) {
      setError(cause);
    }
  };

  const sectionsInOrder = serverSectionsInOrder(sections);

  /**
   * The header actions, defined once. They are rendered twice — as the icon
   * row and as the background context menu — so the two can never disagree,
   * and the menu stays reachable once the list is long enough that the header
   * has scrolled out of view.
   */
  const headerActions: ContextMenuItem[] = [
    { id: "refresh", label: t("Refresh servers"), icon: RefreshCw, onSelect: () => void load() },
    {
      id: "add-server",
      label: t("Add server"),
      icon: Plus,
      onSelect: openNewServerTab,
    },
    { id: "add-group", label: t("New group"), icon: FolderPlus, onSelect: () => setCreatingGroup(true) },
    {
      id: "collapse",
      label: t("Collapse sidebar"),
      icon: ChevronsLeft,
      onSelect: () => setSidebarCollapsed(true),
    },
  ];

  return (
    // min-h-full：即使列表内容很短，根容器也占满侧栏可滚动区整列 ——
    // 右键菜单因此覆盖"整列"的空白，而不是只覆盖标题+列表那个内容盒子。
    // 行级菜单自己 stopPropagation，行上右键仍走行菜单（见 ServerRow）。
    <div
      className="flex min-h-full flex-col gap-1 pb-3"
      data-testid="server-list-tree"
      data-server-list
      onContextMenu={backgroundMenu.onContextMenu(() => headerActions)}
    >
      <div className="pt-1">
        <SectionTitle
          actions={
            <div className="flex items-center gap-0.5">
              <IconButton
                icon={RefreshCw}
                size="xs"
                className="h-6 w-6 px-0"
                aria-label={t("Refresh servers")}
                tip={t("Refresh servers")}
                onClick={() => void load()}
              />
              <IconButton
                icon={ChevronsLeft}
                size="xs"
                className="h-6 w-6 px-0"
                aria-label={t("Collapse sidebar")}
                tip={t("Collapse sidebar")}
                onClick={() => setSidebarCollapsed(true)}
              />
              <IconButton
                icon={Plus}
                size="xs"
                className="h-6 w-6 px-0"
                aria-label={t("Add server")}
                tip={t("Add server")}
                onClick={openNewServerTab}
              />
              <IconButton
                icon={FolderPlus}
                size="xs"
                className="h-6 w-6 px-0"
                aria-label={t("New group")}
                tip={t("New group")}
                onClick={() => setCreatingGroup(true)}
              />
            </div>
          }
        >
          {title}
        </SectionTitle>

        {loading ? (
          <LoadingState className="px-2.5 py-4" />
        ) : (
          <>
            {servers.length === 0 && groups.length === 0 && (
              <EmptyState
                className="px-2.5 py-6"
                title={t("No servers yet")}
                description={t("Click + to add one.")}
              />
            )}

            {/* Shortcut area only: these servers stay in their own group below. */}
            {sections.favorites.length > 0 && (
              <div data-testid="favorites-section">
                <button
                  type="button"
                  data-testid="favorites-toggle"
                  className="flex w-full items-center gap-1 px-2.5 py-1.5 text-10 font-semibold tracking-wide text-fg-subtle hover:text-fg"
                  onClick={() => setFavoritesFolded((current) => !current)}
                >
                  <ChevronRight
                    size={11}
                    aria-hidden="true"
                    className={cn("shrink-0 transition-transform", !favoritesFolded && "rotate-90")}
                  />
                  <Star size={11} className="shrink-0 text-warning" fill="currentColor" />
                  <span className="min-w-0 flex-1 truncate text-left">{t("Favorites")}</span>
                  <span className="shrink-0">{sections.favorites.length}</span>
                </button>
                {!favoritesFolded &&
                  sections.favorites.map((server) => (
                    <ServerRow
                      key={server.id}
                      server={server}
                      active={server.id === activeServerId}
                      groups={groups}
                      onOpen={onOpenServer}
                      onEdit={setEditing}
                      onDelete={setDeleteTarget}
                      onToggleFavorite={(item) => void toggleFavorite(item)}
                      onMoveToGroup={(item, groupId) => void moveToGroup(item, groupId)}
                    />
                  ))}
              </div>
            )}

            {sectionsInOrder.map((section) => (
              <ServerGroupSectionView
                key={section.id}
                section={section}
                folded={Boolean(folded[section.id])}
                renaming={renamingGroupId === section.id}
                onToggleFold={() =>
                  setFolded((current) => ({ ...current, [section.id]: !current[section.id] }))
                }
                onStartRename={() => setRenamingGroupId(section.id)}
                onRename={(name) => {
                  setRenamingGroupId(null);
                  // The 未分组 bucket is synthetic — there is nothing to rename.
                  if (section.group) void renameGroup(section.group, name);
                }}
                onCancelRename={() => setRenamingGroupId(null)}
                onDelete={() => {
                  if (section.group) setGroupDeleteTarget(section.group);
                }}
                renderRow={(server) => (
                  <ServerRow
                    server={server}
                    active={server.id === activeServerId}
                    groups={groups}
                    onOpen={onOpenServer}
                    onEdit={setEditing}
                    onDelete={setDeleteTarget}
                    onToggleFavorite={(item) => void toggleFavorite(item)}
                    onMoveToGroup={(item, groupId) => void moveToGroup(item, groupId)}
                  />
                )}
              />
            ))}
          </>
        )}
      </div>

      {creatingGroup && (
        <NewGroupInput
          pending={false}
          onSave={async (name) => {
            const saved = await createGroup(name);
            if (saved) {
              setCreatingGroup(false);
              return true;
            }
            // Keep the editor open so the typed name and the error stay visible.
            return false;
          }}
          onCancel={() => setCreatingGroup(false)}
        />
      )}

      {error ? (
        <div data-testid="server-list-error" className="px-1.5 py-1">
          <ErrorState error={error} compact onRetry={refresh} />
        </div>
      ) : null}

      {sections.warnings.map((warning) => (
        <ErrorText key={warning}>{warning}</ErrorText>
      ))}

      <ContextMenu {...backgroundMenu.props} title={title} />

      {editing && <ServerForm server={editing} onClose={() => setEditing(null)} />}

      {deleteTarget && (
        <ConfirmDialog
          open
          title={t("Delete server")}
          description={t(
            'Deleting "{{name}}" also deletes its sessions and command history. This cannot be undone.',
            { name: deleteTarget.name },
          )}
          confirmLabel={t("Delete")}
          danger
          onCancel={() => setDeleteTarget(null)}
          onConfirm={() => void confirmDelete()}
        />
      )}

      {groupDeleteTarget && (
        <ConfirmDialog
          open
          title={t("Delete group")}
          description={
            servers.filter((server) => server.group_id === groupDeleteTarget.id).length > 0
              ? t(
                  'Group "{{name}}" contains {{count}} servers.\nAfter deleting the group they become "Ungrouped"; the servers themselves are not deleted.\n\nDelete this group?',
                  {
                    name: groupDeleteTarget.name,
                    count: servers.filter((server) => server.group_id === groupDeleteTarget.id).length,
                  },
                )
              : t('Delete group "{{name}}"?', { name: groupDeleteTarget.name })
          }
          confirmLabel={t("Delete")}
          danger
          onCancel={() => setGroupDeleteTarget(null)}
          onConfirm={() => {
            const target = groupDeleteTarget;
            setGroupDeleteTarget(null);
            void deleteGroup(target);
          }}
        />
      )}
    </div>
  );
}
