import { useLayoutEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import type { ServiceDetailPayload, ServiceDetailSection, ServiceListItem } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";

// 切换时直接复用新卡片上已有的事实。配置内容、可读性和实时状态只取自详情返回值。
function previewSections(item: ServiceListItem): ServiceDetailSection[] {
  const generic = item.target.kind === "unknown" ? item.target : null;
  const fields = [
    { label: "标识", value: generic?.identifier || item.name, mono: true },
  ];
  if (generic || item.managedLabel) {
    fields.push({ label: "运行方式", value: item.managedLabel ?? "待确认", mono: false });
  }
  const description = generic?.detail || item.summary;
  if (description) fields.push({ label: "说明", value: description, mono: false });
  if (item.evidence?.length) {
    fields.push({ label: "验证来源", value: item.evidence.join(" · "), mono: false });
  }
  const sections: ServiceDetailSection[] = [{ kind: "overview", title: "概览", fields }];
  if (item.ports?.length) {
    sections.push({
      kind: "ports",
      title: "监听端口",
      fields: item.ports.map((value, index) => ({ label: `端口 ${index + 1}`, value, mono: true })),
    });
  }
  if (generic && !item.configPaths?.length) {
    sections.push({
      kind: "config-files",
      title: "配置",
      state: "unread",
      reason: "尚未确认配置文件路径，可点击「检查」继续调查",
    });
  }
  return sections;
}

type DetailState = {
  scope: string;
  detail: ServiceDetailPayload | null;
  error: string | null;
  loading: boolean;
  slow: boolean;
};

export function useServiceDetail(
  service: ServiceListItem | undefined,
  sessionId: string,
  nonce: number | undefined,
  refresh: number,
) {
  const { t } = useTranslation();
  const workspaceId = useExtremeStore((s) => s.workspaceId);
  const currentServerId = useExtremeStore((s) => s.serverId);
  const serverId = service?.serverId ?? currentServerId;
  const scope = JSON.stringify([
    workspaceId, service?.workspaceId, serverId, service?.serverName, sessionId, service?.serviceId,
  ]);
  const [state, setState] = useState<DetailState | null>(null);

  useLayoutEffect(() => {
    if (!service) {
      setState(null);
      return;
    }
    // 同一服务刷新时保留已加载的内容。切换目标时在绘制前隔离旧详情和错误。
    let active = true;
    setState((prev) => ({
      scope, detail: prev?.scope === scope ? prev.detail : null, error: null, loading: true, slow: false,
    }));
    const timer = window.setTimeout(() => {
      if (active) setState((prev) => prev && { ...prev, slow: true });
    }, 180);

    async function read(item: ServiceListItem) {
      try {
        const detail = await opsApi.extremeServiceDetail({ serviceId: item.serviceId, service: item, sessionId });
        if (!active) return;
        if (detail.serviceId !== item.serviceId) throw new Error(t("加载服务详情失败"));
        setState({ scope, detail, error: null, loading: false, slow: false });
      } catch (err) {
        if (!active) return;
        const error = toErrorMessage(err) || t("加载服务详情失败");
        setState({ scope, detail: null, error, loading: false, slow: false });
        if (sessionId && serverId && typeof opsApi.sshStatus === "function") {
          void opsApi.sshStatus(sessionId).then((connected) => {
            const store = useExtremeStore.getState();
            if (connected === false && store.connections[serverId]?.sessionId === sessionId) {
              useSessionStore.getState().remove(sessionId);
              store.markDisconnected(serverId);
            }
          }).catch(() => undefined);
        }
      } finally {
        window.clearTimeout(timer);
      }
    }

    void read(service);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [scope, service, serverId, sessionId, nonce, refresh, t]);

  const current = state?.scope === scope ? state : null;
  const detail = current?.detail ?? null;
  const error = current?.error ?? null;
  const sections = detail?.sections ?? (service && !error ? previewSections(service) : []);
  return { scope, detail, sections, error, loading: current?.loading ?? !!service, slow: !!current?.slow };
}
