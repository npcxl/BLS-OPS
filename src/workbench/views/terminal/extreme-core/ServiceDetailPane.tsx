import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  Box,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Container,
  Copy,
  ExternalLink,
  FileCode2,
  Globe,
  HardDrive,
  Info,
  Layers,
  Loader2,
  Play,
  Plug,
  RefreshCw,
  RotateCw,
  ScrollText,
  Search,
  Server,
  ShieldAlert,
  ShieldCheck,
  Square,
  X,
  type IconComponent,
} from "@/components/icons";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import { Modal } from "@/components/ui/modal";
import type {
  ServiceActionApproval,
  ServiceActionKind,
  ServiceActionSpec,
  ServiceDetailConfigItem,
  ServiceDetailField,
  ServiceDetailPayload,
  ServiceDetailSection,
  ServiceDetailSectionKind,
  ServiceKind,
  ServiceListItem,
  ServiceStatus,
} from "@/api/types/agent";
import type { LogSource } from "@/api/types/panel";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { cn } from "@/lib/cn";
import {
  effectivePermission,
  useExtremePermissionsStore,
} from "@/stores/extreme-permissions-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import {
  serviceFieldValue,
  serviceLabel,
  serviceReason,
  serviceStatusLabel,
} from "./service-i18n";
import { logSourceForService } from "./service-log-source";

function kindMeta(
  kind: ServiceKind,
  t: (k: string) => string,
  target?: ServiceListItem["target"],
  managedLabel?: string | null,
): {
  label: string;
  icon: IconComponent;
  iconTone: string;
} {
  switch (kind) {
    case "docker":
      return { label: "Docker", icon: Container, iconTone: "bg-accent/10 text-accent" };
    case "compose":
      return { label: "Compose", icon: Layers, iconTone: "bg-accent/10 text-accent" };
    case "podman":
      return { label: "Podman", icon: Container, iconTone: "bg-accent/10 text-accent" };
    case "swarm":
      return { label: "Swarm", icon: Layers, iconTone: "bg-accent/10 text-accent" };
    case "systemd":
      return { label: "systemd", icon: Server, iconTone: "bg-fg/[0.07] text-fg-muted" };
    case "systemd_timer":
      return { label: t("定时器"), icon: Clock, iconTone: "bg-fg/[0.07] text-fg-muted" };
    case "openrc":
      return { label: "OpenRC", icon: Server, iconTone: "bg-fg/[0.07] text-fg-muted" };
    case "k8s": {
      const rk = target?.kind === "k8s" ? target.resourceKind.trim() : "";
      return {
        label: rk ? `K8s · ${rk}` : "Kubernetes",
        icon: Box,
        iconTone: "bg-accent/10 text-accent",
      };
    }
    case "helm":
      return { label: "Helm", icon: Box, iconTone: "bg-accent/10 text-accent" };
    case "nginx_instance":
      return { label: t("Nginx 实例"), icon: Globe, iconTone: "bg-success/12 text-success" };
    case "nginx_site":
      return { label: t("Nginx 站点"), icon: Globe, iconTone: "bg-success/12 text-success" };
    case "caddy":
      return { label: "Caddy", icon: Globe, iconTone: "bg-success/12 text-success" };
    case "apache":
      return { label: "Apache", icon: Globe, iconTone: "bg-success/12 text-success" };
    case "haproxy":
      return { label: "HAProxy", icon: Globe, iconTone: "bg-success/12 text-success" };
    case "traefik":
      return { label: "Traefik", icon: Globe, iconTone: "bg-success/12 text-success" };
    case "supervisor":
      return { label: "Supervisor", icon: Server, iconTone: "bg-accent/10 text-accent" };
    case "pm2":
      return { label: "PM2", icon: Layers, iconTone: "bg-success/12 text-success" };
    case "cron":
      return { label: t("定时任务"), icon: Clock, iconTone: "bg-fg/[0.07] text-fg-muted" };
    default: {
      const custom = managedLabel?.trim();
      return {
        label: custom ? t(custom) : t("其他服务"),
        icon: Server,
        iconTone: "bg-fg/[0.07] text-fg-muted",
      };
    }
  }
}

function statusPillTone(status: ServiceStatus): { pill: string; dot: string } {
  switch (status) {
    case "running":
    case "enabled":
      return { pill: "bg-success/12 text-success", dot: "bg-success" };
    case "failed":
      return { pill: "bg-danger/12 text-danger", dot: "bg-danger" };
    case "restarting":
    case "degraded":
      return { pill: "bg-warning/14 text-warning", dot: "bg-warning" };
    default:
      return { pill: "bg-fg/[0.06] text-fg-muted", dot: "bg-fg-subtle/50" };
  }
}

function sectionIcon(kind: ServiceDetailSectionKind): IconComponent {
  switch (kind) {
    case "overview":
      return Info;
    case "runtime":
      return Activity;
    case "ports":
      return Plug;
    case "mounts":
      return HardDrive;
    case "config-files":
      return FileCode2;
    case "dependencies":
      return Layers;
    case "logs":
      return ScrollText;
  }
}

function sectionStateBadge(state: string | null | undefined, t: (k: string) => string) {
  if (state === "unread") {
    return (
      <span className="rounded-full bg-fg/[0.06] px-2 py-0.5 text-10 font-medium text-fg-subtle">
        {t("未读取")}
      </span>
    );
  }
  if (state === "unavailable") {
    return (
      <span className="rounded-full bg-fg/[0.06] px-2 py-0.5 text-10 font-medium text-fg-subtle">
        {t("不可用")}
      </span>
    );
  }
  return null;
}

