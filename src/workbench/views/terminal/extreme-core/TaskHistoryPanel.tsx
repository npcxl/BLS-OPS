import { DialogHost } from "@/platform/macos/DialogHost";
import { onMac } from "@/platform/macos/bridge";
import { MacSegmentGroup } from "@/components/ui/mac-controls";
import { nativeReady } from "@/platform/macos/bridge";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { ArrowRight, History, Loader2, Play, Trash2, X } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { ErrorState } from "@/components/ui/error-state";
import { ExtremeIconButton } from "./ExtremeIconButton";
import { useOverlayLayer } from "@/components/ui/overlay";
import { useOverlayFocusTrap } from "@/hooks/use-overlay-focus-trap";
import { opsApi } from "@/api/ops-api";
import type { ExtremeTaskRecord } from "@/api/types/extreme";
import { cn } from "@/lib/cn";
import { useExtremeStore } from "@/stores/extreme-store";
import { Select } from "@/components/ui/select";
import { TaskCardView } from "./TaskCardView";
import { OperationAuditList } from "./OperationAuditList";
import type { TaskArtifact, TaskCardModel } from "./task-view";
import {
  canResumeFromCheckpoint,
  cardFromRecord,
  filterHistory,
  mergeHistory,
} from "./task-view";

const HISTORY_LIMIT = 200;
const KINDS = ["all", "deploy", "query", "probe", "build", "automation"] as const;
const STATUSES = ["all", "running", "waiting", "interrupted", "success", "failed", "cancelled"] as const;

const KIND_LABEL: Record<string, string> = {
  all: "全部",
  deploy: "部署",
  query: "查询",
  probe: "检测",
  build: "构建",
  automation: "自动化",
};

const STATUS_LABEL: Record<string, string> = {
  all: "全部",
  running: "执行中",
  waiting: "等待用户",
  interrupted: "已中断",
  success: "成功",
  failed: "失败",
  cancelled: "已取消",
};

const RISK_LABEL: Record<string, string> = {
  read: "只读",
  write: "写入",
  danger: "危险",
};

/**
 * 统一任务历史。
 *
 * 数据流是**先合并、后筛选**：数据库记录与内存里的实时任务按 taskId 合并，
 * 再用实时状态覆盖，最后才按类型 / 状态 / 服务器过滤。顺序反了就会出现
 * "执行中筛选里躺着已成功的任务""成功筛选里看不到刚完成的任务"。
 *
 * 面板打开期间始终短轮询数据库（不只是有活跃任务时），配合 store 的实时
 * 订阅，新任务与状态变化都能立刻进列表。
 */
