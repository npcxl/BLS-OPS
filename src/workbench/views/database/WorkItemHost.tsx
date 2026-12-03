/**
 * 中央工作区：把每个工作项渲染成一个**常驻**的页面。
 *
 * 非活动项用 `display:none` 隐藏而不是卸载：分页、筛选、滚动位置、
 * SQL 草稿、结果集和待提交修改都留在原来的组件实例里，切换回来即恢复。
 * 这也是"切换不能清空待提交修改"的实现方式。
 */
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  Database as DatabaseIcon,
  Loader2,
  PlugZap,
  SquareTerminal,
} from "@/components/icons";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { pushToast } from "@/components/ui/toast";
import { PageNotice, PageStatusBar, PageWorkspace } from "@/workbench/page-layout";
import type { DbSessionInfo } from "@/api/types/database";
import { cn } from "@/lib/cn";
import { useDatabaseStore } from "@/stores/database-store";
import { useDatabaseWorkbenchStore } from "@/stores/database-workbench-store";
import {
  useDatabaseWorkspaceStore,
  type WorkItem,
} from "@/stores/database-workspace-store";
import { DatabaseObjects } from "./DatabaseObjects";
import { SqlWorkspace } from "./SqlWorkspace";
import { TableBrowser } from "./TableBrowser";
import { TableStructure } from "./TableStructure";

function QueryStatusSync({
  itemId,
  profileId,
}: {
  itemId: string;
  profileId: string;
}) {
  const runState = useDatabaseWorkbenchStore((state) => state.tabs[itemId]?.runState);
  const applying = useDatabaseWorkbenchStore((state) => state.tabs[itemId]?.resultWriteInFlight);
  const sessionId = useDatabaseStore(
    (state) => state.sessions[profileId]?.session_id,
  );
  const setStatus = useDatabaseWorkspaceStore((state) => state.setStatus);
  useEffect(() => {
    setStatus(itemId, {
      running: !!applying || runState === "running" || runState === "cancelling",
    });
  }, [applying, itemId, runState, setStatus]);

  // 查询结束后重新读会话信息：事务状态（BEGIN/COMMIT）与会话丢失
  // （transaction=Unknown）必须同步到界面，不能只靠用户手动刷新。
  useEffect(() => {
    if (!sessionId) return;
    if (
      runState !== "completed" &&
      runState !== "failed" &&
      runState !== "cancelled" &&
      runState !== "outcome_unknown"
    ) {
      return;
    }
    void useDatabaseStore.getState().refreshSession(profileId);
  }, [profileId, runState, sessionId]);

  return null;
}

function QueryHost({
  item,
  profileId,
  connectionName,
  session,
}: {
  item: WorkItem;
  profileId: string;
  connectionName: string;
  session: DbSessionInfo | null;
}) {
  const profile = useDatabaseStore(
    (state) => state.profiles.find((entry) => entry.id === profileId) ?? null,
  );
  const ensureTab = useDatabaseWorkbenchStore((state) => state.ensureTab);
  const openTable = useDatabaseWorkspaceStore((state) => state.openTable);

  useEffect(() => {
    if (profile) ensureTab(item.id, profileId);
  }, [ensureTab, item.id, profile, profileId]);

  if (!profile) return null;
  return (
    <>
      <QueryStatusSync itemId={item.id} profileId={profileId} />
      <SqlWorkspace
        tabId={item.id}
        profile={profile}
        session={session}
        connectionName={connectionName}
        database={item.database}
        onOpenTable={(database, table) =>
          openTable({ profileId, connectionName, database, table })
        }
      />
    </>
  );
}

