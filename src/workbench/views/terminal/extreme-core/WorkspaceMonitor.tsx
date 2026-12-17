import { lazy, Suspense, useEffect, useId } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import { Activity, PlugZap } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { LoadingState } from "@/components/ui/loading";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useMonitorStore } from "@/stores/monitor-store";
import { useSessionStore } from "@/stores/session-store";
import "./workspace-monitor.css";

const MonitorDashboard = lazy(() =>
  import("@/workbench/views/server-monitor/ServerMonitorView").then(({ MonitorDashboard }) => ({
    default: MonitorDashboard,
  })),
);

interface WorkspaceMonitorProps {
  sessionId: string | null;
  serverId: string | null;
  active: boolean;
  reconnecting: boolean;
  onReconnect: () => void;
}

export function WorkspaceMonitor({
  sessionId,
  serverId,
  active,
  reconnecting,
  onReconnect,
}: WorkspaceMonitorProps) {
  const { t } = useTranslation();
  if (!sessionId) {
    if (!active) return null;
    if (reconnecting) return <LoadingState className="h-full" label={t("正在重新连接服务器…")} />;
    return (
      <EmptyState
        className="h-full"
        icon={<Activity size={18} />}
        title={serverId ? t("SSH connection closed; monitoring stopped") : t("未关联服务器")}
        action={serverId ? (
          <Button variant="ghost" size="sm" onClick={onReconnect}>
            <PlugZap size={13} /> {t("Reconnect")}
          </Button>
        ) : undefined}
      />
    );
  }
  return <SessionMonitor key={sessionId} sessionId={sessionId} serverId={serverId} active={active} />;
}

function SessionMonitor({
  sessionId,
  serverId,
  active,
}: {
  sessionId: string;
  serverId: string | null;
  active: boolean;
}) {
  const { t } = useTranslation();
  // A fresh entry per mount prevents late snapshots from filling a reopened tab.
  const tabId = "work-monitor-" + useId();
  const expanded = useExtremeStore((s) => s.paneView === "expanded");
  const phase = useMonitorStore((s) => s.entries[tabId]?.phase);
  const viaJump = useDomainStore((s) => Boolean(s.servers.find((item) => item.id === serverId)?.proxy_jump_id));

  useEffect(() => {
    const store = useMonitorStore.getState();
    store.attach(tabId, sessionId, serverId ?? undefined);
    store.setPhase(tabId, "connected");
    // The conversation owns SSH. Closing this tab only discards its samples.
    return () => store.detach(tabId);
  }, [tabId, sessionId, serverId]);

  useEffect(() => {
    if (!active || phase !== "closed" || !serverId) return;
    // Only a confirmed loss can trigger the normal Work reconnection flow.
    let disposed = false;
    void opsApi.sshStatus(sessionId).then((alive) => {
      const work = useExtremeStore.getState();
      if (disposed || alive !== false || work.connections[serverId]?.sessionId !== sessionId) return;
      useSessionStore.getState().remove(sessionId);
      work.markDisconnected(serverId);
    }).catch(() => undefined);
    return () => { disposed = true; };
  }, [active, phase, serverId, sessionId]);

  if (!active || !phase) return null;
  return (
    <Suspense fallback={<LoadingState className="h-full" label={t("Collecting the first sample…")} />}>
      <MonitorDashboard
        tabId={tabId}
        active={active}
        connected
        showDetails={expanded}
        viaJump={viaJump}
        onRetry={() => {
          const store = useMonitorStore.getState();
          if (phase === "closed") store.setPhase(tabId, "error");
          void store.refresh(tabId);
        }}
      />
    </Suspense>
  );
}
