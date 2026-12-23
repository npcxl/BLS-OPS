import { choiceMenu } from "@/platform/macos/controls";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  FileCode2,
  Loader2,
  MoreHorizontal,
  Play,
  RefreshCw,
  RotateCw,
  ScrollText,
  Search,
  Server,
  ShieldAlert,
  Square,
  X,
} from "@/components/icons";
import { opsApi } from "@/api/ops-api";
import { Modal } from "@/components/ui/modal";
import type {
  ServiceActionApproval,
  ServiceActionKind,
  ServiceActionSpec,
  ServiceKind,
  ServiceListItem,
  ServiceListPayload,
  ServiceStatus,
} from "@/api/types/agent";
import { cn } from "@/lib/cn";
import {
  effectivePermission,
  useExtremePermissionsStore,
} from "@/stores/extreme-permissions-store";
import { paneKind, useExtremeStore } from "@/stores/extreme-store";
import { serviceStatusLabel, serviceSummaryText } from "./service-i18n";
import { logSourceForService } from "./service-log-source";
import { SERVICE_PREVIEW_COUNT, ServiceCardReveal, ServiceRows, useServiceExpansion } from "./ServiceListMotion";
import { useServiceMenu } from "./use-service-menu";
import { useServiceListPanel, type ServiceFilter } from "./service-list-panel-store";

type RowActionPhase =
  | "idle"
  | "verifying"
  | "waiting_approval"
  | "running"
  | "succeeded"
  | "failed"
  | "unverified"
  | "denied";

interface RowActionState {
  phase: RowActionPhase;
  message?: string;
  /** 这一步在做什么：决定徽标文案（重启中 / 检查中）与结果如何展示。 */
  action?: ServiceActionKind;
  /** 检查类动作没有执行结果，单独标记，避免和写操作混用「已成功」。 */
  kind?: "check" | "action";
  /** 执行后复查到的真实状态（来自 `updatedItem`），用于「状态核查」一行。 */
  verifiedStatus?: string;
}

function kindLabel(
  item: {
    kind: ServiceKind;
    target?: ServiceListItem["target"];
    managedLabel?: string | null;
  },
  t: (k: string) => string,
): string {
  switch (item.kind) {
    case "docker":
      return "Docker";
    case "compose":
      return "Compose";
    case "podman":
      return "Podman";
    case "swarm":
      return "Swarm";
    case "systemd":
      return "systemd";
    case "systemd_timer":
      return t("定时器");
    case "openrc":
      return "OpenRC";
    case "k8s": {
      const rk =
        item.target?.kind === "k8s" ? item.target.resourceKind.trim() : "";
      return rk ? `K8s · ${rk}` : "Kubernetes";
    }
    case "helm":
      return "Helm";
    case "nginx_instance":
      return t("Nginx 实例");
    case "nginx_site":
      return t("Nginx 站点");
    case "caddy":
      return "Caddy";
    case "apache":
      return "Apache";
    case "haproxy":
      return "HAProxy";
    case "traefik":
      return "Traefik";
    case "supervisor":
      return "Supervisor";
    case "pm2":
      return "PM2";
    case "cron":
      return t("定时任务");
    default: {
      const custom = item.managedLabel?.trim();
      return custom ? t(custom) : t("其他服务");
    }
  }
}

function serviceGroup(status: ServiceStatus): Exclude<ServiceFilter, "all"> {
  switch (status) {
    case "running":
    case "enabled":
    case "restarting":
      return status;
    case "failed":
    case "degraded":
    case "disabled":
    case "stopped":
      return "issue";
    default:
      return "unknown";
  }
}

function statusTone(status: ServiceStatus): string {
  switch (status) {
    case "running":
      return "bg-success/12 text-success";
    case "failed":
      return "bg-danger/12 text-danger";
    case "restarting":
    case "degraded":
      return "bg-warning/14 text-warning";
    default:
      return "bg-fg/[0.06] text-fg-muted";
  }
}

function actionLabel(action: ServiceActionKind, t: (k: string) => string): string {
  switch (action) {
    case "detail":
      return t("详情");
    case "restart":
      return t("重启");
    case "stop":
      return t("停止");
    case "start":
      return t("启动");
    case "reload":
      return t("重载配置");
    case "test_config":
      return t("校验配置");
    case "view_config":
      return t("查看配置");
    case "view_logs":
      return t("查看日志");
  }
}

function phaseBadge(state: RowActionState, t: (k: string) => string) {
  switch (state.phase) {
    case "verifying":
      return {
        text: t("检查中…"),
        cls: "bg-accent/12 text-accent",
      };
    case "waiting_approval":
      return {
        text: t("等待确认执行"),
        cls: "bg-warning/15 text-warning",
      };
    case "running":
      return {
        text: state.action === "restart" ? t("重启中…") : t("执行中…"),
        cls: "bg-accent/15 text-accent",
      };
    case "succeeded":
      return {
        text: state.kind === "check" ? t("检查完成") : t("已成功"),
        cls: "bg-success/15 text-success",
      };
    case "failed":
      return {
        text: t("失败"),
        cls: "bg-danger/15 text-danger",
      };
    case "unverified":
      return {
        text: t("结果待核实"),
        cls: "bg-warning/15 text-warning",
      };
    case "denied":
      return {
        text: t("已拒绝"),
        cls: "bg-fg/[0.07] text-fg-subtle",
      };
    default:
      return null;
  }
}

function disabledReasonText(reason: string | null | undefined, t: (k: string) => string): string {
  switch (reason) {
    case "read_only":
      return t("只读模式受限");
    case "disconnected":
      return t("连接已断开，请先连接服务器");
    case "history_unverified":
      return t("历史记录需先重新核验");
    case "target_unconfirmed":
      return t("重启目标待确认，请先检查");
    default:
      return t("当前不可操作");
  }
}

/**
 * 重启的结果要拆成两行：**命令执行结果**和**重启后的状态核查**。
 *
 * 后端 `unverified` 既可能是"命令执行了但复查失败"，也可能是请求本身没送达；
 * 两种都不能写成已成功，统一按"待核实 / 核查未完成"展示。
 */
function restartResultLines(
  state: RowActionState,
  t: (k: string, options?: Record<string, unknown>) => string,
): { primary: string; secondary?: string } | null {
  if (state.action !== "restart") return null;
  const checkLine = state.verifiedStatus
    ? t("状态核查：{{status}}", { status: state.verifiedStatus })
    : t("状态核查：未完成");
  if (state.phase === "succeeded") {
    return { primary: t("重启命令：已执行"), secondary: checkLine };
  }
  if (state.phase === "unverified") {
    return { primary: t("执行结果：待核实"), secondary: checkLine };
  }
  if (state.phase === "failed") {
    return { primary: t("重启命令：执行失败") };
  }
  return null;
}

function isMutatingAction(action: ServiceActionKind): boolean {
  return action === "restart" || action === "stop" || action === "start" || action === "reload";
}

/**
 * 提取可直接用远端文件编辑器打开的宿主机配置文件路径。
 * 只有存在明确宿主机配置文件路径时才单独展示「查看配置」按钮，避免与右侧「详情」重复。
 */