function StructureHost({
  item,
  profileId,
  session,
  onRequestClose,
}: {
  item: WorkItem;
  profileId: string;
  session: DbSessionInfo | null;
  onRequestClose: (item: WorkItem) => void;
}) {
  const profile = useDatabaseStore(
    (state) => state.profiles.find((entry) => entry.id === profileId) ?? null,
  );
  const detailKey =
    item.database ? `${profileId}\u0001${item.database}\u0001${item.objectName}` : "";
  const detail = useDatabaseStore((state) =>
    detailKey ? state.details[detailKey] ?? null : null,
  );
  const loading = useDatabaseStore((state) =>
    detailKey ? state.loading[detailKey] ?? false : false,
  );
  const refreshTableDetail = useDatabaseStore((state) => state.refreshTableDetail);
  const fieldCard = useDatabaseWorkspaceStore((state) => state.fieldCard);
  const showFieldCard = useDatabaseWorkspaceStore((state) => state.showFieldCard);

  useEffect(() => {
    if (profile && item.database && !detail) {
      void refreshTableDetail(profileId, item.database, item.objectName);
    }
  }, [detail, item.database, item.objectName, profile, profileId, refreshTableDetail]);

  if (!profile || !item.database) return null;

  return (
    // 结构页自己画单行头部（保存 / 撤销 / 新增 + 页签 + 表名 / 刷新 / 关闭），
    // 这里不再叠一行工具条。
    <div className="h-full min-h-0 overflow-hidden">
      <TableStructure
        detail={detail}
        loading={loading}
        section="all"
        refreshing={loading}
        onRefresh={() => void refreshTableDetail(profileId, item.database!, item.objectName)}
        onClose={() => onRequestClose(item)}
        profileId={profileId}
        sessionId={session?.session_id ?? null}
        selectedColumn={
          fieldCard?.profileId === profileId &&
          fieldCard.database === item.database &&
          fieldCard.table === item.objectName
            ? fieldCard.column
            : null
        }
        onSelectColumn={(column) =>
          showFieldCard({
            profileId,
            database: item.database!,
            table: item.objectName,
            column: column.name,
          })
        }
      />
    </div>
  );
}

function TableHost({
  item,
  profileId,
  connectionName,
  session,
  onRequestClose,
  onNewQuery,
  footer,
  active,
}: {
  item: WorkItem;
  profileId: string;
  connectionName: string;
  session: DbSessionInfo | null;
  onRequestClose: (item: WorkItem) => void;
  /** 第二参数是当前表：从表页新建查询要带上它的 SELECT 模板。 */
  onNewQuery: (database?: string | null, table?: string) => void;
  footer?: ReactNode;
  active: boolean;
}) {
  const profile = useDatabaseStore(
    (state) => state.profiles.find((entry) => entry.id === profileId) ?? null,
  );
  const setStatus = useDatabaseWorkspaceStore((state) => state.setStatus);
  if (!profile || !item.database) return null;
  return (
    <TableBrowser
      tabId={item.id}
      profile={profile}
      session={session}
      database={item.database}
      table={item.objectName}
      connectionName={connectionName}
      initialView="data"
      onClose={() => onRequestClose(item)}
      onPendingChange={(count) => setStatus(item.id, { pendingCount: count })}
      onNewQuery={() => onNewQuery(item.database, item.objectName)}
      footer={footer}
      active={active}
    />
  );
}