function RemoteDetailPath({ path, onOpen }: { path: string; onOpen?: (path: string) => void }) {
  const { t } = useTranslation();
  if (!onOpen || !path.startsWith("/")) return <span className="select-text">{path}</span>;
  return (
    <button
      type="button"
      title={t("在远程文件中打开")}
      onClick={() => onOpen(path)}
      className="inline-flex max-w-full cursor-pointer items-start gap-1.5 break-all text-left text-accent hover:underline focus-visible:outline-2 focus-visible:outline-accent"
    >
      <span>{path}</span><ExternalLink size={11} className="mt-0.5 shrink-0" aria-hidden="true" />
    </button>
  );
}

function ConfigItemRow({
  item,
  defaultExpanded = false,
  onOpenRemotePath,
}: {
  item: ServiceDetailConfigItem;
  defaultExpanded?: boolean;
  onOpenRemotePath?: (path: string) => void;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(defaultExpanded);
  const [copied, setCopied] = useState(false);
  const canOpenRemote = Boolean(item.path.startsWith("/") && onOpenRemotePath);
  const hasPreview = typeof item.content === "string";

  useEffect(() => {
    if (defaultExpanded) setExpanded(true);
  }, [defaultExpanded]);

  const handleCopy = () => {
    if (!hasPreview || !item.content) return;
    void copyTextWithFeedback(item.content).then((ok) => {
      if (!ok) return;
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    });
  };

  return (
    <div className="rounded-[10px] bg-surface-1/80 transition-colors">
      <div className="flex items-center gap-1.5 px-3 py-2">
        {hasPreview || canOpenRemote ? (
          <button
            type="button"
            onClick={() => hasPreview ? setExpanded((v) => !v) : onOpenRemotePath?.(item.path)}
            aria-expanded={hasPreview ? expanded : undefined}
            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
          >
            {hasPreview && (expanded ? (
              <ChevronDown size={12} className="shrink-0 text-fg-subtle" />
            ) : (
              <ChevronRight size={12} className="shrink-0 text-fg-subtle" />
            ))}
            <FileCode2 size={13} className="shrink-0 text-accent" />
            <span className="min-w-0 flex-1 truncate text-12 font-medium text-fg">
              {serviceLabel(item.label, t)}
            </span>
          </button>
        ) : (
          <div className="flex min-w-0 flex-1 items-center gap-1.5">
            <FileCode2 size={13} className="shrink-0 text-fg-subtle" />
            <span className="min-w-0 flex-1 truncate text-12 font-medium text-fg">
              {serviceLabel(item.label, t)}
            </span>
          </div>
        )}
        {item.redacted && (
          <span className="inline-flex shrink-0 items-center gap-0.5 rounded-full bg-warning/12 px-2 py-0.5 text-10 font-medium text-warning">
            <ShieldCheck size={10} />
            {t("已脱敏")}
          </span>
        )}
        {sectionStateBadge(item.state, t)}
        {hasPreview && item.content && (
          <button
            type="button"
            onClick={handleCopy}
            title={t("复制配置内容")}
            aria-label={t("复制配置内容")}
            className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[8px] bg-fg/[0.06] px-2 text-10 font-medium text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
          >
            {copied ? <Check size={10} className="text-success" /> : <Copy size={10} />}
            <span>{copied ? t("已复制") : t("复制")}</span>
          </button>
        )}
        {canOpenRemote && (
          <button
            type="button"
            onClick={() => onOpenRemotePath?.(item.path)}
            title={t("在远程文件中打开")}
            className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-[8px] bg-fg/[0.06] px-2 text-10 font-medium text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
          >
            <ExternalLink size={10} />
            {t("打开文件")}
          </button>
        )}
      </div>
      <div
        title={item.path}
        className="truncate px-3 pb-2.5 font-mono text-10 text-fg-subtle select-text"
      >
        <RemoteDetailPath path={item.path} onOpen={onOpenRemotePath} />
      </div>
      {expanded && hasPreview && (
        <div className="px-2 pb-2">
          <pre className="max-h-[260px] overflow-auto rounded-[10px] bg-fg/[0.045] p-3 font-mono text-10 leading-[1.55] text-fg select-text">
            {item.content || t("文件为空")}
          </pre>
        </div>
      )}
    </div>
  );
}

function PortChips({ fields }: { fields: ServiceDetailField[] }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-wrap gap-1.5 p-1">
      {fields.map((field, idx) => {
        const host = field.value?.trim();
        const hostText = serviceFieldValue(field.label, host, t);
        const container = field.label?.trim();
        const showPair = Boolean(host && container && host !== container);
        return (
          <div
            key={`${field.label}-${idx}`}
            className="ops-chip ops-chip--mono max-w-full gap-1.5 px-2.5 py-1.5 select-text"
          >
            {showPair ? (
              <>
                <span className="font-semibold text-fg">{host}</span>
                <ArrowRight size={11} className="shrink-0 text-fg-subtle/60" aria-hidden="true" />
                <span className="text-fg-muted">{container}</span>
              </>
            ) : (
              <span className="font-medium text-fg">{hostText || container}</span>
            )}
          </div>
        );
      })}
    </div>
  );
}