function directConfigPathOf(item: ServiceListItem): string | null {
  switch (item.target.kind) {
    case "nginx_site":
      return item.target.configPath || null;
    case "nginx_instance":
      return item.target.managedBy !== "docker" && item.target.configPath
        ? item.target.configPath
        : null;
    case "supervisor":
    case "caddy":
    case "apache":
    case "haproxy":
    case "traefik":
      return item.target.configPath?.startsWith("/") ? item.target.configPath : null;
    case "cron":
      return item.target.sourcePath?.startsWith("/") ? item.target.sourcePath : null;
    default:
      return null;
  }
}

function hasDistinctConfigTarget(item: ServiceListItem): boolean {
  return Boolean(directConfigPathOf(item));
}

function ActionIcon({ action }: { action: ServiceActionKind }) {
  switch (action) {
    case "restart":
    case "reload":
      return <RotateCw size={11} className="shrink-0" />;
    case "stop":
      return <Square size={10} className="shrink-0" />;
    case "start":
      return <Play size={10} className="shrink-0" />;
    case "view_config":
    case "test_config":
      return <FileCode2 size={11} className="shrink-0" />;
    case "view_logs":
      return <ScrollText size={11} className="shrink-0" />;
    default:
      return <ChevronRight size={11} className="shrink-0" />;
  }
}

/**
 * 经后端核验的结构化可操作服务列表（`service-list.v1`）。
 *
 * - 只展示后端能力矩阵允许的动作；普通 Markdown 表格绝不走这里。
 * - 所有写操作统一提交类型化请求，经后端重解目标、权限模式、确认卡与执行后只读复查。
 * - 目标未确认的服务只允许「检查」，重启按钮保持禁用并说明原因，不猜执行对象。
 * - 窄窗口优先保留「详情」按钮，其余操作自动收进菜单。
 */