export function TaskHistoryPanel({
  open,
  onClose,
  onPreview,
  onOpenWorkspace,
  onOpenTask,
  onResumeTask,
  onFollowUpTask,
}: {
  open: boolean;
  onClose: () => void;
  onPreview?: (artifact: TaskArtifact, sessionId: string) => void;
  /** 用记录里的 workspaceId 打开原对话（父级负责关面板）。 */
  onOpenWorkspace: (workspaceId: string) => void;
  /** 打开原对话并**跳到发起这条任务的那条消息**（父级负责滚动与右栏定位）。 */
  onOpenTask?: (workspaceId: string, taskId: string) => void;
  /** 从检查点继续执行中断 / 中止 / 失败任务（可附带补充需求）；父级负责切回原对话或新建对话。 */
  onResumeTask?: (task: TaskCardModel, extraInstruction?: string) => void | Promise<void>;
  /** 基于已完成或无检查点的历史任务加需求发起新一轮执行；父级负责切回原对话或新建对话。 */
  onFollowUpTask?: (task: TaskCardModel, instruction: string) => void | Promise<void>;
}) {
  const { t } = useTranslation();
  const layer = useOverlayLayer(open, "history");
  const panelRef = useRef<HTMLDivElement>(null);
  const [records, setRecords] = useState<ExtremeTaskRecord[]>([]);
  const loadSequence = useRef(0);
  const minimumLoad = useRef(0);
  const [kind, setKind] = useState<string>("all");
  const [status, setStatus] = useState<string>("all");
  const [server, setServer] = useState<string>("all");
  const [selected, setSelected] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  /** 已经成功删除的记录：实时卡片可能还在 store 里，先在本面板隐藏。 */
  const [hiddenIds, setHiddenIds] = useState<Set<string>>(() => new Set());
  const [notice, setNotice] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [renameState, setRenameState] = useState<"idle" | "saving" | "saved">("idle");
  const [extraOpen, setExtraOpen] = useState(false);
  const [extraDraft, setExtraDraft] = useState("");
  const [actionBusy, setActionBusy] = useState(false);

  useOverlayFocusTrap({ open, panelRef, layerId: layer.id, onRequestClose: onClose, initialFocus: "panel" });

  /** 只查「全部」：类型 / 状态 / 服务器都在合并之后做，避免筛选与实时状态打架。 */
  const load = useCallback(async (silent = false) => {
    const request = ++loadSequence.current;
    // 打开或手动重试立即作废更早的请求。后台轮询在返回时推进序号，
    // 避免读取耗时超过 4 秒时，每个响应都被下一轮尚未完成的请求丢弃。
    if (!silent) {
      minimumLoad.current = request;
      setLoading(true);
    }
    try {
      const list = await opsApi.extremeTaskList({ limit: HISTORY_LIMIT });
      if (request < minimumLoad.current) return;
      setRecords(list);
      setError(null);
    } catch (cause) {
      if (request < minimumLoad.current) return;
      setError(cause instanceof Error ? cause : new Error(String(cause)));
    }
    minimumLoad.current = request;
    setLoading(false);
  }, []);

  // 打开就拉一次；之后**无条件**轮询，后台新建的任务不用重开面板也能出现。
  useEffect(() => {
    if (!open) return undefined;
    void load();
    const timer = window.setInterval(() => void load(true), 4000);
    return () => {
      window.clearInterval(timer);
      minimumLoad.current = ++loadSequence.current;
    };
  }, [open, load]);

  const liveTasks = useExtremeStore((state) => state.tasks);
  const workspaces = useExtremeStore((state) => state.workspaces);

  const mergedAll = useMemo(
    () => mergeHistory(records, liveTasks).filter((record) => !hiddenIds.has(record.id)),
    [records, liveTasks, hiddenIds],
  );

  const servers = useMemo(() => {
    const names = new Set(mergedAll.map((record) => record.server).filter(Boolean));
    // 最近一批记录可能暂时没有选中的服务器，轮询不能扩大用户的筛选范围。
    if (server !== "all") names.add(server);
    return [...names].sort();
  }, [mergedAll, server]);
  const hasFilters = kind !== "all" || status !== "all" || server !== "all";

  const visible = useMemo(
    () => filterHistory(mergedAll, { kind, status, server }),
    [mergedAll, kind, status, server],
  );

  // 详情不从筛选结果里找：任务完成离开「执行中」时，已打开的详情不该消失。
  const detail = useMemo(
    () => mergedAll.find((item) => item.id === selected) ?? null,
    [mergedAll, selected],
  );
  useEffect(() => {
    setRenameDraft(detail?.name ?? "");
    setRenameState("idle");
    setExtraOpen(false);
    setExtraDraft("");
    setActionBusy(false);
  }, [detail?.id, detail?.name]);
  const live = detail ? liveTasks[detail.id] : undefined;
  const liveActive = live
    ? live.status === "running" || live.status === "confirming" || live.status === "waiting"
    : false;
  // 真正仍在当前进程执行的实时任务直接用 live 卡片，避免被 cardFromRecord 误判为「已中断」。
  const detailCard = useMemo(
    () => (detail ? (live && liveActive ? live : cardFromRecord(detail)) : null),
    [detail, live, liveActive],
  );
  const canResumeDetail = Boolean(
    detailCard && !liveActive && onResumeTask && canResumeFromCheckpoint(detailCard),
  );
  const canFollowUpDetail = Boolean(detailCard && !liveActive && onFollowUpTask);
  const canOpenWorkspace = detail?.workspaceId
    ? workspaces.some((workspace) => workspace.id === detail.workspaceId)
    : false;

  const titleOf = (record: ExtremeTaskRecord) =>
    record.name?.trim() || record.goal?.trim() || record.summary || record.id;

  const remove = (record: ExtremeTaskRecord) => {
    if (liveActive) {
      setNotice(t("任务仍在执行，停止后才能删除。"));
      return;
    }
    void opsApi
      .extremeTaskDelete(record.id)
      .then((deleted) => {
        if (!deleted) {
          setNotice(t("任务仍在执行，停止后才能删除。"));
          return;
        }
        setNotice(null);
        setHiddenIds((current) => new Set(current).add(record.id));
        if (selected === record.id) setSelected(null);
        void load(true);
      })
      .catch((cause) => {
        const msg = cause instanceof Error ? cause.message : String(cause);
        setNotice(t("删除任务记录失败：{{msg}}", { msg }));
      });
  };

  const submitRename = async (record: ExtremeTaskRecord, rawValue: string) => {
    const nextName = rawValue.trim().slice(0, 120);
    setRenameState("saving");
    setNotice(null);
    try {
      // 刚发起的实时任务可能还在 350ms 保存防抖窗口内：若数据库尚无记录，先落一条再改名，
      // 避免 `UPDATE ... WHERE id = ?` 命中 0 行导致下次轮询/刷新恢复原样。
      const persisted = records.some((item) => item.id === record.id);
      if (!persisted) {
        await opsApi.extremeTaskSave({ ...record, name: nextName });
      }
      await opsApi.extremeTaskRename(record.id, nextName);
      setRecords((current) => {
        const exists = current.some((item) => item.id === record.id);
        if (exists) {
          return current.map((item) =>
            item.id === record.id ? { ...item, name: nextName } : item,
          );
        }
        return [{ ...record, name: nextName }, ...current];
      });
      setRenameDraft(nextName);
      setRenameState("saved");
      void load(true);
    } catch (cause) {
      setRenameState("idle");
      const msg = cause instanceof Error ? cause.message : String(cause);
      setNotice(t("保存任务名称失败：{{msg}}", { msg }));
    }
  };

  if (!open) return null;

  return createPortal(
    <DialogHost dismiss={onClose}
      className="fixed inset-0 flex items-center justify-center bg-black/40 px-4 py-6"
      style={{ zIndex: layer.zIndex }}
      onMouseDown={onClose}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true" data-toolbar-transient={nativeReady() ? "" : undefined}
        aria-label={t("任务历史")}
        tabIndex={-1}
        className={cn(!onMac() && "page-overlay-surface", "flex h-[82vh] max-h-[82vh] w-[min(980px,94vw)] flex-col outline-none")}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="page-overlay-header items-center">
          <History size={15} className="text-fg-subtle" />
          <div className="min-w-0 flex-1">
            <h2 className="page-overlay-title">{t("任务历史")}</h2>
            <p className="page-overlay-subtitle">
              {t("部署、查询、检测、构建与传输的每一步与真实输出都保存在这里。")}
            </p>
          </div>
          <ExtremeIconButton
            label={t("关闭")}
            icon={X}
            iconSize={14}
            side="bottom"
            onClick={onClose}
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5 border-b border-line px-3 py-2">
          <MacSegmentGroup value={kind}>
            {KINDS.map((id) => (
              <button
                key={id}
                type="button"
                aria-pressed={kind === id}
                onClick={() => setKind(id)}
                className={cn(
                  "rounded-full px-2 py-0.5 text-11",
                  kind === id ? "bg-surface-2 text-fg" : "text-fg-muted hover:bg-surface-hover",
                )}
              >
                {t(KIND_LABEL[id])}
              </button>
            ))}
          </MacSegmentGroup>
          <span className="mx-1 h-4 w-px bg-line" />
          <MacSegmentGroup value={status}>
            {STATUSES.map((id) => (
              <button
                key={id}
                type="button"
                aria-pressed={status === id}
                onClick={() => setStatus(id)}
                className={cn(
                  "rounded-full px-2 py-0.5 text-11",
                  status === id ? "bg-surface-2 text-fg" : "text-fg-muted hover:bg-surface-hover",
                )}
              >
                {t(STATUS_LABEL[id])}
              </button>
            ))}
          </MacSegmentGroup>
          {servers.length > 0 && (
            <Select
              variant="menu"
              className="ml-auto w-[168px]"
              size="sm"
              value={server}
              ariaLabel={t("服务器")}
              testId="history-server-filter"
              onChange={setServer}
              options={[
                { value: "all", label: t("全部服务器") },
                ...servers.map((item) => ({ value: item, label: item })),
              ]}
            />
          )}
        </div>

        <div className="flex min-h-0 flex-1">
          <div className="w-[300px] shrink-0 overflow-y-auto border-r border-line">
            {loading && (
              <div className="flex items-center gap-2 px-3 py-3 text-11 text-fg-subtle">
                <Loader2 size={12} className="animate-spin" />
                {t("读取中…")}
              </div>
            )}
            {error && <div className="p-2"><ErrorState error={error} onRetry={() => void load()} /></div>}
            {!loading && !error && visible.length === 0 && (
              <EmptyState
                className="px-3 py-6"
                title={t(hasFilters ? "当前筛选无匹配任务" : "还没有任务记录")}
                description={hasFilters
                  ? t("仅筛选最近加载的历史记录（最多 {{limit}} 条）和实时任务。", { limit: HISTORY_LIMIT })
                  : t("发起一次部署或检测后，这里会留下每一步的真实输出。")}
              />
            )}
            <ul>
              {visible.map((record) => (
                <li key={record.id}>
                  <button
                    type="button"
                    onClick={() => {
                      setSelected(record.id);
                      setNotice(null);
                    }}
                    className={cn(
                      "w-full border-b border-line px-3 py-2 text-left",
                      selected === record.id ? "bg-surface-2" : "hover:bg-surface-hover",
                    )}
                  >
                    <span className="flex items-center gap-1.5">
                      <span className="min-w-0 flex-1 truncate text-12">
                        {titleOf(record)}
                      </span>
                      <span
                        className={cn(
                          "shrink-0 text-10",
                          record.status === "failed"
                            ? "text-danger"
                            : record.status === "success"
                              ? "text-success"
                              : record.status === "interrupted" || record.status === "waiting"
                                ? "text-warning"
                                : "text-fg-subtle",
                        )}
                      >
                        {t(STATUS_LABEL[record.status] ?? record.status)}
                      </span>
                    </span>
                    {/* 最新结果只做摘要：标题固定在用户目标 / 自定义名称上。 */}
                    <span className="mt-0.5 block truncate text-11 text-fg-muted">
                      {record.summary || t("暂无结果")}
                    </span>
                    <span className="mt-0.5 block truncate text-10 text-fg-subtle">
                      {record.server} · {t(KIND_LABEL[record.kind] ?? record.kind)} ·{" "}
                      {t("风险：{{risk}}", {
                        risk: t(RISK_LABEL[record.risk ?? "read"] ?? "只读"),
                      })}{" "}
                      · {new Date(record.createdAt).toLocaleString()}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </div>

          <div className="min-w-0 flex-1 overflow-y-auto p-3">
            {detail ? (
              <div className="space-y-2">
                {notice && <p className="text-11 text-warning">{notice}</p>}
                <div className="flex flex-wrap items-center gap-1.5 text-11 text-fg-subtle">
                  <span className="min-w-0 flex-1 truncate">
                    {detail.server} · {t(KIND_LABEL[detail.kind] ?? detail.kind)} ·{" "}
                    {t("风险：{{risk}}", {
                      risk: t(RISK_LABEL[detail.risk ?? "read"] ?? "只读"),
                    })}
                  </span>
                  {detail.workspaceId && (
                    <Button
                      variant="ghost"
                      size="xs"
                      className="gap-1"
                      disabled={!canOpenWorkspace}
                      title={canOpenWorkspace ? undefined : t("原对话已删除")}
                      onClick={() => {
                        if (onOpenTask) onOpenTask(detail.workspaceId!, detail.id);
                        else onOpenWorkspace(detail.workspaceId!);
                      }}
                    >
                      <ArrowRight size={12} />
                      {t("打开原对话")}
                    </Button>
                  )}
                  <Button
                    variant="ghost"
                    size="xs"
                    className="gap-1 text-fg-subtle"
                    disabled={liveActive}
                    title={liveActive ? t("任务仍在执行，停止后才能删除") : undefined}
                    onClick={() => remove(detail)}
                  >
                    <Trash2 size={12} />
                    {t("删除这条记录")}
                  </Button>
                </div>
                {/* 重命名：清空后保存 = 恢复显示用户目标。与下方 TaskCardView 使用不同 key，防止同级 key 冲突导致卸载失败。 */}
                <form
                  key={`rename-${detail.id}`}
                  className="flex items-center gap-1.5"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void submitRename(detail, renameDraft);
                  }}
                >
                  <input
                    name="name"
                    value={renameDraft}
                    onChange={(event) => {
                      setRenameDraft(event.target.value);
                      if (renameState === "saved") setRenameState("idle");
                    }}
                    placeholder={t("给这个任务起个名字")}
                    aria-label={t("任务名称")}
                    maxLength={120}
                    className="min-w-0 flex-1 rounded-[6px] border border-line bg-surface-1 px-2 py-1 text-11"
                  />
                  <button
                    type="submit"
                    disabled={renameState === "saving"}
                    className="shrink-0 rounded-[6px] border border-line px-2 py-1 text-11 text-fg-muted hover:bg-surface-hover hover:text-fg disabled:opacity-50"
                  >
                    {renameState === "saving"
                      ? t("保存中…")
                      : renameState === "saved"
                        ? t("已保存")
                        : t("保存名称")}
                  </button>
                </form>

                {detailCard && !liveActive && (canResumeDetail || canFollowUpDetail) && (
                  <div
                    data-testid="task-history-continue-bar"
                    className="space-y-2 rounded-xl border border-line/60 bg-surface-2/70 px-3 py-2.5"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      {canResumeDetail && (
                        <Button
                          variant="primary"
                          size="xs"
                          className="gap-1"
                          disabled={actionBusy}
                          data-testid="task-history-resume-btn"
                          onClick={() => {
                            setActionBusy(true);
                            void Promise.resolve(onResumeTask?.(detailCard)).finally(() =>
                              setActionBusy(false),
                            );
                          }}
                        >
                          <Play size={11} />
                          {t("继续执行")}
                        </Button>
                      )}
                      {(canResumeDetail || canFollowUpDetail) && (
                        <Button
                          variant={canResumeDetail ? "secondary" : "primary"}
                          size="xs"
                          disabled={actionBusy}
                          data-testid="task-history-extra-toggle"
                          onClick={() => setExtraOpen((openFlag) => !openFlag)}
                        >
                          {canResumeDetail
                            ? t("补充需求继续")
                            : detailCard.status === "done"
                              ? t("基于此任务加需求")
                              : t("补充需求重新执行")}
                        </Button>
                      )}
                      <span className="ml-auto text-10 text-fg-subtle">
                        {canOpenWorkspace
                          ? t("将在原对话中继续")
                          : detail.server
                            ? t("原对话已删除，将在 {{server}} 新开对话继续", {
                                server: detail.server,
                              })
                            : t("原对话已删除，将在对应服务器新开对话继续")}
                      </span>
                    </div>

                    {extraOpen && (
                      <form
                        key={`extra-${detail.id}`}
                        className="space-y-2"
                        onSubmit={(event) => {
                          event.preventDefault();
                          const trimmed = extraDraft.trim();
                          if (!trimmed) return;
                          setActionBusy(true);
                          const run = canResumeDetail
                            ? onResumeTask?.(detailCard, trimmed)
                            : onFollowUpTask?.(detailCard, trimmed);
                          void Promise.resolve(run).finally(() => setActionBusy(false));
                        }}
                      >
                        <textarea
                          rows={2}
                          value={extraDraft}
                          onChange={(event) => setExtraDraft(event.target.value)}
                          placeholder={
                            canResumeDetail
                              ? t("输入补充或调整的需求，将结合检查点继续执行…")
                              : t("输入新需求，将带入此任务上下文发起新一轮执行…")
                          }
                          aria-label={t("补充需求")}
                          data-testid="task-history-extra-input"
                          className="w-full resize-none rounded-[8px] border border-line bg-surface-1 px-2.5 py-1.5 text-11 text-fg outline-none focus:border-accent"
                        />
                        <div className="flex items-center justify-end gap-1.5">
                          <Button
                            type="button"
                            variant="ghost"
                            size="xs"
                            disabled={actionBusy}
                            onClick={() => {
                              setExtraOpen(false);
                              setExtraDraft("");
                            }}
                          >
                            {t("取消")}
                          </Button>
                          <Button
                            type="submit"
                            variant="primary"
                            size="xs"
                            disabled={actionBusy || !extraDraft.trim()}
                            data-testid="task-history-extra-submit"
                          >
                            {canResumeDetail ? t("带需求继续") : t("发送并执行")}
                          </Button>
                        </div>
                      </form>
                    )}
                  </div>
                )}

                {/* 写操作审计：按 operation_id 串联目标、审批、状态、备份与证据。 */}
                <OperationAuditList taskId={detail.id} />

                {detailCard && (
                  <TaskCardView
                    key={`card-${detail.id}`}
                    task={detailCard}
                    defaultExpanded
                    onPreview={onPreview}
                    onResume={
                      canResumeDetail && onResumeTask
                        ? (task) => void onResumeTask(task)
                        : undefined
                    }
                  />
                )}
              </div>
            ) : (
              <EmptyState
                className="h-full"
                title={t("选一条任务查看详情")}
                description={t("左侧按类型、状态与服务器筛选；执行中和等待用户的任务会排在前面。")}
              />
            )}
          </div>
        </div>
      </div>
    </DialogHost>,
    document.body,
  );
}