function MountRows({ fields, onOpenRemotePath }: { fields: ServiceDetailField[]; onOpenRemotePath?: (path: string) => void }) {
  return (
    <div className="flex flex-col gap-1.5 p-0.5">
      {fields.map((field, idx) => {
        const raw = field.value ?? "";
        const arrowMatch = raw.match(/^(.*?)\s*(?:->|→)\s*(.*)$/);
        const source = arrowMatch?.[1]?.trim();
        const destination = arrowMatch?.[2]?.trim();
        const labelLower = field.label.trim().toLowerCase();
        const hostMount = labelLower.startsWith("bind") || labelLower.startsWith("volume");
        return (
          <div
            key={`${field.label}-${idx}`}
            className="rounded-[10px] bg-surface-1/80 px-3 py-2 transition-colors"
          >
            {field.label && (
              <span className="inline-flex rounded-[6px] bg-fg/[0.06] px-1.5 py-px text-10 font-medium text-fg-muted">
                {field.label}
              </span>
            )}
            {source && destination ? (
              <div className="mt-1.5 space-y-1 font-mono text-10 leading-[1.45] select-text">
                <div className="break-all text-fg-subtle">
                  <RemoteDetailPath path={source} onOpen={hostMount ? onOpenRemotePath : undefined} />
                </div>
                <div className="flex items-start gap-1.5 break-all font-medium text-fg">
                  <ArrowRight size={11} className="mt-[3px] shrink-0 text-accent" aria-hidden="true" />
                  <span className="min-w-0 flex-1">{destination}</span>
                </div>
              </div>
            ) : (
              <div className="mt-1 break-all font-mono text-10 leading-[1.45] text-fg select-text">
                {raw}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

const CLICKABLE_PATH_LABELS = new Set(["项目目录", "工作目录", "入口脚本"]);

function KeyValueRows({
  fields,
  copyable = false,
  onOpenRemotePath,
}: {
  fields: ServiceDetailField[];
  copyable?: boolean;
  onOpenRemotePath?: (path: string) => void;
}) {
  const { t } = useTranslation();
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);
  return (
    <dl className="flex flex-col gap-0.5">
      {fields.map((field, idx) => {
        const value = field.value ?? "";
        const label = serviceLabel(field.label, t);
        const displayValue = serviceFieldValue(field.label, value, t);
        // 路径、长镜像名或超过 26 字符的值改为上下左对齐排布，避免右侧折行割裂。
        const stacked =
          value.length > 26 || value.includes("/") || value.includes("\n");
        const isPath = CLICKABLE_PATH_LABELS.has(field.label) && value.startsWith("/");
        return (
          <div
            key={`${field.label}-${idx}`}
            className={cn(
              "group/kv rounded-[10px] px-2.5 py-1.5 transition-colors hover:bg-fg/[0.035]",
              stacked
                ? "flex flex-col gap-0.5"
                : "flex items-center justify-between gap-3",
            )}
          >
            <div className="flex items-center justify-between gap-2">
              <dt className="shrink-0 text-11 text-fg-subtle">{label}</dt>
              {copyable && value && (
                <button
                  type="button"
                  onClick={() => {
                    void copyTextWithFeedback(value).then((ok) => {
                      if (!ok) return;
                      setCopiedIdx(idx);
                      window.setTimeout(() => setCopiedIdx((cur) => (cur === idx ? null : cur)), 1600);
                    });
                  }}
                  title={t("复制命令")}
                  aria-label={t("复制命令")}
                  className="inline-flex h-5 shrink-0 cursor-pointer items-center gap-1 rounded-[6px] bg-fg/[0.06] px-1.5 text-10 text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
                >
                  {copiedIdx === idx ? <Check size={10} className="text-success" /> : <Copy size={10} />}
                  <span>{copiedIdx === idx ? t("已复制") : t("复制")}</span>
                </button>
              )}
            </div>
            <dd
              className={cn(
                "min-w-0 select-text text-fg",
                stacked
                  ? "break-all text-left text-11 leading-[1.5]"
                  : "truncate text-right text-11 font-medium",
                field.mono && "font-mono text-11",
              )}
              title={!stacked ? displayValue : undefined}
            >
              {isPath ? <RemoteDetailPath path={value} onOpen={onOpenRemotePath} /> : displayValue}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}

function DetailSectionGroup({
  section,
  hostMounts,
  autoExpandConfig = false,
  logSource,
  onOpenLogs,
  onOpenRemotePath,
}: {
  section: ServiceDetailSection;
  hostMounts: boolean;
  autoExpandConfig?: boolean;
  logSource?: LogSource | null;
  onOpenLogs?: (source: LogSource) => void;
  onOpenRemotePath?: (path: string) => void;
}) {
  const { t } = useTranslation();
  const fields = section.fields ?? [];
  const items = section.items ?? [];
  const Icon = sectionIcon(section.kind);
  const hasBody = fields.length > 0 || items.length > 0 || Boolean(section.reason);

  return (
    <section data-testid={`service-detail-section-${section.kind}`}>
      {/* 反重力式清爽分组眉标：图标 + 轻量标题放在卡片外侧，避免套娃边框 */}
      <div className="mb-1.5 flex items-center justify-between gap-2 px-1">
        <h4 className="ops-eyebrow flex items-center gap-1.5">
          <Icon size={12} className="shrink-0 opacity-80" />
          <span>{serviceLabel(section.title, t)}</span>
        </h4>
        <div className="flex items-center gap-1.5">
          {section.kind === "logs" && logSource && onOpenLogs && (
            <button
              type="button"
              data-testid="service-detail-live-logs-btn"
              onClick={() => onOpenLogs(logSource)}
              className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-[8px] bg-accent/12 px-2 text-10 font-medium text-accent transition-colors hover:bg-accent/20"
            >
              <ScrollText size={10} />
              <span>{t("实时日志")}</span>
            </button>
          )}
          {sectionStateBadge(section.state, t)}
        </div>
      </div>

      {hasBody && (
        <div className="rounded-[12px] bg-fg/[0.032] p-1.5">
          {section.reason && (
            <p className="px-2.5 py-1.5 text-11 leading-relaxed text-fg-subtle">
              {serviceReason(section.reason, t)}
            </p>
          )}
          {fields.length > 0 &&
            (section.kind === "ports" ? (
              <PortChips fields={fields} />
            ) : section.kind === "mounts" ? (
              <MountRows fields={fields} onOpenRemotePath={hostMounts ? onOpenRemotePath : undefined} />
            ) : (
              <KeyValueRows
                fields={fields}
                copyable={section.kind === "logs"}
                onOpenRemotePath={onOpenRemotePath}
              />
            ))}
          {items.length > 0 && (
            <div className="space-y-1.5">
              {items.map((item, idx) => (
                <ConfigItemRow
                  key={`${item.path}-${idx}`}
                  item={item}
                  defaultExpanded={typeof item.content === "string" && autoExpandConfig && idx === 0}
                  onOpenRemotePath={onOpenRemotePath}
                />
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

function quickActionLabel(action: ServiceActionKind, t: (k: string) => string): string {
  switch (action) {
    case "restart":
      return t("重启");
    case "reload":
      return t("重载配置");
    case "stop":
      return t("停止");
    case "start":
      return t("启动");
    case "test_config":
      return t("校验配置");
    default:
      return action;
  }
}

function QuickActionIcon({ action }: { action: ServiceActionKind }) {
  switch (action) {
    case "restart":
    case "reload":
      return <RotateCw size={11} className="shrink-0" />;
    case "stop":
      return <Square size={10} className="shrink-0" />;
    case "start":
      return <Play size={10} className="shrink-0" />;
    case "test_config":
      return <FileCode2 size={11} className="shrink-0" />;
    default:
      return null;
  }
}

function isMutatingAction(action: ServiceActionKind): boolean {
  return action === "restart" || action === "stop" || action === "start" || action === "reload";
}

/**
 * 右侧「服务详情」标签页（消费 `service-detail.v1`）。
 *
 * - 严格绑定被点击服务的原服务器（`service.serverName` / `service.sessionId`）。
 * - 切换服务或任务时递增请求序号，忽略上一次迟到的返回结果。
 * - 展示经脱敏的配置摘要与远程文件入口，绝不泄露环境变量值、凭据、令牌或私钥。
 */
export function ServiceDetailPane({
  target,
  fallbackSessionId,
  onOpenRemotePath,
  onOpenLogs,
  onAskServiceIntent,
  onReconnect,
}: {
  target: { service: ServiceListItem; nonce: number; focusSection?: "config" } | undefined;
  fallbackSessionId: string | null;
  onOpenRemotePath: (path: string) => void;
  onOpenLogs?: (source: LogSource) => void;
  /** 未绑定专用适配器的服务：把「检查」意图交回对话，由通用工具只读调查。 */
  onAskServiceIntent?: (prompt: string) => unknown;
  /** 当前服务器连接断开时，供错误区「重试」触发重新连接。 */
  onReconnect?: () => void;
}) {
  const { t, i18n } = useTranslation();
  const currentWorkspaceId = useExtremeStore((s) => s.workspaceId);
  const currentServerId = useExtremeStore((s) => s.serverId);
  const boundServerSessionId = useExtremeStore((s) => {
    const srvId = target?.service.serverId;
    return srvId ? (s.connections[srvId]?.sessionId ?? null) : null;
  });
  const updateServiceItem = useExtremeStore((s) => s.updateServiceItemInWorkspace);
  const permissionMode = useExtremePermissionsStore((s) =>
    effectivePermission(s, target?.service.workspaceId ?? currentWorkspaceId),
  );

  const [loadedDetail, setDetail] = useState<ServiceDetailPayload | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manualNonce, setManualNonce] = useState(0);
  const [actionBusy, setActionBusy] = useState(false);
  const [checking, setChecking] = useState(false);
  const [actionFeedback, setActionFeedback] = useState<{
    tone: "ok" | "error" | "warn";
    message: string;
    /** 第二行：重启后的状态核查结果（执行结果与核查结果必须分开看）。 */
    secondary?: string;
  } | null>(null);
  const [pendingApproval, setPendingApproval] = useState<ServiceActionApproval | null>(null);

  /** 请求序号 + 当前服务标识：防止切换服务后旧请求的迟到结果覆盖新详情。 */
  const reqSeqRef = useRef(0);
  const activeServiceIdRef = useRef<string | null>(null);
  const scrollBodyRef = useRef<HTMLDivElement>(null);
  const feedbackTimerRef = useRef<number | null>(null);

  const service = target?.service;
  const detail = loadedDetail?.serviceId === service?.serviceId ? loadedDetail : null;
  activeServiceIdRef.current = service?.serviceId ?? null;
  // 优先使用当前服务器的活连接：断线重连或应用重启后，service.sessionId 仍是历史旧会话。
  const liveSessionId = boundServerSessionId || fallbackSessionId || null;
  const resolvedSessionId = liveSessionId || service?.sessionId || "";

  const logSource = useMemo(() => (service ? logSourceForService(service) : null), [service]);

  const showFeedback = useCallback(
    (tone: "ok" | "error" | "warn", message: string, secondary?: string) => {
      if (feedbackTimerRef.current !== null) {
        window.clearTimeout(feedbackTimerRef.current);
        feedbackTimerRef.current = null;
      }
      setActionFeedback({ tone, message, secondary });
    if (tone === "ok") {
      feedbackTimerRef.current = window.setTimeout(() => {
        setActionFeedback(null);
        feedbackTimerRef.current = null;
      }, 3600);
    }
  }, []);

  useEffect(() => {
    setActionFeedback(null);
    setPendingApproval(null);
    setActionBusy(false);
    setChecking(false);
    return () => {
      if (feedbackTimerRef.current !== null) {
        window.clearTimeout(feedbackTimerRef.current);
        feedbackTimerRef.current = null;
      }
    };
  }, [service?.serviceId]);

  const load = useCallback(async () => {
    if (!service) {
      setDetail(null);
      setError(null);
      setLoading(false);
      return;
    }
    const seq = ++reqSeqRef.current;
    const expectedServiceId = service.serviceId;
    const targetSession = resolvedSessionId;
    setLoading(true);
    setError(null);

    try {
      const next = await opsApi.extremeServiceDetail({
        serviceId: service.serviceId,
        service,
        sessionId: targetSession,
      });
      if (seq !== reqSeqRef.current || activeServiceIdRef.current !== expectedServiceId) {
        return;
      }
      setDetail(next);
    } catch (err) {
      if (seq !== reqSeqRef.current || activeServiceIdRef.current !== expectedServiceId) {
        return;
      }
      setDetail(null);
      setError(toErrorMessage(err) || t("加载服务详情失败"));
      const srvId = service.serverId ?? currentServerId;
      if (targetSession && srvId && typeof opsApi.sshStatus === "function") {
        void opsApi.sshStatus(targetSession).then((connected) => {
          const store = useExtremeStore.getState();
          if (connected === false && store.connections[srvId]?.sessionId === targetSession) {
            useSessionStore.getState().remove(targetSession);
            store.markDisconnected(srvId);
          }
        }).catch(() => undefined);
      }
    } finally {
      if (seq === reqSeqRef.current && activeServiceIdRef.current === expectedServiceId) {
        setLoading(false);
      }
    }
  }, [currentServerId, resolvedSessionId, service, t]);

  useEffect(() => {
    void load();
    // target?.nonce 变化（例如操作完成后刷新或重新点击详情）也会触发重读。
  }, [load, target?.nonce, manualNonce]);

  // 从卡片点击「查看配置」进来时，加载完成后平滑滚动到配置区。
  useEffect(() => {
    if (!detail || target?.focusSection !== "config") return;
    const node = scrollBodyRef.current?.querySelector<HTMLElement>(
      '[data-testid="service-detail-section-config-files"]',
    );
    node?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [detail, target?.focusSection, target?.nonce]);

  const runExecute = useCallback(
    async (
      svc: ServiceListItem,
      params: {
        approvalId?: string;
        executionToken?: string;
        action: ServiceActionKind;
        approved: boolean;
        execSessionId: string;
      },
    ) => {
      setActionBusy(true);
      try {
        const res = await opsApi.extremeServiceActionExecute({
          approvalId: params.approvalId ?? null,
          executionToken: params.executionToken ?? null,
          serviceId: svc.serviceId,
          action: params.action,
          approved: params.approved,
          sessionId: params.execSessionId,
          permissionMode,
        });
        if (activeServiceIdRef.current !== svc.serviceId) return;
        if (res.updatedItem) {
          updateServiceItem(svc.workspaceId ?? currentWorkspaceId, res.updatedItem);
        }
        /*
         * 重启必须把「命令执行结果」和「重启后的状态核查」分开说：
         * 复查没完成时只报"待核实"，绝不显示成已验证成功。
         */
        const statusAfter = res.updatedItem
          ? serviceStatusLabel(res.updatedItem.status, res.updatedItem.statusText, t)
          : null;
        const restartSecondary =
          params.action === "restart"
            ? statusAfter
              ? t("状态核查：{{status}}", { status: statusAfter })
              : t("状态核查：未完成")
            : undefined;
        if (res.state === "succeeded") {
          showFeedback(
            "ok",
            params.action === "restart" ? t("重启命令：已执行") : res.message || t("操作已完成"),
            restartSecondary,
          );
          setManualNonce((v) => v + 1);
        } else if (res.state === "denied") {
          showFeedback("warn", res.message || t("已取消执行"));
        } else if (res.state === "unverified") {
          if (params.action === "restart") {
            showFeedback("warn", t("执行结果：待核实"), t("状态核查：未完成"));
          } else {
            showFeedback("warn", res.message || t("结果待核实"));
          }
        } else {
          showFeedback("error", res.message || t("操作执行失败"));
        }
      } catch (err) {
        if (activeServiceIdRef.current !== svc.serviceId) return;
        showFeedback("error", err instanceof Error ? err.message : t("操作执行失败"));
      } finally {
        if (activeServiceIdRef.current === svc.serviceId) {
          setActionBusy(false);
        }
      }
    },
    [currentWorkspaceId, permissionMode, showFeedback, t, updateServiceItem],
  );

  const handleQuickAction = useCallback(
    async (spec: ServiceActionSpec) => {
      if (!service || actionBusy || pendingApproval) return;
      const execSession = resolvedSessionId;
      setActionBusy(true);
      try {
        const decision = await opsApi.extremeServiceActionPrepare({
          serviceId: service.serviceId,
          service,
          action: spec.action,
          workspaceId: service.workspaceId ?? currentWorkspaceId,
          serverId: service.serverId ?? null,
          sessionId: execSession,
          permissionMode,
          autoApproveWrites: permissionMode === "full",
          locale: i18n.language,
        });
        if (activeServiceIdRef.current !== service.serviceId) return;
        if (decision.kind === "blocked") {
          showFeedback("error", decision.message);
          setActionBusy(false);
          return;
        }
        if (decision.kind === "confirm") {
          setPendingApproval(decision.approval);
          setActionBusy(false);
          return;
        }
        await runExecute(service, {
          executionToken: decision.executionToken,
          action: spec.action,
          approved: true,
          execSessionId: execSession,
        });
      } catch (err) {
        if (activeServiceIdRef.current !== service.serviceId) return;
        showFeedback("error", err instanceof Error ? err.message : t("操作准备失败"));
        setActionBusy(false);
      }
    },
    [
      actionBusy,
      currentWorkspaceId,
      fallbackSessionId,
      i18n.language,
      pendingApproval,
      permissionMode,
      runExecute,
      service,
      showFeedback,
      t,
    ],
  );

  /**
   * 「检查」：只读重查，等这一轮对话结束再把「检查中」收敛成完成 / 失败。
   *
   * 不在这里发明重启命令：目标未确认时后端没有可用的适配器动作，猜容器名或
   * unit 只会把操作打到错误对象上。
   */
  const handleCheck = useCallback(async () => {
    if (!service || !onAskServiceIntent || checking || actionBusy) return;
    if (!resolvedSessionId) {
      showFeedback("error", t("连接已断开，请先连接服务器"));
      return;
    }
    setChecking(true);
    try {
      const outcome = await onAskServiceIntent(
        t(
          "只读检查服务器「{{server}}」上的服务「{{name}}」：确认其实际运行方式、加载的配置文件路径、监听端口与日志位置，并用结构化服务卡片更新结果；不要修改任何配置或运行状态。",
          { server: service.serverName, name: service.name },
        ),
      );
      if (activeServiceIdRef.current !== service.serviceId) return;
      if (outcome === false) {
        showFeedback("error", t("检查请求未能发出"));
        return;
      }
      // 检查结束后重读一次详情：只展示后端实际返回的内容，不沿用旧快照。
      setManualNonce((v) => v + 1);
      showFeedback("ok", t("检查完成"));
    } catch (err) {
      if (activeServiceIdRef.current !== service.serviceId) return;
      showFeedback("error", err instanceof Error ? err.message : t("检查失败"));
    } finally {
      if (activeServiceIdRef.current === service.serviceId) setChecking(false);
    }
  }, [
    actionBusy,
    checking,
    fallbackSessionId,
    onAskServiceIntent,
    service,
    showFeedback,
    t,
  ]);

  if (!service) {
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2.5 px-6 text-center text-12 text-fg-subtle">
        <span className="grid size-10 place-items-center rounded-[12px] bg-fg/[0.045] text-fg-subtle">
          <Server size={18} />
        </span>
        <p className="max-w-[220px] leading-relaxed">
          {t("在对话中的服务列表里点击「详情」，即可在此查看服务状态与脱敏配置。")}
        </p>
      </div>
    );
  }

  const resolvedKind = detail?.kind ?? service.kind;
  const resolvedStatus = detail?.status ?? service.status;
  const resolvedStatusText = detail?.statusText ?? service.statusText;
  const resolvedServer = detail?.serverName ?? service.serverName;
  const resolvedName = detail?.name ?? service.name;
  const meta = kindMeta(resolvedKind, t, service.target, service.managedLabel);
  const KindIcon = meta.icon;
  const statusStyle = statusPillTone(resolvedStatus);
  /** 未适配服务：允许「检查」；「重启」必须等检查确认目标后才由卡片/适配器提供。 */
  const canCheck = service.target.kind === "unknown" && Boolean(onAskServiceIntent);
  const hasLiveSession = Boolean(resolvedSessionId);
  /*
   * 详情顶部的事实摘要：只写**已取得**的值，没有的明确写「未获取」。
   * 路径只有在服务器已连接且是绝对路径时才给跳转，避免点了没反应。
   */
  const knownConfigPath = (service.configPaths ?? []).find((path) => path.startsWith("/")) ?? null;
  const knownPorts = (service.ports ?? []).filter(Boolean).slice(0, 4).join(", ");
  const knownEvidence = (service.evidence ?? []).filter(Boolean).slice(0, 2).join(" · ");
  const canOpenConfig = Boolean(knownConfigPath && hasLiveSession);

  const quickActions = service.actions
    .filter((a) =>
      a.action === "restart" ||
      a.action === "reload" ||
      a.action === "start" ||
      a.action === "stop" ||
      a.action === "test_config",
    )
    .map((spec) => {
      if (!isMutatingAction(spec.action)) return spec;
      if (!resolvedSessionId) {
        return { ...spec, enabled: false, disabledReason: "disconnected" };
      }
      if (permissionMode === "readonly") {
        return { ...spec, enabled: false, disabledReason: "read_only" };
      }
      return spec;
    });

  return (
    <div
      data-testid="service-detail-pane"
      data-service-id={service.serviceId}
      data-server={service.serverName}
      className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden"
    >
      {/* Hero 顶栏：无边框、柔和图标徽章 + 服务标题 + 状态/类型/服务器胶囊 */}
      <div className="shrink-0 px-3.5 pb-2 pt-3">
        <div className="flex items-start gap-2.5">
          <span
            className={cn(
              "mt-0.5 grid size-8 shrink-0 place-items-center rounded-[10px]",
              meta.iconTone,
            )}
            aria-hidden="true"
          >
            <KindIcon size={15} />
          </span>
          <div className="min-w-0 flex-1">
            <h3
              title={resolvedName}
              className="truncate font-mono text-12 font-semibold tracking-[-0.01em] text-fg select-text"
            >
              {resolvedName}
            </h3>
            <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
              <span
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-10 font-medium",
                  statusStyle.pill,
                )}
              >
                <span className={cn("size-1.5 rounded-full", statusStyle.dot)} aria-hidden="true" />
                {serviceStatusLabel(resolvedStatus, resolvedStatusText, t)}
              </span>
              <span className="rounded-[6px] bg-fg/[0.055] px-1.5 py-0.5 text-10 font-medium text-fg-muted">
                {meta.label}
              </span>
              <span className="truncate text-10 text-fg-subtle">
                {t("所属服务器")}：{resolvedServer}
              </span>
            </div>
            <div
              data-testid="service-detail-facts"
              className="mt-2 grid grid-cols-1 gap-x-3 gap-y-0.5 text-10 leading-relaxed sm:grid-cols-2"
            >
              <div className="flex min-w-0 items-baseline gap-1.5">
                <span className="shrink-0 text-fg-subtle">{t("配置路径")}</span>
                {canOpenConfig && knownConfigPath ? (
                  <button
                    type="button"
                    title={knownConfigPath}
                    onClick={() => onOpenRemotePath(knownConfigPath)}
                    className="min-w-0 cursor-pointer truncate font-mono text-accent hover:underline"
                  >
                    {knownConfigPath}
                  </button>
                ) : (
                  <span
                    title={knownConfigPath ?? t("未获取")}
                    className={cn(
                      "min-w-0 truncate",
                      knownConfigPath ? "font-mono text-fg-muted" : "text-fg-subtle/80",
                    )}
                  >
                    {knownConfigPath ?? t("未获取")}
                  </span>
                )}
              </div>
              <div className="flex min-w-0 items-baseline gap-1.5">
                <span className="shrink-0 text-fg-subtle">{t("端口")}</span>
                <span
                  title={knownPorts || t("未获取")}
                  className={cn(
                    "min-w-0 truncate font-mono",
                    knownPorts ? "text-fg-muted" : "text-fg-subtle/80",
                  )}
                >
                  {knownPorts || t("未获取")}
                </span>
              </div>
              <div className="flex min-w-0 items-baseline gap-1.5">
                <span className="shrink-0 text-fg-subtle">{t("日志入口")}</span>
                <span className={cn("min-w-0 truncate", logSource ? "text-fg-muted" : "text-fg-subtle/80")}>
                  {logSource ? t("可查看") : t("未获取")}
                </span>
              </div>
              <div className="flex min-w-0 items-baseline gap-1.5">
                <span className="shrink-0 text-fg-subtle">{t("核查证据")}</span>
                <span
                  title={knownEvidence || t("未获取")}
                  className={cn(
                    "min-w-0 truncate",
                    knownEvidence ? "text-fg-muted" : "text-fg-subtle/80",
                  )}
                >
                  {knownEvidence || t("未获取")}
                </span>
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setManualNonce((v) => v + 1)}
            disabled={loading}
            title={t("刷新详情")}
            aria-label={t("刷新详情")}
            className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[8px] text-fg-subtle transition-colors hover:bg-fg/[0.08] hover:text-fg disabled:cursor-not-allowed disabled:opacity-45"
          >
            <RefreshCw size={13} className={cn(loading && "animate-spin")} />
          </button>
        </div>

        {/* 快捷操作条：看完详情直接重启/重载/校验配置/查看实时日志，无需折回聊天区 */}
        {(quickActions.length > 0 || (logSource && onOpenLogs) || canCheck) && (
          <div
            data-testid="service-detail-quick-actions"
            className="mt-2.5 flex flex-wrap items-center gap-1.5"
          >
            {quickActions.map((spec) => {
              const disabled = actionBusy || !spec.enabled;
              return (
                <button
                  key={spec.action}
                  type="button"
                  data-testid={`service-detail-action-${spec.action}`}
                  disabled={disabled}
                  title={
                    !spec.enabled
                      ? spec.disabledReason === "read_only"
                        ? t("只读模式受限")
                        : t("连接已断开，请先连接服务器")
                      : quickActionLabel(spec.action, t)
                  }
                  onClick={() => void handleQuickAction(spec)}
                  className={cn(
                    "inline-flex h-7 items-center gap-1 rounded-[8px] px-2.5 text-11 font-medium transition-colors",
                    disabled
                      ? "cursor-not-allowed bg-fg/[0.03] text-fg-subtle opacity-50"
                      : spec.action === "stop"
                        ? "cursor-pointer bg-danger/10 text-danger hover:bg-danger/18"
                        : "cursor-pointer bg-fg/[0.06] text-fg hover:bg-fg/[0.11]",
                  )}
                >
                  <QuickActionIcon action={spec.action} />
                  <span>{quickActionLabel(spec.action, t)}</span>
                </button>
              );
            })}
            {canCheck && (
              <>
                <button
                  type="button"
                  data-testid="service-detail-ai-inspect"
                  disabled={!hasLiveSession || checking || actionBusy}
                  title={
                    !hasLiveSession
                      ? t("连接已断开，请先连接服务器")
                      : checking
                        ? t("检查中…")
                        : t("检查")
                  }
                  onClick={() => void handleCheck()}
                  className={cn(
                    "inline-flex h-7 items-center gap-1 rounded-[8px] px-2.5 text-11 font-medium transition-colors",
                    !hasLiveSession || checking || actionBusy
                      ? "cursor-not-allowed bg-fg/[0.03] text-fg-subtle opacity-50"
                      : "cursor-pointer bg-fg/[0.06] text-fg hover:bg-fg/[0.11]",
                  )}
                >
                  {checking ? (
                    <Loader2 size={11} className="shrink-0 animate-spin" />
                  ) : (
                    <Search size={11} className="shrink-0" />
                  )}
                  <span>{checking ? t("检查中…") : t("检查")}</span>
                </button>
                <button
                  type="button"
                  data-testid="service-detail-ai-restart"
                  disabled
                  title={
                    !hasLiveSession
                      ? t("连接已断开，请先连接服务器")
                      : t("重启目标待确认，请先检查")
                  }
                  className="inline-flex h-7 cursor-not-allowed items-center gap-1 rounded-[8px] bg-fg/[0.03] px-2.5 text-11 font-medium text-fg-subtle opacity-50"
                >
                  <RotateCw size={11} className="shrink-0" />
                  <span>{t("重启")}</span>
                </button>
              </>
            )}
            {logSource && onOpenLogs && (
              <button
                type="button"
                data-testid="service-detail-open-logs"
                onClick={() => onOpenLogs(logSource)}
                className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-[8px] bg-fg/[0.06] px-2.5 text-11 font-medium text-fg transition-colors hover:bg-fg/[0.11]"
              >
                <ScrollText size={11} className="shrink-0" />
                <span>{t("实时日志")}</span>
              </button>
            )}
          </div>
        )}

        {/* 目标未确认时的文字说明：disabled 按钮在部分 WebView 里不弹 title，不能只靠悬浮提示 */}
        {canCheck && (
          <p className="mt-1.5 text-10 leading-relaxed text-fg-subtle">
            {t("重启目标待确认，请先检查")}
          </p>
        )}

        {actionFeedback && (
          <div
            role="status"
            className={cn(
              "mt-2 flex items-center gap-2 rounded-[10px] px-2.5 py-1.5 text-11",
              actionFeedback.tone === "ok"
                ? "bg-success/12 text-success"
                : actionFeedback.tone === "warn"
                  ? "bg-warning/12 text-warning"
                  : "bg-danger/10 text-danger",
            )}
          >
            <span className="min-w-0 flex-1 break-words">
              {actionFeedback.message}
              {actionFeedback.secondary && (
                <span className="mt-0.5 block text-10 opacity-85">{actionFeedback.secondary}</span>
              )}
            </span>
            <button
              type="button"
              aria-label={t("关闭提示")}
              onClick={() => setActionFeedback(null)}
              className="grid size-4 shrink-0 cursor-pointer place-items-center rounded opacity-75 hover:opacity-100"
            >
              <X size={11} />
            </button>
          </div>
        )}
      </div>

      {/* 内容区：分组眉标 + 柔和层次面，无硬描边与横线 */}
      <div
        ref={scrollBodyRef}
        className="min-h-0 flex-1 space-y-4 overflow-y-auto px-3.5 pb-5 pt-1"
      >
        {loading && !detail && (
          <div className="space-y-3" role="status">
            <div className="flex items-center gap-2 px-1 text-11 text-fg-subtle">
              <Loader2 size={13} className="animate-spin text-accent" />
              <span>{t("正在读取服务详情…")}</span>
            </div>
            <div className="space-y-2 rounded-[12px] bg-fg/[0.03] p-3">
              <div className="h-3 w-2/3 animate-pulse rounded bg-fg/[0.07]" />
              <div className="h-3 w-1/2 animate-pulse rounded bg-fg/[0.05]" />
              <div className="h-3 w-5/6 animate-pulse rounded bg-fg/[0.06]" />
            </div>
          </div>
        )}
        {error && (
          <div className="rounded-[12px] bg-danger/[0.08] p-3 text-11 text-danger">
            <p className="break-words leading-relaxed">{error}</p>
            <button
              type="button"
              onClick={() => {
                if (!liveSessionId && onReconnect) {
                  onReconnect();
                } else {
                  setManualNonce((v) => v + 1);
                }
              }}
              className="mt-2 inline-flex h-6 cursor-pointer items-center rounded-[8px] bg-danger/14 px-2.5 text-11 font-medium text-danger transition-colors hover:bg-danger/22"
            >
              {!liveSessionId && onReconnect ? t("重新连接") : t("重试")}
            </button>
          </div>
        )}
        {detail &&
          detail.sections.map((section, idx) => (
            <DetailSectionGroup
              key={`${section.kind}-${idx}`}
              section={section}
              hostMounts={resolvedKind === "docker" || resolvedKind === "compose" || resolvedKind === "nginx_instance"}
              autoExpandConfig={target?.focusSection === "config"}
              logSource={logSource}
              onOpenLogs={onOpenLogs}
              onOpenRemotePath={onOpenRemotePath}
            />
          ))}
      </div>

      {/* 右栏快捷操作确认弹窗（与左侧服务卡片共用同一套居中弹窗体验） */}
      {pendingApproval && (
        <Modal
          open
          bare
          width={468}
          className="max-w-[calc(100vw-32px)]"
          title={pendingApproval.summary}
          headerPrefix={
            <span
              className={cn(
                "grid size-9 place-items-center rounded-[10px]",
                pendingApproval.risk === "danger"
                  ? "bg-danger/12 text-danger"
                  : "bg-warning/14 text-warning",
              )}
              aria-hidden="true"
            >
              {pendingApproval.risk === "danger" ? (
                <ShieldAlert size={18} />
              ) : (
                <AlertTriangle size={18} />
              )}
            </span>
          }
          onClose={() => {
            const apr = pendingApproval;
            setPendingApproval(null);
            void runExecute(service, {
              approvalId: apr.approvalId,
              action: apr.action,
              approved: false,
              execSessionId: apr.sessionId || resolvedSessionId,
            });
          }}
        >
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-1.5 text-11 text-fg-muted">
              <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5 font-medium text-fg">
                {pendingApproval.server}
              </span>
              <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5">
                {meta.label}
              </span>
              <span className="rounded-full bg-fg/[0.06] px-2.5 py-0.5 font-mono text-fg">
                {pendingApproval.serviceName}
              </span>
            </div>
            <p className="text-12 leading-[1.6] text-fg-muted">{pendingApproval.impact}</p>
            <pre className="overflow-x-auto rounded-[10px] bg-fg/[0.045] px-3 py-2.5 font-mono text-11 leading-relaxed text-fg select-text">
              {pendingApproval.command}
            </pre>
            <div className="mt-2 flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  const apr = pendingApproval;
                  setPendingApproval(null);
                  void runExecute(service, {
                    approvalId: apr.approvalId,
                    action: apr.action,
                    approved: false,
                    execSessionId: apr.sessionId || resolvedSessionId,
                  });
                }}
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[10px] bg-fg/[0.06] px-3.5 text-12 font-medium text-fg-muted transition-colors hover:bg-fg/[0.11] hover:text-fg"
              >
                <X size={12} />
                {t("拒绝")}
              </button>
              <button
                type="button"
                onClick={() => {
                  const apr = pendingApproval;
                  setPendingApproval(null);
                  void runExecute(service, {
                    approvalId: apr.approvalId,
                    action: apr.action,
                    approved: true,
                    execSessionId: apr.sessionId || resolvedSessionId,
                  });
                }}
                className={cn(
                  "inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-[10px] px-3.5 text-12 font-medium transition-colors",
                  // 与全局 `Button` 的 accent 一致：深色主题下浅底必须配深字。
                  pendingApproval.risk === "danger"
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
      )}
    </div>
  );
}
