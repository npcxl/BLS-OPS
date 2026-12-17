import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  Cpu,
  Gauge,
  HardDrive,
  ListOrdered,
  MemoryStick,
  Network,
  Pause,
  Play,
  PlugZap,
  RefreshCw,
  TriangleAlert,
  Unplug,
  WifiOff,
} from "@/components/icons";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { LoadingState } from "@/components/ui/loading";
import { Select } from "@/components/ui/select";
import { useTranslation } from "react-i18next";
import { opsApi, toErrorMessage, type DiskMetrics } from "@/api/ops-api";
import { i18n } from "@/i18n";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import {
  MONITOR_INTERVALS,
  useMonitorStore,
  totalThroughput,
  type MonitorEntry,
} from "@/stores/monitor-store";
import {
  PageNotice,
  PageScroll,
  PageStatusBar,
  PageSurface,
  PageTabs,
  PageToolbar,
  PageToolbarDivider,
} from "@/workbench/page-layout";
import type { WorkspaceTab } from "@/workbench/types";
import { cn } from "@/lib/cn";
import { formatBytes, formatSpeed, formatUptime } from "@/lib/format";
import { sshClosedEvent } from "@/lib/events";
import { TrendChart } from "./TrendChart";
import { MetricCard, usageMetricTone } from "./MetricCard";
import { DiskTable, NetworkTable, ProcessTable } from "./tables";
import { MonitorPicker } from "./MonitorPicker";
import { isTabVisibleInPanes, usePageVisible } from "./hooks";

/** tooltip 的百分比格式：模块级常量，避免每次渲染换引用导致图表重设 option。 */
const percentText = (value: number) => `${value.toFixed(1)}%`;

function formatClock(timestamp: number | null): string {
  if (!timestamp) return i18n.t("Not collected yet");
  return new Date(timestamp).toLocaleTimeString(undefined, { hour12: false });
}

// ---------------------------------------------------------------------------

type DetailTab = "disk" | "network" | "process";

/** 明细 tab 名存英文 key，渲染处 t()（模块级常量不能调 hook）。 */
const DETAIL_TABS: { id: DetailTab; labelKey: string; icon: React.ElementType }[] = [
  { id: "disk", labelKey: "Disk", icon: HardDrive },
  { id: "network", labelKey: "Network", icon: Network },
  { id: "process", labelKey: "Processes", icon: ListOrdered },
];

/**
 * Read-only Linux server monitoring.
 *
 * Metrics come from `monitor_snapshot` over the live session: fixed read-only
 * commands on their own exec channels, never a PTY. Nothing on this page is
 * simulated — if a value could not be read, its card says so.
 */