export const ServiceListCard = memo(function ServiceListCard({
  list,
  sessionId,
  onOpenDetail: openDetail,
  onOpenRemotePath,
  onAskServiceIntent,
  panel = false,
  revealFresh = false,
}: {
  list: ServiceListPayload;
  sessionId?: string;
  onOpenDetail?: (item: ServiceListItem) => void;
  onOpenRemotePath?: (path: string, targetSessionId?: string) => void;
  /**
   * 未绑定专用适配器的服务：把「检查」意图交回对话，由通用工具调查。
   *
   * 返回 Promise 时，卡片会等这一轮结束再把「检查中」收敛成完成 / 失败；
   * 测试替身可以只返回 void。
   */
  onAskServiceIntent?: (prompt: string) => unknown;
  /** 右侧列表展示全部结果，使用同一套筛选与操作。 */
  panel?: boolean;
  revealFresh?: boolean;
}) {
  const { t, i18n } = useTranslation();
  const currentWorkspaceId = useExtremeStore((s) => s.workspaceId);
  /** 每台服务器最近一次已知连接：服务动作按它解析目标，而不是页面当前会话。 */
  const connections = useExtremeStore((s) => s.connections);
  const permissions = useExtremePermissionsStore();
  const permissionFor = useCallback((item?: ServiceListItem) => effectivePermission(
    permissions, item?.workspaceId ?? list.workspaceId ?? currentWorkspaceId, item?.serverId ?? list.serverId,
  ), [permissions, list.workspaceId, list.serverId, currentWorkspaceId]);
  const updateServiceItem = useExtremeStore((s) => s.updateServiceItemInWorkspace);
  const activeDetail = useExtremeStore((s) => {
    const ws = list.workspaceId ?? s.workspaceId;
    if (!ws || ws !== s.workspaceId || s.paneView === "hidden" || paneKind(s.paneTab) !== "services") return null;
    return s.serviceDetailTargetByWorkspace[ws]?.service ?? null;
  });

  const rootRef = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  const { openMenu, setOpenMenu, menuRef, showMenu } = useServiceMenu();
  const ownerId = list.workspaceId ?? currentWorkspaceId;
  const scroller = useRef<HTMLDivElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const selection = useServiceListPanel(s => panel && ownerId ? s.selections[ownerId] : undefined);
  const saved = selection?.listId === list.listId ? selection.view : undefined;
  const [searchQuery, setSearchQuery] = useState(saved?.searchQuery ?? "");
  const [statusFilter, setStatusFilter] = useState<ServiceFilter>(saved?.statusFilter ?? "all");
  useLayoutEffect(() => {
    const node = scroller.current;
    if (!node || selection?.mode !== "list") return;
    setSearchQuery(saved?.searchQuery ?? "");
    setStatusFilter(saved?.statusFilter ?? "all");
    node.scrollTop = saved?.scrollTop ?? 0;
    if (saved?.focusId && document.activeElement === document.body) {
      const row = Array.from(node.querySelectorAll<HTMLElement>("[data-service-id]"))
        .find(el => el.dataset.serviceId === saved.focusId);
      row?.querySelector<HTMLButtonElement>("[data-service-detail]")?.focus({ preventScroll: true });
    }
  }, [selection, saved]);
  const rememberList = useCallback((item: ServiceListItem) => {
    if (!ownerId || useExtremeStore.getState().workspaceId !== ownerId) return;
    const node = scroller.current;
    const activeRow = document.activeElement?.closest<HTMLElement>("[data-service-id]");
    useServiceListPanel.getState().showDetail(ownerId, list.listId, {
      searchQuery, statusFilter, scrollTop: node?.scrollTop ?? 0,
      focusId: activeRow && node?.contains(activeRow) && activeRow.dataset.serviceId === item.serviceId
        ? item.serviceId : undefined,
    });
  }, [list.listId, ownerId, searchQuery, statusFilter]);
  const onOpenDetail = openDetail && ((item: ServiceListItem) => {
    rememberList(item);
    openDetail(item);
  });
  const { expanded, transition, toggle, settle } = useServiceExpansion();
  const [rowStates, setRowStates] = useState<Record<string, RowActionState>>({});
  const [pendingApprovals, setPendingApprovals] = useState<Record<string, ServiceActionApproval>>(
    {},
  );
  /** 同步防双击锁：点击瞬间立即置位，避免等待 await 期间二次提交。 */
  const inFlightRef = useRef(new Set<string>());
  /** 成功/取消等瞬态徽标的自动消退定时器。 */
  const rowFadeTimersRef = useRef<Map<string, number>>(new Map());
  /** 卸载 / 切会话守卫：迟到的异步响应不再写回当前组件。 */
  const mountedRef = useRef(true);
  const scopeRef = useRef(`${list.listId}:${list.workspaceId ?? ""}`);
  scopeRef.current = `${list.listId}:${list.workspaceId ?? ""}`;

  useEffect(() => {
    mountedRef.current = true;
    const timers = rowFadeTimersRef.current;
    return () => {
      mountedRef.current = false;
      for (const timer of timers.values()) window.clearTimeout(timer);
      timers.clear();
    };
  }, []);

  useEffect(() => {
    const el = rootRef.current;
    if (!el || typeof ResizeObserver === "undefined") return undefined;
    const observer = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width ?? 0;
      setCompact(width > 0 && width < 520);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const setRowState = useCallback((serviceId: string, state: RowActionState) => {
    if (!mountedRef.current) return;
    const prevTimer = rowFadeTimersRef.current.get(serviceId);
    if (prevTimer !== undefined) {
      window.clearTimeout(prevTimer);
      rowFadeTimersRef.current.delete(serviceId);
    }
    setRowStates((prev) => ({ ...prev, [serviceId]: state }));
    /*
     * 重启的"命令结果 + 状态核查"要留给人看，不跟着瞬时徽标一起消失；
     * 其它成功 / 拒绝仍按原节奏消退。
     */
    const persistent = state.phase === "succeeded" && state.action === "restart";
    if (!persistent && (state.phase === "succeeded" || state.phase === "denied")) {
      const timer = window.setTimeout(() => {
        rowFadeTimersRef.current.delete(serviceId);
        if (!mountedRef.current) return;
        setRowStates((prev) => {
          const cur = prev[serviceId];
          if (!cur || cur.phase !== state.phase) return prev;
          return { ...prev, [serviceId]: { phase: "idle" } };
        });
      }, 3600);
      rowFadeTimersRef.current.set(serviceId, timer);
    }
  }, []);

  /**
   * 这份服务记录所属服务器（`item.serverId` 优先，其次卡片所属服务器）。
   *
   * 服务身份必须和服务器一起用：同名容器 / unit 在另一台机器上完全可能是
   * 另一个东西。
   */
  const ownerServerOf = useCallback(
    (item: ServiceListItem) => item.serverId ?? list.serverId ?? null,
    [list.serverId],
  );

  /**
   * 这台服务器**当前**的连接。
   *
   * 只认 `connections[serverId]`，绝不退回页面级 `sessionId`：页面上的那条
   * 连接可能属于另一台服务器，拿它核验 / 重启会把动作发到错误的机器上。
   * 服务器没连接时返回记录自带的会话（同一台机器上的旧连接），而不是别人的。
   */
  const itemSession = useCallback(
    (item: ServiceListItem) => {
      const owner = ownerServerOf(item);
      if (!owner) return item.sessionId || sessionId || "";
      return connections[owner]?.sessionId ?? item.sessionId ?? "";
    },
    [connections, ownerServerOf, sessionId],
  );

  const targetSessionFor = useCallback(
    (item: ServiceListItem) => itemSession(item),
    [itemSession],
  );

  const needsReverify = useCallback(
    (item: ServiceListItem) => {
      if (item.fromHistory) return true;
      const live = itemSession(item);
      if (!live) return true;
      if (item.sessionId && item.sessionId !== live) return true;
      return false;
    },
    [itemSession],
  );

  const handleReverify = useCallback(
    async (item: ServiceListItem) => {
      if (inFlightRef.current.has(item.serviceId)) return;
      const target = itemSession(item);
      if (!target) {
        setRowState(item.serviceId, {
          phase: "failed",
          message: t("这台服务器当前没有连接，无法重新核验。"),
        });
        return;
      }
      const scope = scopeRef.current;
      inFlightRef.current.add(item.serviceId);
      setOpenMenu(null);
      setRowState(item.serviceId, { phase: "verifying", kind: "check" });
      try {
        const permissionMode = permissionFor(item);
        const fresh = await opsApi.extremeServiceReverify({
          service: item,
          sessionId: target,
          permissionMode,
          autoApproveWrites: permissionMode === "full",
        });
        if (!mountedRef.current || scopeRef.current !== scope) return;
        updateServiceItem(list.workspaceId ?? currentWorkspaceId, fresh);
        setRowState(item.serviceId, {
          phase: "succeeded",
          kind: "check",
          message: t("检查完成"),
        });
      } catch (err) {
        if (!mountedRef.current || scopeRef.current !== scope) return;
        setRowState(item.serviceId, {
          phase: "failed",
          message: err instanceof Error ? err.message : t("重新核验失败"),
        });
      } finally {
        inFlightRef.current.delete(item.serviceId);
      }
    },
    [currentWorkspaceId, itemSession, list.workspaceId, permissionFor, setRowState, t, updateServiceItem],
  );

  /**
   * 「检查」：只读重查，把结果交回对话（通用工具）而不是在这里猜命令。
   *
   * 等待模型这一轮跑完再收尾：过程中卡片显示「检查中」，失败 / 未发出时保留
   * 可读原因；它**不执行任何写操作**，重启仍要走确认后的适配器动作。
   */
  const handleCheck = useCallback(
    async (item: ServiceListItem, prompt: string) => {
      if (!onAskServiceIntent || inFlightRef.current.has(item.serviceId)) return;
      if (!itemSession(item)) {
        setRowState(item.serviceId, {
          phase: "failed",
          kind: "check",
          message: t("连接已断开，请先连接服务器"),
        });
        return;
      }
      const scope = scopeRef.current;
      inFlightRef.current.add(item.serviceId);
      setOpenMenu(null);
      setRowState(item.serviceId, { phase: "verifying", kind: "check", message: t("检查中…") });
      try {
        const outcome = await onAskServiceIntent(prompt);
        if (!mountedRef.current || scopeRef.current !== scope) return;
        if (outcome === false) {
          setRowState(item.serviceId, {
            phase: "failed",
            kind: "check",
            message: t("检查请求未能发出"),
          });
          return;
        }
        setRowState(item.serviceId, {
          phase: "succeeded",
          kind: "check",
          message: t("检查完成"),
        });
      } catch (err) {
        if (!mountedRef.current || scopeRef.current !== scope) return;
        setRowState(item.serviceId, {
          phase: "failed",
          kind: "check",
          message: err instanceof Error ? err.message : t("检查失败"),
        });
      } finally {
        inFlightRef.current.delete(item.serviceId);
      }
    },
    [itemSession, onAskServiceIntent, setRowState, t],
  );

  const runExecute = useCallback(
    async (
      item: ServiceListItem,
      params: {
        approvalId?: string;
        executionToken?: string;
        action: ServiceActionKind;
        approved: boolean;
        execSessionId: string;
      },
    ) => {
      const scope = scopeRef.current;
      setRowState(item.serviceId, {
        phase: params.approved ? "running" : "denied",
        action: params.action,
      });
      try {
        const permissionMode = permissionFor(item);
        const result = await opsApi.extremeServiceActionExecute({
          approvalId: params.approvalId ?? null,
          executionToken: params.executionToken ?? null,
          serviceId: item.serviceId,
          action: params.action,
          sessionId: params.execSessionId,
          approved: params.approved,
          permissionMode,
          autoApproveWrites: permissionMode === "full",
        });
        if (!mountedRef.current || scopeRef.current !== scope) return;
        if (result.updatedItem) {
          updateServiceItem(list.workspaceId ?? currentWorkspaceId, result.updatedItem);
        }
        const phase: RowActionPhase =
          result.state === "succeeded"
            ? "succeeded"
            : result.state === "unverified"
              ? "unverified"
              : result.state === "denied"
                ? "denied"
                : "failed";
        setRowState(item.serviceId, {
          phase,
          message: result.message,
          action: params.action,
          verifiedStatus: result.updatedItem
            ? serviceStatusLabel(result.updatedItem.status, result.updatedItem.statusText, t)
            : undefined,
        });
      } catch (err) {
        if (!mountedRef.current || scopeRef.current !== scope) return;
        setRowState(item.serviceId, {
          phase: "unverified",
          message: err instanceof Error ? err.message : t("执行结果未知，请复查状态"),
          action: params.action,
        });
      }
    },
    [currentWorkspaceId, list.workspaceId, permissionFor, setRowState, t, updateServiceItem],
  );

  const handleAction = useCallback(
    async (item: ServiceListItem, spec: ServiceActionSpec) => {
      setOpenMenu(null);
      if (spec.action === "detail") {
        onOpenDetail?.(item);
        return;
      }
      if (spec.action === "view_config") {
        const directPath = directConfigPathOf(item);
        if (directPath && onOpenRemotePath) {
          onOpenRemotePath(directPath, targetSessionFor(item));
          return;
        }
        const ws = item.workspaceId ?? list.workspaceId ?? currentWorkspaceId;
        if (onOpenDetail) {
          onOpenDetail(item);
          if (ws) {
            useExtremeStore.setState((state) => {
              const cur = state.serviceDetailTargetByWorkspace[ws];
              if (!cur || cur.service.serviceId !== item.serviceId) return state;
              return {
                serviceDetailTargetByWorkspace: {
                  ...state.serviceDetailTargetByWorkspace,
                  [ws]: { ...cur, focusSection: "config" },
                },
              };
            });
          }
        } else if (ws) {
          rememberList(item);
          useExtremeStore.getState().openServiceDetail(ws, item, { focusSection: "config" });
        }
        return;
      }
      if (spec.action === "view_logs") {
        const source = logSourceForService(item);
        const ws = item.workspaceId ?? list.workspaceId ?? currentWorkspaceId;
        if (source && ws && itemSession(item)) {
          const store = useExtremeStore.getState();
          store.setLogSource(ws, source);
          store.openPane("logs");
          return;
        }
        onOpenDetail?.(item);
        return;
      }

      // 防双击与重复提交：同一 serviceId 正在处理中直接忽略。
      if (inFlightRef.current.has(item.serviceId)) return;
      if (pendingApprovals[item.serviceId]) return;

      const scope = scopeRef.current;
      const execSession = targetSessionFor(item);
      inFlightRef.current.add(item.serviceId);
      setRowState(item.serviceId, { phase: "running", action: spec.action });

      try {
        const permissionMode = permissionFor(item);
        const decision = await opsApi.extremeServiceActionPrepare({
          serviceId: item.serviceId,
          service: item,
          action: spec.action,
          workspaceId: item.workspaceId ?? list.workspaceId ?? currentWorkspaceId,
          serverId: item.serverId ?? list.serverId ?? null,
          sessionId: execSession,
          permissionMode,
          autoApproveWrites: permissionMode === "full",
          locale: i18n.language,
        });
        if (!mountedRef.current || scopeRef.current !== scope) return;

        if (decision.kind === "blocked") {
          setRowState(item.serviceId, {
            phase: "failed",
            message: decision.message,
            action: spec.action,
          });
          return;
        }
        if (decision.kind === "confirm") {
          setPendingApprovals((prev) => ({
            ...prev,
            [item.serviceId]: decision.approval,
          }));
          setRowState(item.serviceId, {
            phase: "waiting_approval",
            message: decision.approval.summary,
            action: spec.action,
          });
          return;
        }
        // Full 模式下允许直接执行的常规写动作（单次执行令牌）。
        await runExecute(item, {
          executionToken: decision.executionToken,
          action: spec.action,
          approved: true,
          execSessionId: execSession,
        });
      } catch (err) {
        if (!mountedRef.current || scopeRef.current !== scope) return;
        setRowState(item.serviceId, {
          phase: "failed",
          message: err instanceof Error ? err.message : t("操作准备失败"),
          action: spec.action,
        });
      } finally {
        inFlightRef.current.delete(item.serviceId);
      }
    },
    [
      currentWorkspaceId,
      i18n.language,
      list.serverId,
      list.workspaceId,
      onOpenDetail,
      rememberList,
      onOpenRemotePath,
      pendingApprovals,
      permissionFor,
      runExecute,
      itemSession,
      setRowState,
      t,
      targetSessionFor,
    ],
  );

  const handleDecideApproval = useCallback(
    async (item: ServiceListItem, approval: ServiceActionApproval, allow: boolean) => {
      if (inFlightRef.current.has(item.serviceId)) return;
      inFlightRef.current.add(item.serviceId);
      setPendingApprovals((prev) => {
        const next = { ...prev };
        delete next[item.serviceId];
        return next;
      });
      try {
        await runExecute(item, {
          approvalId: approval.approvalId,
          action: approval.action,
          approved: allow,
          execSessionId: approval.sessionId || targetSessionFor(item),
        });
      } finally {
        inFlightRef.current.delete(item.serviceId);
      }
    },
    [runExecute, targetSessionFor],
  );

  // Keep a way out of the filter even if a refreshed list shrinks below the preview size.
  const filtered = Boolean(searchQuery) || statusFilter !== "all";
  const showFilterBar = list.items.length >= SERVICE_PREVIEW_COUNT || filtered;
  const matching = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return list.items.filter((item) => {
      if (!q) return true;
      return (
        item.name.toLowerCase().includes(q) ||
        item.summary.toLowerCase().includes(q) ||
        item.kind.toLowerCase().includes(q) ||
        kindLabel(item, t).toLowerCase().includes(q) ||
        (item.ports ?? []).some((p) => p.toLowerCase().includes(q)) ||
        (item.configPaths ?? []).some((p) => p.toLowerCase().includes(q)) ||
        (item.evidence ?? []).some((e) => e.toLowerCase().includes(q))
      );
    });
  }, [list.items, searchQuery, t]);
  const counts: Record<ServiceFilter, number> = {
    all: matching.length, running: 0, issue: 0, enabled: 0, restarting: 0, unknown: 0,
  };
  for (const item of matching) counts[serviceGroup(item.status)]++;
  const visibleItems = statusFilter === "all" ? matching : matching.filter(item => serviceGroup(item.status) === statusFilter);
  const clearSearch = () => {
    setSearchQuery("");
    searchInput.current?.focus();
  };
  const displayedItems = panel || expanded || transition === "closing" ? visibleItems : visibleItems.slice(0, SERVICE_PREVIEW_COUNT);

  const activeApprovals = list.items
    .map((item) => ({ item, approval: pendingApprovals[item.serviceId] }))
    .filter((entry): entry is { item: ServiceListItem; approval: ServiceActionApproval } =>
      Boolean(entry.approval),
    );

  const card = (
    <ServiceCardReveal
      key={scopeRef.current}
      fresh={revealFresh && list.items.some((item) => !item.fromHistory)}
      panel={panel}
    >
    <div
      ref={rootRef}
      data-testid="service-list-card"
      data-list-id={list.listId}
      data-compact={compact ? "true" : "false"}
      className="my-2.5 min-h-0 w-full min-w-0 rounded-[12px] bg-fg/[0.03] p-1.5"
    >
      {/* 卡片顶栏：标题 + 计数 + 绑定服务器 */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5">
        <div className="flex min-w-0 items-center gap-2">
          <Server size={13} className="shrink-0 text-accent" />
          <span className="truncate text-12 font-semibold text-fg">{list.title}</span>
          <span className="shrink-0 rounded-full bg-fg/[0.06] px-1.5 py-0.5 text-10 tabular-nums text-fg-subtle">
            {showFilterBar && visibleItems.length !== list.items.length
              ? `${visibleItems.length}/${list.items.length}`
              : list.items.length}
          </span>
        </div>
        <div className="flex items-center gap-1.5 text-11 text-fg-subtle">
          <span className="truncate" title={list.serverName}>
            {list.serverName}
          </span>
          {permissionFor() === "readonly" && (
            <span className="rounded-full bg-fg/[0.06] px-2 py-0.5 text-10 text-fg-muted">
              {t("只读模式")}
            </span>
          )}
          {!panel && ownerId && (
            <button
              type="button"
              data-testid="service-list-open-panel"
              onClick={() => {
                if (useExtremeStore.getState().workspaceId !== ownerId) return;
                useServiceListPanel.getState().showList(ownerId, list.listId, { searchQuery, statusFilter, scrollTop: 0 });
                useExtremeStore.getState().openPane("services");
              }}
              className="shrink-0 cursor-pointer rounded-md px-2 py-1 text-fg-muted hover:bg-fg/[0.08] hover:text-fg"
            >
              {t("在右侧查看")}
            </button>
          )}
        </div>
      </div>

      {/* 长列表轻量筛选栏（仅 ≥ 6 项时出现，保持短列表极简） */}
      {showFilterBar && (
        <div
          data-testid="service-list-filter-bar"
          className="mb-1 flex flex-wrap items-center gap-1.5 px-2 pb-1"
        >
          <div className="relative flex min-w-[140px] flex-1 items-center">
            <Search size={11} className="pointer-events-none absolute left-2.5 text-fg-subtle" />
            <input
              ref={searchInput}
              type="text"
              value={searchQuery}
              onKeyDown={e => {
                if (e.key !== "Escape" || e.nativeEvent.isComposing || !searchQuery) return;
                e.preventDefault();
                e.stopPropagation();
                clearSearch();
              }}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder={t("搜索服务名或摘要…")}
              aria-label={t("搜索服务")}
              className="h-7 w-full rounded-[8px] bg-fg/[0.045] pl-7 pr-6 text-11 text-fg placeholder:text-fg-subtle outline-none transition-colors focus:bg-fg/[0.07]"
            />
            {searchQuery && (
              <button
                type="button"
                aria-label={t("清除搜索")}
                onClick={clearSearch}
                className="absolute right-1.5 grid size-4 cursor-pointer place-items-center rounded text-fg-subtle hover:text-fg"
              >
                <X size={10} />
              </button>
            )}
          </div>
          <div role="group" aria-label={t("服务状态")} className="flex flex-wrap items-center gap-1">
            {(
              [
                ["all", t("全部")],
                ["running", t("运行中")],
                ["issue", t("异常/停止")],
                ["restarting", t("重启中")],
                ["unknown", t("未知")],
                ["enabled", t("已启用")],
              ] as const
            ).filter(([key]) => key === "all" || key === "running" || key === "issue" || key === statusFilter || counts[key])
            .map(([key, label]) => (
              <button
                key={key}
                type="button"
                data-testid={`service-filter-${key}`}
                aria-pressed={statusFilter === key}
                onClick={() => setStatusFilter(key)}
                className={cn(
                  "inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-lg px-2 text-11 font-medium transition-colors focus-visible:outline-accent",
                  statusFilter === key
                    ? "bg-fg/[0.085] text-fg hover:bg-fg/[0.105]"
                    : "text-fg-subtle hover:bg-fg/[0.055] hover:text-fg",
                )}
              >
                {label}
                <span className={cn("tabular-nums", key === "issue" && counts.issue > 0 ? "text-warning" : "opacity-75")}>
                  {counts[key]}
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* 结构化服务列表：紧凑双行信息 + 右侧固定操作区，杜绝长名称竖排挤压 */}
      <div role="list" className="mt-0.5 flex flex-col gap-0.5">
        {visibleItems.length === 0 && (
          <div className="flex flex-wrap items-center justify-center gap-2 px-3 py-3 text-12 text-fg-muted">
            <span role="status">{filtered ? t("没有匹配当前筛选条件的服务") : t("本次未返回服务记录")}</span>
            {filtered && <button type="button" data-testid="service-filter-clear"
              className="cursor-pointer rounded-md px-2 py-1 text-fg hover:bg-fg/[0.07] focus-visible:outline-accent"
              onClick={() => { setStatusFilter("all"); clearSearch(); }}>{t("清除筛选")}</button>}
          </div>
        )}
        <ServiceRows panel={panel} transition={transition} settle={settle}>
        {displayedItems.map((item) => {
          const isSelected = activeDetail?.serviceId === item.serviceId &&
            (activeDetail.serverId ? activeDetail.serverId === ownerServerOf(item)
              : Boolean(activeDetail.sessionId && activeDetail.sessionId === item.sessionId));
          const rowState = rowStates[item.serviceId] ?? { phase: "idle" as RowActionPhase };
          const badge = phaseBadge(rowState, t);
          const busy =
            rowState.phase === "running" ||
            rowState.phase === "verifying" ||
            rowState.phase === "waiting_approval";
          const stale = needsReverify(item);

          const effectiveActions = item.actions.map((spec) => {
            if (!isMutatingAction(spec.action)) return spec;
            if (stale) {
              return {
                ...spec,
                enabled: false,
                disabledReason: !itemSession(item) ? "disconnected" : "history_unverified",
              };
            }
            if (permissionFor(item) === "readonly") {
              return { ...spec, enabled: false, disabledReason: "read_only" };
            }
            return spec;
          });

          const detailSpec = effectiveActions.find((a) => a.action === "detail") ?? {
            action: "detail" as ServiceActionKind,
            risk: "read",
            enabled: true,
          };
          const isContainer =
            item.kind === "docker" || item.kind === "compose" || item.kind === "podman";
          const otherSpecs = effectiveActions.filter((a) => {
            if (a.action === "detail") return false;
            // 「查看配置」若只能回退打开右侧详情面板，则与「详情」功能重复，不再单独露出或塞进 ⋯ 菜单。
            if (a.action === "view_config" && !hasDistinctConfigTarget(item)) return false;
            // Docker / Compose / Podman 实时日志已在详情页内提供；无实时日志流源的「查看日志」同样仅回退详情，一并去重。
            if (a.action === "view_logs" && (isContainer || !logSourceForService(item))) return false;
            return true;
          });
          // 常规宽度仅把最高频 1~2 个主动作直接外露，其余收进 ⋯ 菜单，避免挤占名称与摘要宽度；
          // 窄窗口仅保留「详情」，其余全部收进菜单。
          const inlineCount = isContainer ? 2 : 1;
          const inlineSpecs = compact ? [] : otherSpecs.slice(0, inlineCount);
          const overflowSpecs = compact ? otherSpecs : otherSpecs.slice(inlineCount);
          /*
           * 未适配服务：只给「检查」。重启必须等检查确认实际管理方式后才出现
           * （后端会按新的 target 生成类型化重启动作）；在此之前不猜容器名 / unit。
           */
          const liveSession = itemSession(item);
          const aiIntents =
            item.target.kind === "unknown" && onAskServiceIntent
              ? [
                  {
                    id: "inspect" as const,
                    label: t("检查"),
                    enabled: Boolean(liveSession),
                    disabledReason: !liveSession
                      ? ("disconnected" as string | undefined)
                      : undefined,
                    prompt: t(
                      "只读检查服务器「{{server}}」上的服务「{{name}}」：确认其实际运行方式、加载的配置文件路径、监听端口与日志位置，并用结构化服务卡片更新结果；不要修改任何配置或运行状态。",
                      { server: item.serverName, name: item.name },
                    ),
                  },
                  {
                    id: "restart" as const,
                    label: t("重启"),
                    enabled: false,
                    disabledReason: !liveSession ? "disconnected" : "target_unconfirmed",
                    prompt: "",
                  },
                ]
              : [];
          const inlineAiIntents = compact ? [] : aiIntents;
          const overflowAiIntents = compact ? aiIntents : [];
          const openActions = (button: HTMLButtonElement, focus?: "first" | "last") => {
            const fallback = () => showMenu(button, item.serviceId, focus);
            const scope = scopeRef.current;
            const valid = () => mountedRef.current && scopeRef.current === scope &&
              !inFlightRef.current.has(item.serviceId) && button.closest("[data-service-id]")?.getAttribute("data-service-id") === item.serviceId;
            if (!choiceMenu(button, [
              ...overflowSpecs.map(spec => ({
                label: actionLabel(spec.action, t),
                disabled: busy || !spec.enabled,
                subtitle: spec.enabled ? undefined : disabledReasonText(spec.disabledReason, t),
                danger: spec.action === "stop",
                select: () => { if (valid()) void handleAction(item, spec); },
              })),
              ...overflowAiIntents.map(intent => ({
                label: intent.label,
                disabled: busy || !intent.enabled,
                subtitle: intent.enabled ? undefined : disabledReasonText(intent.disabledReason, t),
                select: () => { if (valid() && intent.id === "inspect") void handleCheck(item, intent.prompt); },
              })),
            ], fallback)) fallback();
          };
          const verifiedConfigs = (item.configPaths ?? []).filter((p) => p.startsWith("/"));
          const verifiedPorts = (item.ports ?? []).filter((port) => port && !item.summary?.includes(port));
          const verifiedEvidence = (item.evidence ?? []).filter((source) =>
            source && !((item.kind === "docker" || item.kind === "compose") && (source === "docker ps -a" || source === "docker inspect")),
          );
          const hasVerifiedMeta =
            verifiedConfigs.length > 0 || verifiedPorts.length > 0 || verifiedEvidence.length > 0;

          return (
            <div
              key={item.serviceId}
              role="listitem"
              data-service-id={item.serviceId}
              data-service-server={item.serverName}
              data-selected={isSelected ? "true" : undefined}
              className={cn(
                "group flex items-center justify-between gap-3 rounded-[10px] px-2.5 py-2 transition-colors duration-150",
                isSelected
                  ? "bg-fg/[0.085] text-fg hover:bg-fg/[0.105]"
                  : "hover:bg-fg/[0.055]",
              )}
            >
              {/* 左侧信息区：第一行 名称 + 类型 + 状态；第二行 单行省略摘要；点击非选区空白可直达详情 */}
              <div
                className="min-w-0 flex-1 cursor-pointer"
                onClick={() => {
                  const sel = typeof window !== "undefined" ? window.getSelection()?.toString() : "";
                  if (sel && sel.length > 0) return;
                  void handleAction(item, detailSpec);
                }}
              >
                <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1">
                  <span
                    title={item.name}
                    className="min-w-0 max-w-full truncate font-mono text-12 font-semibold text-fg select-text"
                  >
                    {item.name}
                  </span>
                  <span title={kindLabel(item, t)} className="max-w-full truncate rounded-[6px] bg-fg/[0.06] px-1.5 py-0.5 text-10 font-medium text-fg-muted">
                    {kindLabel(item, t)}
                  </span>
                  <span
                    className={cn(
                      "max-w-full truncate rounded-[6px] px-2 py-0.5 text-11 font-medium",
                      statusTone(item.status),
                    )}
                    title={serviceStatusLabel(item.status, item.statusText, t)}
                  >
                    {serviceStatusLabel(item.status, item.statusText, t)}
                  </span>
                  {item.serverName !== list.serverName && (
                    <span title={item.serverName} className="max-w-full truncate rounded-[6px] bg-fg/[0.05] px-1.5 py-0.5 text-10 text-fg-subtle">
                      {item.serverName}
                    </span>
                  )}
                  {badge && (
                    <span
                      data-testid={`service-row-phase-${item.serviceId}`}
                      className={cn(
                        "inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-10 font-medium",
                        badge.cls,
                      )}
                      title={rowState.message}
                    >
                      {(rowState.phase === "running" || rowState.phase === "verifying") && (
                        <Loader2 size={10} className="animate-spin" />
                      )}
                      {rowState.phase === "succeeded" && <Check size={10} />}
                      {badge.text}
                    </span>
                  )}
                </div>

                {item.summary && (
                  <p
                    title={serviceSummaryText(item, t)}
                    className="mt-0.5 truncate pl-3 text-11 text-fg-subtle select-text"
                  >
                    {serviceSummaryText(item, t)}
                  </p>
                )}

                {/* 未确认目标时的明确引导：disabled 按钮在部分 WebView 里不弹 tooltip */}
                {item.target.kind === "unknown" && (
                  <p
                    data-testid={`service-target-hint-${item.serviceId}`}
                    className="mt-0.5 pl-3 text-10 leading-snug text-fg-subtle/90"
                  >
                    {t("重启目标待确认，请先检查")}
                  </p>
                )}

                {hasVerifiedMeta && (
                  <div
                    data-testid={`service-meta-${item.serviceId}`}
                    className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1.5 pl-3 text-11 leading-relaxed text-fg-subtle"
                  >
                    {verifiedConfigs.slice(0, 2).map((path, index) => (
                      <span key={path} className="inline-flex min-w-0 max-w-full items-center gap-1">
                        <FileCode2 size={11} className="shrink-0 opacity-75" />
                        {!stale && Boolean(itemSession(item)) && onOpenRemotePath ? (
                          <button
                            type="button"
                            data-testid={`service-config-path-${item.serviceId}${index ? "-" + index : ""}`}
                            title={path}
                            onClick={(event) => {
                              event.stopPropagation();
                              onOpenRemotePath(path, targetSessionFor(item));
                            }}
                            className="min-w-0 cursor-pointer truncate font-mono text-accent hover:underline"
                          >
                            {verifiedConfigs.length > 1 ? path.split("/").pop() : path}
                          </button>
                        ) : (
                          <span title={path} className="min-w-0 truncate font-mono text-fg-muted select-text">
                            {path}
                          </span>
                        )}
                      </span>
                    ))}
                    {verifiedConfigs.length > 2 && (
                      <span title={verifiedConfigs.slice(2).join("\n")}>+{verifiedConfigs.length - 2}</span>
                    )}
                    {verifiedPorts.length > 0 && (
                      <span
                        title={verifiedPorts.join(", ")}
                        className="truncate font-mono text-10 text-fg-subtle select-text"
                      >
                        {t("端口")}：{verifiedPorts.slice(0, 3).join(", ")}
                        {verifiedPorts.length > 3 ? ` +${verifiedPorts.length - 3}` : ""}
                      </span>
                    )}
                    {verifiedEvidence.length > 0 && (
                      <span
                        title={verifiedEvidence.join(" · ")}
                        className="truncate text-10 text-fg-subtle/85 select-text"
                      >
                        {t("验证来源")}：{verifiedEvidence.slice(0, 2).join(" · ")}
                      </span>
                    )}
                  </div>
                )}

                {(() => {
                  const lines = restartResultLines(rowState, t);
                  if (lines) {
                    return (
                      <div
                        data-testid={`service-restart-result-${item.serviceId}`}
                        className="mt-1 space-y-0.5 pl-3 text-10 leading-snug select-text"
                      >
                        <p className="text-fg-muted">{lines.primary}</p>
                        {lines.secondary && <p className="text-fg-subtle">{lines.secondary}</p>}
                        {rowState.phase !== "succeeded" && rowState.message && (
                          <p className="text-fg-subtle">{rowState.message}</p>
                        )}
                      </div>
                    );
                  }
                  if (
                    rowState.message &&
                    (rowState.phase === "failed" ||
                      rowState.phase === "unverified" ||
                      rowState.phase === "denied")
                  ) {
                    return (
                      <p className="mt-1 pl-3 text-10 leading-snug text-fg-muted select-text">
                        {rowState.message}
                      </p>
                    );
                  }
                  return null;
                })()}
              </div>

              {/* 最右侧「操作」区：始终垂直居中对齐，窄窗口优先保留「详情」 */}
              <div className="relative flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  data-service-detail=""
                  data-testid={`service-detail-btn-${item.serviceId}`}
                  onClick={() => void handleAction(item, detailSpec)}
                  className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[8px] bg-fg/[0.06] px-2.5 text-11 font-medium text-fg transition-colors hover:bg-fg/[0.11]"
                >
                  <ChevronRight size={11} className="shrink-0" />
                  {t("详情")}
                </button>

                {stale && Boolean(itemSession(item)) && (
                  <button
                    type="button"
                    data-testid={`service-reverify-btn-${item.serviceId}`}
                    disabled={busy}
                    onClick={() => void handleReverify(item)}
                    className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[8px] bg-accent/12 px-2.5 text-11 font-medium text-accent transition-colors hover:bg-accent/20 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RefreshCw size={10} className={cn(rowState.phase === "verifying" && "animate-spin")} />
                    {t("重新核验")}
                  </button>
                )}

                {inlineSpecs.map((spec) => {
                  const isDisabled = busy || !spec.enabled;
                  const tip = !spec.enabled
                    ? disabledReasonText(spec.disabledReason, t)
                    : actionLabel(spec.action, t);
                  return (
                    <button
                      key={spec.action}
                      type="button"
                      data-testid={`service-action-${item.serviceId}-${spec.action}`}
                      disabled={isDisabled}
                      title={tip}
                      onClick={() => void handleAction(item, spec)}
                      className={cn(
                        "inline-flex h-7 items-center gap-1 rounded-[8px] px-2.5 text-11 font-medium transition-colors",
                        isDisabled
                          ? "cursor-not-allowed bg-fg/[0.03] text-fg-subtle opacity-50"
                          : spec.action === "stop"
                            ? "cursor-pointer bg-danger/10 text-danger hover:bg-danger/18"
                            : "cursor-pointer bg-fg/[0.06] text-fg hover:bg-fg/[0.11]",
                      )}
                    >
                      <ActionIcon action={spec.action} />
                      <span>{actionLabel(spec.action, t)}</span>
                    </button>
                  );
                })}

                {inlineAiIntents.map((intent) => {
                  const isDisabled = busy || !intent.enabled;
                  const tip = !intent.enabled
                    ? disabledReasonText(intent.disabledReason, t)
                    : intent.label;
                  return (
                    <button
                      key={intent.id}
                      type="button"
                      data-testid={`service-ai-${intent.id}-${item.serviceId}`}
                      disabled={isDisabled}
                      title={tip}
                      onClick={() => {
                        if (intent.id === "inspect") void handleCheck(item, intent.prompt);
                      }}
                      className={cn(
                        "inline-flex h-7 items-center gap-1 rounded-[8px] px-2.5 text-11 font-medium transition-colors",
                        isDisabled
                          ? "cursor-not-allowed bg-fg/[0.03] text-fg-subtle opacity-50"
                          : "cursor-pointer bg-fg/[0.06] text-fg hover:bg-fg/[0.11]",
                      )}
                    >
                      {intent.id === "inspect" ? (
                        <Search size={11} className="shrink-0" />
                      ) : (
                        <RotateCw size={11} className="shrink-0" />
                      )}
                      <span>{intent.label}</span>
                    </button>
                  );
                })}

                {(overflowSpecs.length > 0 || overflowAiIntents.length > 0) && (
                  <>
                    <button
                      type="button"
                      aria-haspopup="menu"
                      aria-expanded={openMenu?.id === item.serviceId}
                      aria-label={t("更多操作")}
                      data-testid={`service-more-btn-${item.serviceId}`}
                      onKeyDown={event => {
                        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
                        event.preventDefault();
                        event.stopPropagation();
                        openActions(event.currentTarget, event.key === "ArrowDown" ? "first" : "last");
                      }}
                      onClick={event => {
                        if (openMenu?.id === item.serviceId) setOpenMenu(null);
                        else openActions(event.currentTarget, event.detail === 0 ? "first" : undefined);
                      }}
                      className="inline-flex size-7 cursor-pointer items-center justify-center rounded-[8px] bg-fg/[0.06] text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
                    >
                      <MoreHorizontal size={13} />
                    </button>
                    {openMenu?.id === item.serviceId && (
                      <div
                        role="menu"
                        ref={menuRef}
                        style={{ maxHeight: openMenu.maxHeight }}
                        aria-label={item.name + " · " + t("更多操作")}
                        className={cn(
                          "absolute right-0 z-30 min-w-[152px] overflow-y-auto overscroll-contain rounded-[12px] bg-overlay p-1 text-left shadow-[0_14px_36px_-10px_rgb(0_0_0/0.28),0_2px_8px_-1px_rgb(0_0_0/0.1)]",
                          openMenu.flipUp ? "bottom-[calc(100%+4px)]" : "top-[calc(100%+4px)]",
                        )}
                      >
                        {overflowSpecs.map((spec) => {
                          const isDisabled = busy || !spec.enabled;
                          return (
                            <button
                              key={spec.action}
                              type="button"
                              role="menuitem"
                              data-testid={`service-menu-action-${item.serviceId}-${spec.action}`}
                              disabled={isDisabled}
                              title={
                                !spec.enabled
                                  ? disabledReasonText(spec.disabledReason, t)
                                  : undefined
                              }
                              onClick={() => void handleAction(item, spec)}
                              className={cn(
                                // `text-left` 必须显式声明：button 默认居中，
                                // 否则 flex-1 的标签会在整行里居中，和左侧图标脱开。
                                "flex w-full items-center gap-1.5 rounded-[8px] px-2.5 py-1.5 text-left text-11 transition-colors focus-visible:outline-accent",
                                isDisabled
                                  ? "cursor-not-allowed text-fg-subtle opacity-55"
                                  : spec.action === "stop"
                                    ? "cursor-pointer text-danger hover:bg-danger/10"
                                    : "cursor-pointer text-fg hover:bg-fg/[0.08]",
                              )}
                            >
                              {/* 固定图标槽，保证各条目的文字起始位置对齐 */}
                              <span className="flex w-3 shrink-0 items-center justify-center">
                                <ActionIcon action={spec.action} />
                              </span>
                              <span className="min-w-0 flex-1 truncate">
                                {actionLabel(spec.action, t)}
                              </span>
                              {!spec.enabled && (
                                <span className="text-10 text-fg-subtle">
                                  {disabledReasonText(spec.disabledReason, t)}
                                </span>
                              )}
                            </button>
                          );
                        })}
                        {overflowAiIntents.map((intent) => {
                          const isDisabled = busy || !intent.enabled;
                          return (
                            <button
                              key={intent.id}
                              type="button"
                              role="menuitem"
                              data-testid={`service-menu-ai-${intent.id}-${item.serviceId}`}
                              disabled={isDisabled}
                              title={
                                !intent.enabled
                                  ? disabledReasonText(intent.disabledReason, t)
                                  : undefined
                              }
                              onClick={() => {
                                setOpenMenu(null);
                                if (intent.id === "inspect") void handleCheck(item, intent.prompt);
                              }}
                              className={cn(
                                "flex w-full items-center gap-1.5 rounded-[8px] px-2.5 py-1.5 text-left text-11 transition-colors focus-visible:outline-accent",
                                isDisabled
                                  ? "cursor-not-allowed text-fg-subtle opacity-55"
                                  : "cursor-pointer text-fg hover:bg-fg/[0.08]",
                              )}
                            >
                              <span className="flex w-3 shrink-0 items-center justify-center">
                                {intent.id === "inspect" ? (
                                  <Search size={11} className="shrink-0" />
                                ) : (
                                  <RotateCw size={11} className="shrink-0" />
                                )}
                              </span>
                              <span className="min-w-0 flex-1 truncate">{intent.label}</span>
                              {!intent.enabled && (
                                <span className="text-10 text-fg-subtle">
                                  {disabledReasonText(intent.disabledReason, t)}
                                </span>
                              )}
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </>
                )}
              </div>
            </div>
          );
        })}
        </ServiceRows>
      </div>

      {!panel && visibleItems.length > SERVICE_PREVIEW_COUNT && (
        <button
          type="button"
          data-testid="service-list-toggle"
          aria-expanded={expanded}
          onClick={toggle}
          className="mt-1 flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-11 text-fg-muted transition-colors hover:bg-fg/[0.06] hover:text-fg active:bg-fg/[0.1]"
        >
          <ChevronDown size={13} aria-hidden="true" className={cn("transition-transform duration-200 motion-reduce:transition-none", expanded && "rotate-180")} />
          {expanded ? t("收起服务") : t("展开全部 {{count}} 个服务", { count: visibleItems.length })}
        </button>
      )}

      {/* 弹窗确认：居中展示目标服务器、服务、风险影响与固定适配器命令，避免沉在长列表底部看不清 */}
      {(() => {
        const current = activeApprovals[0];
        if (!current) return null;
        const { item, approval } = current;
        const danger = approval.risk === "danger";
        return (
          <Modal
            open
            bare
            width={468}
            className="max-w-[calc(100vw-32px)]"
            title={approval.summary}
            headerPrefix={
              <span
                className={cn(
                  "grid size-9 place-items-center rounded-[10px]",
                  danger
                    ? "bg-danger/12 text-danger"
                    : "bg-warning/14 text-warning",
                )}
                aria-hidden="true"
              >
                {danger ? <ShieldAlert size={18} /> : <AlertTriangle size={18} />}
              </span>
            }
            onClose={() => void handleDecideApproval(item, approval, false)}
          >
            <div
              data-testid={`service-approval-${item.serviceId}`}
              className="flex flex-col gap-3"
            >
              <div className="flex flex-wrap items-center gap-1.5 text-11 text-fg-muted">
                <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5 font-medium text-fg">
                  {approval.server}
                </span>
                <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5">
                  {kindLabel({ kind: approval.serviceKind }, t)}
                </span>
                <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5 font-mono text-fg">
                  {approval.serviceName}
                </span>
              </div>

              <p className="text-12 leading-[1.6] text-fg-muted">{approval.impact}</p>

              <pre className="overflow-x-auto rounded-[10px] bg-fg/[0.045] px-3 py-2.5 font-mono text-11 leading-relaxed text-fg select-text">
                {approval.command}
              </pre>

              <div className="mt-2 flex items-center justify-end gap-2">
                <button
                  type="button"
                  data-testid={`service-approval-deny-${item.serviceId}`}
                  onClick={() => void handleDecideApproval(item, approval, false)}
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[10px] bg-fg/[0.06] px-3.5 text-12 font-medium text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
                >
                  <X size={12} />
                  {t("拒绝")}
                </button>
                <button
                  type="button"
                  data-testid={`service-approval-allow-${item.serviceId}`}
                  onClick={() => void handleDecideApproval(item, approval, true)}
                  className={cn(
                    "inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[10px] px-3.5 text-12 font-medium transition-colors",
                    /*
                     * `accent` 是跟随前景色的中性对比色：浅色主题下近黑、深色主题下浅灰。
                     * 白字只在危险色（红底）上用；普通主操作必须用 surface-1 的字色，
                     * 否则深色模式里就是「浅灰底 + 白字」，等于看不见。
                     */
                    danger
                      ? "bg-danger !text-white hover:bg-danger/90"
                      : "bg-accent !text-surface-1 hover:bg-accent/90",
                  )}
                >
                  <Check size={12} />
                  {t("允许执行")}
                </button>
              </div>
            </div>
          </Modal>
        );
      })()}
    </div>
    </ServiceCardReveal>
  );
  return panel ? <div ref={scroller} data-service-list-scroll="" className="min-h-0 min-w-0 flex-1 overflow-y-auto px-2 pb-4">
    {card}
  </div> : card;
});