export function WorkItemHost({
  profileId,
  connectionName,
  session,
  onRequestClose,
  onNewQuery,
  footer,
}: {
  profileId: string;
  connectionName: string;
  session: DbSessionInfo | null;
  onRequestClose: (item: WorkItem) => void;
  onNewQuery: (database?: string | null, table?: string) => void;
  footer?: ReactNode;
}) {
  const { t } = useTranslation();
  const allItems = useDatabaseWorkspaceStore((state) => state.items);
  const activeId = useDatabaseWorkspaceStore((state) => state.activeId);
  const reconnect = useDatabaseStore((state) => state.reconnect);
  const sessionError = useDatabaseStore((state) => state.sessionErrors[profileId] ?? null);
  const [reconnecting, setReconnecting] = useState(false);

  const handleReconnect = async () => {
    if (reconnecting) return;
    setReconnecting(true);
    try {
      const next = await reconnect(profileId);
      if (next) {
        pushToast(t("已重新连接到 {{name}}", { name: connectionName }), "success");
      }
    } finally {
      setReconnecting(false);
    }
  };
  const items = useMemo(
    () => allItems.filter((item) => item.profileId === profileId),
    [allItems, profileId],
  );
  // activeId 是全局的；切回另一个连接标签时它可能指向别的连接的工作项。
  // 每个连接显示自己最近打开的那一项。
  const effectiveActiveId = items.some((item) => item.id === activeId)
    ? activeId
    : (items[items.length - 1]?.id ?? null);
  const activeItem = items.find((item) => item.id === effectiveActiveId) ?? null;
  // This fallback is local rendering state. Other connection hosts remain
  // mounted while hidden; writing it back would make them steal activeId
  // from one another indefinitely. Only explicit navigation changes activeId.

  // 常驻隐藏会让浏览器把焦点丢到 body；记住每项最后聚焦的元素，切回时还给它。
  const lastFocusRef = useRef<Record<string, HTMLElement | null>>({});
  useEffect(() => {
    if (!effectiveActiveId) return;
    const element = lastFocusRef.current[effectiveActiveId];
    if (element?.isConnected && element.getClientRects().length > 0) element.focus({ preventScroll: true });
  }, [effectiveActiveId]);

  return (
    <PageWorkspace className="relative">
      {!session && (
        <PageNotice
          tone={reconnecting ? "info" : "warning"}
          action={
            <Button
              variant="ghost"
              size="xs"
              disabled={reconnecting}
              aria-busy={reconnecting || undefined}
              onClick={() => void handleReconnect()}
            >
              {reconnecting ? (
                <Loader2 size={11} className="animate-spin" />
              ) : (
                <PlugZap size={11} />
              )}
              {reconnecting ? t("连接中…") : t("重新连接")}
            </Button>
          }
        >
          {reconnecting
            ? t("正在重新连接 {{name}}…", { name: connectionName })
            : sessionError?.message
              ? t("重新连接失败：{{reason}}", { reason: sessionError.message })
              : t("连接已断开：工作项保留，但查询与修改已暂停。事务/临时表不会被恢复。")}
        </PageNotice>
      )}

      {items.length === 0 ? (
        <PageWorkspace className="items-center justify-center">
          <EmptyState
            icon={<DatabaseIcon size={18} strokeWidth={1.5} />}
            title={t("还没有打开的工作项")}
            description={t("左侧双击表打开数据页；或新建一份独立 SQL 查询。")}
            action={
              <Button variant="primary" size="sm" onClick={() => onNewQuery()} disabled={!session}>
                <SquareTerminal size={12} />
                {t("新建查询")}
              </Button>
            }
          />
        </PageWorkspace>
      ) : (
      <div className="relative min-h-0 flex-1">
        {items.map((item) => {
          const active = item.id === effectiveActiveId;
          return (
            <div
              key={item.id}
              className={cn("absolute inset-0 min-h-0", !active && "hidden")}
              aria-hidden={!active}
              onFocusCapture={(event) => {
                lastFocusRef.current[item.id] = event.target as HTMLElement;
              }}
            >
              {item.kind === "table" ? (
                <TableHost
                  item={item}
                  profileId={profileId}
                  connectionName={connectionName}
                  session={session}
                  onRequestClose={onRequestClose}
                  onNewQuery={onNewQuery}
                  footer={footer}
                  active={active}
                />
              ) : item.kind === "structure" ? (
                <StructureHost
                  item={item}
                  profileId={profileId}
                  session={session}
                  onRequestClose={onRequestClose}
                />
              ) : item.kind === "objects" ? (
                <DatabaseObjects
                  item={item}
                  profileId={profileId}
                  connectionName={connectionName}
                  onNewQuery={onNewQuery}
                  onRequestClose={onRequestClose}
                />
              ) : (
                <QueryHost
                  item={item}
                  profileId={profileId}
                  connectionName={connectionName}
                  session={session}
                />
              )}
            </div>
          );
        })}
      </div>
      )}

      {footer && activeItem?.kind !== "table" && (
        <PageStatusBar className="justify-end gap-x-3">
          {footer}
        </PageStatusBar>
      )}
    </PageWorkspace>
  );
}