export function ServerMonitorView({ tab }: { tab: WorkspaceTab }) {
  const { t } = useTranslation();
  const fallbackSessionRef = useRef<string | null>(null);
  if (!fallbackSessionRef.current) fallbackSessionRef.current = crypto.randomUUID();
  const sessionId = tab.sessionId ?? fallbackSessionRef.current;

  const connectingRef = useRef(false);

  const register = useSessionStore((s) => s.register);
  const setStatus = useSessionStore((s) => s.setStatus);
  const removeSession = useSessionStore((s) => s.remove);
  const raiseChallenge = useSessionStore((s) => s.raiseChallenge);
  const updateTab = useWorkbenchStore((s) => s.updateTab);
  const servers = useDomainStore((s) => s.servers);

  const isActiveTab = useWorkbenchStore((s) => isTabVisibleInPanes(tab.id, s.rootPane));

  const hasTarget = Boolean(tab.serverId || tab.quickTarget);
  const server = useMemo(
    () => servers.find((item) => item.id === tab.serverId),
    [servers, tab.serverId],
  );

  const connect = useCallback(async () => {
    if (connectingRef.current) return;
    connectingRef.current = true;

    const store = useMonitorStore.getState();
    store.attach(tab.id, sessionId, tab.serverId);
    // A reconnect starts from a clean slate: rates are deltas, so samples
    // from the previous connection must not be diffed against new ones.
    store.reset(tab.id);
    store.setPhase(tab.id, "connecting", { error: null, unsupportedReason: null });

    register({
      sessionId,
      tabId: tab.id,
      title: tab.title,
      subtitle: tab.subtitle,
      serverId: tab.serverId,
    });

    try {
      const result = await opsApi.sshConnectMonitor({
        sessionId,
        serverId: tab.serverId,
        target: tab.quickTarget,
        credentialId: tab.credentialId,
        password: tab.oneTimePassword,
      });

      if (result.status === "connected") {
        setStatus(sessionId, "connected", { connectMs: 0, connectedAt: Date.now() });
        useMonitorStore.getState().setPhase(tab.id, "connected", { error: null });
        if (tab.oneTimePassword) updateTab(tab.id, { oneTimePassword: undefined });
        return;
      }

      // Host keys are never accepted silently — with ProxyJump the challenge
      // belongs to a jump host, so the copy names that endpoint.
      const challengeLabel = `${result.challenge_host}:${result.challenge_port}`;
      const isJumpHop = challengeLabel !== `${result.host}:${result.port}`;
      const message =
        result.status === "host_key_changed"
          ? t("Host fingerprint of {{host}} changed — confirm before connecting", { host: challengeLabel })
          : t("First connection to {{host}} — confirm the host fingerprint", { host: challengeLabel });
      setStatus(sessionId, "error", { error: t("Waiting for host fingerprint confirmation") });
      useMonitorStore.getState().setPhase(tab.id, "error", { error: message });
      raiseChallenge({
        sessionId,
        kind: result.status === "host_key_changed" ? "changed" : "unknown",
        challengeHost: result.challenge_host,
        challengePort: result.challenge_port,
        targetHost: result.host,
        targetPort: result.port,
        isJumpHop,
        fingerprint: result.fingerprint,
        fingerprintType: result.fingerprint_type,
        knownFingerprint: "known_fingerprint" in result ? result.known_fingerprint : undefined,
        retry: () => void connect(),
        cancel: () => {
          setStatus(sessionId, "closed");
          useMonitorStore
            .getState()
            .setPhase(tab.id, "closed", { error: t("Host fingerprint rejected; monitoring canceled") });
        },
      });
    } catch (cause) {
      const message = toErrorMessage(cause);
      setStatus(sessionId, "error", { error: message });
      useMonitorStore.getState().setPhase(tab.id, "error", { error: message });
    } finally {
      connectingRef.current = false;
    }
  }, [
    raiseChallenge,
    register,
    sessionId,
    setStatus,
    t,
    tab.credentialId,
    tab.id,
    tab.oneTimePassword,
    tab.quickTarget,
    tab.serverId,
    tab.subtitle,
    tab.title,
    updateTab,
  ]);

  // Connect once per mount, and stop everything when the tab goes away.
  useEffect(() => {
    if (!hasTarget) return;
    let disposed = false;

    useMonitorStore.getState().attach(tab.id, sessionId, tab.serverId);
    useMonitorStore.getState().setPhase(tab.id, "connecting", { error: null });

    // A dropped connection stops the page immediately.
    const unlistenClosed = listen<string>(sshClosedEvent(sessionId), () => {
      if (disposed) return;
      setStatus(sessionId, "closed");
      useMonitorStore
        .getState()
        .setPhase(tab.id, "closed", { error: i18n.t("SSH connection closed; monitoring stopped") });
    });

    void connect();

    return () => {
      disposed = true;
      void unlistenClosed.then((fn) => fn());
      void opsApi.sshDisconnect(sessionId).catch(() => undefined);
      removeSession(sessionId);
      useMonitorStore.getState().detach(tab.id);
    };
    // Connecting on target change is intentional; `connect` is stable per mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hasTarget, sessionId, tab.id, tab.serverId]);

  const sessionStatus = useSessionStore((s) => s.sessions[sessionId]?.status);
  if (!hasTarget) return <MonitorPicker tabId={tab.id} servers={servers} />;

  return (
    <MonitorDashboard
      tabId={tab.id}
      active={isActiveTab}
      connected={sessionStatus === "connected"}
      viaJump={Boolean(server?.proxy_jump_id)}
      onRetry={() => void connect()}
      onDisconnect={() => {
        void opsApi.sshDisconnect(sessionId).catch(() => undefined);
        setStatus(sessionId, "closed");
        useMonitorStore.getState().setPhase(tab.id, "closed", { error: t("Connection closed") });
      }}
    />
  );
}

/** Only the standalone tab owns the SSH connection. Work lends us its live session. */
export function MonitorDashboard({
  tabId,
  active,
  connected,
  showDetails = true,
  viaJump,
  onRetry,
  onDisconnect,
}: {
  tabId: string;
  active: boolean;
  connected: boolean;
  showDetails?: boolean;
  viaJump: boolean;
  onRetry: () => void;
  onDisconnect?: () => void;
}) {
  const { t } = useTranslation();
  const pageVisible = usePageVisible();
  const [detail, setDetail] = useState<DetailTab>("disk");

  const entry = useMonitorStore((s) => s.entries[tabId]) as MonitorEntry | undefined;
  const refresh = useMonitorStore((s) => s.refresh);
  const setPaused = useMonitorStore((s) => s.setPaused);
  const setIntervalMs = useMonitorStore((s) => s.setInterval);

  const phase = entry?.phase ?? "idle";
  const canCollect =
    connected && (phase === "connected" || phase === "error");
  const pollingEnabled = canCollect && !entry?.paused && active && pageVisible;
  const intervalMs = entry?.intervalMs ?? 5_000;
  const snapshot = entry?.snapshot ?? null;

  // The disk card shows the fullest filesystem: that is the one that matters.
  const fullestDisk = useMemo(() => {
    if (!snapshot) return null;
    return snapshot.disks.reduce<DiskMetrics | null>(
      (worst, disk) => (worst === null || disk.usage_percent > worst.usage_percent ? disk : worst),
      null,
    );
  }, [snapshot]);

  /** 明细表底部：挂载设备数与容量聚合利用率（跨分区求和，仅作总览参考）。 */
  const diskAggregate = useMemo(() => {
    if (!showDetails) return null;
    const list = snapshot?.disks ?? [];
    const total = list.reduce((sum, disk) => sum + disk.total, 0);
    const used = list.reduce((sum, disk) => sum + disk.used, 0);
    return { count: list.length, percent: total > 0 ? (used / total) * 100 : 0 };
  }, [snapshot, showDetails]);

  useEffect(() => {
    if (!pollingEnabled) return;

    void refresh(tabId);
    const timer = window.setInterval(() => void refresh(tabId), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs, pollingEnabled, refresh, tabId]);

  const throughput = totalThroughput(snapshot);
  const memory = snapshot?.memory;
  const cpu = snapshot?.cpu;

  const statusLabel =
    phase === "connected"
      ? entry?.paused ? t("Paused") : t("Collecting")
      : phase === "connecting"
        ? t("Connecting")
        : phase === "closed"
          ? t("Closed")
          : phase === "unsupported"
            ? t("Unsupported OS")
            : phase === "error"
              ? t("Collection failed")
              : t("Disconnected");

  const statusTone =
    phase === "connected"
      ? entry?.paused ? "bg-fg-subtle" : "bg-success"
      : phase === "error" || phase === "closed"
        ? "bg-danger"
        : phase === "unsupported"
          ? "bg-warning"
          : "bg-fg-subtle";

  return (
    <PageSurface className={onDisconnect ? undefined : "workspace-monitor"}>
      {/* One control row. The server name lives on the work tab; host identity
          lives in the status bar, so nothing is repeated here. */}
      <PageToolbar>
        <Button
          variant="ghost"
          size="xs"
          disabled={!canCollect}
          onClick={() => setPaused(tabId, !entry?.paused)}
          title={entry?.paused ? t("Resume collection") : t("Pause collection")}
        >
          {entry?.paused ? <Play size={12} /> : <Pause size={12} />}
          {entry?.paused ? t("Resume") : t("Pause")}
        </Button>
        <Button
          variant="ghost"
          size="xs"
          disabled={!canCollect}
          onClick={() => void refresh(tabId)}
        >
          <RefreshCw size={12} />
          {t("Refresh")}
        </Button>
        <PageToolbarDivider />
        <span className="flex items-center gap-1 text-11 text-fg-subtle">
          {t("Interval")}
          <Select
            size="xs"
            className="w-[74px]"
            ariaLabel={t("Interval")}
            value={String(intervalMs)}
            onChange={(value) => setIntervalMs(tabId, Number(value))}
            options={MONITOR_INTERVALS.map((option) => ({
              value: String(option.value),
              label: t("{{count}}s", { count: option.value / 1000 }),
            }))}
          />
        </span>
        {onDisconnect && (
          <>
            <PageToolbarDivider />
            {phase === "connected" || phase === "connecting" ? (
              <Button variant="ghost" size="xs" onClick={onDisconnect}>
                <Unplug size={12} />
                {t("Disconnect")}
              </Button>
            ) : (
              <Button variant="ghost" size="xs" onClick={onRetry}>
                <PlugZap size={12} />
                {t("Reconnect")}
              </Button>
            )}
          </>
        )}
      </PageToolbar>

      {/* One notice slot per state; the page itself never stacks banners. */}
      {phase === "unsupported" && (
        <PageNotice tone="warning" icon={<TriangleAlert size={13} />}>
          {entry?.unsupportedReason ?? t("Unsupported operating system")}
          <span className="ml-1 text-fg-subtle">
            {t("Ops Workbench only provides read-only monitoring for Linux servers; collection has stopped.")}
          </span>
        </PageNotice>
      )}
      {phase === "error" && entry?.error && (
        <PageNotice
          tone="danger"
          icon={<WifiOff size={13} />}
          action={
            <Button variant="ghost" size="xs" onClick={onRetry}>
              {t("Retry")}
            </Button>
          }
        >
          {entry.error}
        </PageNotice>
      )}
      {phase === "closed" && (
        <PageNotice
          icon={<WifiOff size={13} />}
          action={
            <Button variant="ghost" size="xs" onClick={onRetry}>
              {t("Reconnect")}
            </Button>
          }
        >
          {entry?.error ?? t("SSH connection closed; monitoring stopped")}
        </PageNotice>
      )}
      {phase === "connecting" && (
        <PageNotice icon={<Activity size={13} className="animate-pulse text-accent" />}>
          {t("Establishing monitoring connection (no interactive terminal allocated)…")}
        </PageNotice>
      )}

      <PageScroll>
        {!snapshot && (phase === "connecting" || entry?.collecting) ? (
          <LoadingState className="h-full" label={t("Collecting the first sample…")} />
        ) : phase === "unsupported" || (!snapshot && (phase === "closed" || phase === "error")) ? null : !snapshot ? (
          <EmptyState
            icon={<Activity size={18} strokeWidth={1.5} />}
            title={t("No data collected yet")}
            description={t("The first collection starts right after connecting.")}
            action={
              <Button variant="ghost" size="sm" disabled={!canCollect} onClick={() => void refresh(tabId)}>
                <RefreshCw size={12} />
                {t("Collect now")}
              </Button>
            }
          />
        ) : (
          /*
           * **限制最大宽度**：全屏/带鱼屏下如果让四张卡平分整个视口，每张会宽到
           * 500px+，数字孤零零挂在左边、右边全是空白 —— 这就是"拉伸感"的来源。
           * 1440 以内保持四列，再宽也不会继续摊开。
           */
          <div className="mx-auto flex w-full max-w-[1440px] flex-col gap-4">
            {/* Metric cards：小屏 1 列、中屏 2 列、宽屏 4 列 */}
            <div className="monitor-grid grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
              <MetricCard
                icon={Cpu}
                label={t("CPU usage")}
                value={cpu ? cpu.usage_percent.toFixed(1) : "—"}
                unit="%"
                percent={cpu?.usage_percent}
                tone={cpu ? usageMetricTone(cpu.usage_percent) : "accent"}
                badge={
                  cpu
                    ? {
                        text:
                          cpu.usage_percent >= 85
                            ? t("High")
                            : cpu.usage_percent >= 70
                              ? t("Moderate")
                              : t("Normal"),
                        tone: usageMetricTone(cpu.usage_percent),
                      }
                    : undefined
                }
                detail={
                  cpu ? t("{{count}} logical cores", { count: cpu.logical_cores }) : t("Waiting for data")
                }
                meta={cpu ? `load ${cpu.load_1.toFixed(2)}` : undefined}
              />
              <MetricCard
                icon={MemoryStick}
                label={t("Memory usage")}
                value={memory ? memory.usage_percent.toFixed(1) : "—"}
                unit="%"
                percent={memory?.usage_percent}
                tone={memory ? usageMetricTone(memory.usage_percent) : "accent"}
                badge={
                  memory
                    ? {
                        text:
                          memory.usage_percent >= 85
                            ? t("High")
                            : memory.usage_percent >= 70
                              ? t("Moderate")
                              : t("Normal"),
                        tone: usageMetricTone(memory.usage_percent),
                      }
                    : undefined
                }
                detail={
                  memory
                    ? t("{{used}} / {{total}}", {
                        used: formatBytes(memory.used),
                        total: formatBytes(memory.total),
                      })
                    : t("Waiting for data")
                }
                meta={
                  memory && memory.swap_total > 0
                    ? `swap ${formatBytes(memory.swap_used)}`
                    : undefined
                }
              />
              <MetricCard
                icon={HardDrive}
                label={t("Disk usage")}
                value={fullestDisk ? fullestDisk.usage_percent.toFixed(1) : "—"}
                unit="%"
                percent={fullestDisk?.usage_percent}
                tone={
                  fullestDisk
                    ? fullestDisk.usage_percent >= 92
                      ? "danger"
                      : fullestDisk.usage_percent >= 85
                        ? "warning"
                        : "accent"
                    : "accent"
                }
                badge={
                  fullestDisk
                    ? {
                        text:
                          fullestDisk.usage_percent >= 92
                            ? t("Tight")
                            : fullestDisk.usage_percent >= 85
                              ? t("Near limit")
                              : t("Comfortable"),
                        tone:
                          fullestDisk.usage_percent >= 92
                            ? "danger"
                            : fullestDisk.usage_percent >= 85
                              ? "warning"
                              : "accent",
                      }
                    : undefined
                }
                detail={
                  fullestDisk
                    ? t("Highest: {{mount}}", { mount: fullestDisk.mount_point })
                    : snapshot
                      ? t("No filesystems detected")
                      : t("Waiting for data")
                }
                meta={
                  snapshot ? t("{{count}} filesystems", { count: snapshot.disks.length }) : undefined
                }
              />
              <MetricCard
                icon={Gauge}
                label={t("Load average")}
                value={cpu ? cpu.load_1.toFixed(2) : "—"}
                unit={t("1 min")}
                percent={
                  cpu && cpu.logical_cores > 0 ? (cpu.load_1 / cpu.logical_cores) * 100 : undefined
                }
                tone="ai"
                badge={
                  cpu && cpu.logical_cores > 0
                    ? {
                        text:
                          cpu.load_1 / cpu.logical_cores >= 1
                            ? t("High")
                            : cpu.load_1 / cpu.logical_cores >= 0.7
                              ? t("Moderate")
                              : t("Light"),
                        tone:
                          cpu.load_1 / cpu.logical_cores >= 1
                            ? "warning"
                            : cpu.load_1 / cpu.logical_cores >= 0.7
                              ? "success"
                              : "ai",
                      }
                    : undefined
                }
                detail={
                  cpu
                    ? t("5m {{five}} · 15m {{fifteen}}", {
                        five: cpu.load_5.toFixed(2),
                        fifteen: cpu.load_15.toFixed(2),
                      })
                    : t("Waiting for data")
                }
                meta={cpu ? t("{{count}} cores", { count: cpu.logical_cores }) : undefined}
              />
            </div>

            {/*
              GPU：只有装了 NVIDIA 工具链的机器才有；没有时整块不渲染，
              不显示"无 GPU"的空卡片。
            */}
            {(snapshot?.gpus ?? []).length > 0 && (
              <div className="monitor-grid grid grid-cols-2 gap-3 xl:grid-cols-4">
                {(snapshot?.gpus ?? []).map((gpu) => (
                  <MetricCard
                    key={gpu.index}
                    icon={Cpu}
                    label={`GPU ${gpu.index} · ${gpu.name}`}
                    value={gpu.utilization_percent.toFixed(1)}
                    unit="%"
                    percent={gpu.utilization_percent}
                    detail={[
                      `${formatBytes(gpu.memory_used)} / ${formatBytes(gpu.memory_total)}`,
                      `${gpu.temperature_c.toFixed(0)}°C`,
                      gpu.power_watts > 0 ? `${gpu.power_watts.toFixed(0)} W` : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  />
                ))}
              </div>
            )}

            {/* Trends — 30 minutes */}
            <div className="monitor-grid grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
              <TrendChart
                title={t("CPU usage")}
                value={(cpu?.usage_percent ?? 0).toFixed(1)}
                unit="%"
                badge={{
                  text: t("{{count}} samples", { count: entry?.history.length ?? 0 }),
                  tone: "accent",
                }}
                detail={t("Peak {{value}}%", {
                  value: (entry?.history.reduce((peak, point) => Math.max(peak, point.cpu), 0) ?? 0).toFixed(1),
                })}
                points={entry?.history ?? []}
                pick={(point) => point.cpu}
                max={100}
                tone="accent"
                format={percentText}
              />
              <TrendChart
                title={t("Memory usage")}
                value={(memory?.usage_percent ?? 0).toFixed(1)}
                unit="%"
                detail={memory ? t("{{size}} available", { size: formatBytes(memory.available) }) : ""}
                points={entry?.history ?? []}
                pick={(point) => point.memory}
                max={100}
                tone="success"
                format={percentText}
              />
              <TrendChart
                title={t("Download")}
                value={formatSpeed(throughput.download)}
                badge={{ text: t("Inbound"), tone: "ai" }}
                detail={t("All non-loopback interfaces")}
                points={entry?.history ?? []}
                pick={(point) => point.download}
                max={1}
                tone="ai"
                format={formatSpeed}
              />
              <TrendChart
                title={t("Upload")}
                value={formatSpeed(throughput.upload)}
                badge={{ text: t("Outbound"), tone: "warning" }}
                detail={t("All non-loopback interfaces")}
                points={entry?.history ?? []}
                pick={(point) => point.upload}
                max={1}
                tone="warning"
                format={formatSpeed}
              />
            </div>

            {showDetails && (
              <div className="overflow-hidden rounded-[12px] bg-fg/[0.03]">
                <PageTabs
                  value={detail}
                  onChange={setDetail}
                  label={t("Detail categories")}
                  panelId={`monitor-${tabId}-detail`}
                  items={DETAIL_TABS.map((item) => {
                    const Icon = item.icon;
                    return {
                      id: item.id,
                      icon: <Icon size={12} strokeWidth={1.75} />,
                      label: t(item.labelKey),
                      count:
                        item.id === "disk"
                          ? (snapshot?.disks.length ?? 0)
                          : item.id === "network"
                            ? (snapshot?.network.length ?? 0)
                            : (snapshot?.processes.length ?? 0),
                    };
                  })}
                />
                <div
                  role="tabpanel"
                  id={`monitor-${tabId}-detail`}
                  className="max-h-[46vh] overflow-auto"
                >
                  {detail === "disk" && <DiskTable disks={snapshot?.disks ?? []} />}
                  {detail === "network" && <NetworkTable network={snapshot?.network ?? []} />}
                  {detail === "process" && <ProcessTable processes={snapshot?.processes ?? []} />}
                </div>
                {/* 底部汇总：图例 + 聚合利用率 + 最后采集时间 */}
                <div className="flex flex-wrap items-center justify-between gap-2 bg-fg/[0.025] px-3 py-1.5 text-10 text-fg-subtle">
                  {detail === "disk" && diskAggregate && <div className="flex flex-wrap items-center gap-3">
                    <span className="flex items-center gap-1">
                      <span className="h-1.5 w-1.5 rounded-full bg-accent" />
                      {t("Healthy")}
                    </span>
                    <span className="flex items-center gap-1">
                      <span className="h-1.5 w-1.5 rounded-full bg-warning" />
                      {t("Warning at ≥85%")}
                    </span>
                    <span>
                      {t("{{count}} devices · {{percent}}% aggregate", {
                        count: diskAggregate.count,
                        percent: diskAggregate.percent.toFixed(1),
                      })}
                    </span>
                  </div>}
                  <span>
                    {t("Last checked {{time}}", {
                      time: formatClock(entry?.lastUpdatedAt ?? null),
                    })}
                  </span>
                </div>
              </div>
            )}
          </div>
        )}
      </PageScroll>

      <PageStatusBar>
        <span className="page-statusbar__group">
          <span className={cn("h-[6px] w-[6px] shrink-0 rounded-full", statusTone)} />
          <span>{statusLabel}</span>
        </span>
        {snapshot?.system.hostname && (
          <>
            <span className="text-line-strong">|</span>
            <span className="truncate font-mono" title={snapshot.system.hostname}>{snapshot.system.hostname}</span>
          </>
        )}
        {snapshot && (
          <>
            <span className="monitor-os text-line-strong">|</span>
            <span className="monitor-os truncate" title={`${snapshot.system.kernel} ${snapshot.system.architecture}`}>
              {snapshot.system.os_name}
              {snapshot.system.os_version ? ` ${snapshot.system.os_version}` : ""}
            </span>
          </>
        )}
        {snapshot && (
          <>
            <span className="text-line-strong">|</span>
            <span>{t("Up {{time}}", { time: formatUptime(snapshot.system.uptime_seconds) })}</span>
          </>
        )}
        {viaJump && <span>{t("via jump host")}</span>}
        <span className="page-statusbar__spacer" />
        {entry?.collecting && <span className="h-[5px] w-[5px] animate-pulse rounded-full bg-accent" />}
        <span>{formatClock(entry?.lastUpdatedAt ?? null)}</span>
      </PageStatusBar>
    </PageSurface>
  );
}
