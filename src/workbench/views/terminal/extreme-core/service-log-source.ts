import type { ServiceListItem } from "@/api/types/agent";
import type { LogSource } from "@/api/types/panel";

/**
 * 将已核验的服务记录映射为右栏「日志」标签可直接订阅的 `LogSource`。
 *
 * 仅对后端日志流已原生支持的来源返回非空（Docker / Compose / systemd / Nginx(systemd|docker) / K8s Pod）；
 * Supervisor / PM2 / K8s 控制器等暂未接入流式订阅的来源返回 `null`，由界面回退到命令复制或详情查看。
 */
export function logSourceForService(service: ServiceListItem): LogSource | null {
  const { target } = service;
  switch (target.kind) {
    case "docker": {
      const container = target.containerName.trim() || target.containerId.trim();
      return container ? { kind: "docker", container, label: service.name } : null;
    }
    case "compose": {
      const container = (service.name || target.containerId || "").trim();
      return container ? { kind: "docker", container, label: service.name } : null;
    }
    case "systemd": {
      const unit = target.unit.trim();
      return unit ? { kind: "journal", unit, label: unit } : null;
    }
    case "nginx_instance":
    case "nginx_site": {
      if (target.managedBy === "systemd" && target.unit?.trim()) {
        const unit = target.unit.trim();
        return { kind: "journal", unit, label: unit };
      }
      if (target.managedBy === "docker" && target.containerId?.trim()) {
        const container =
          target.kind === "nginx_instance" && service.name.trim()
            ? service.name.trim()
            : target.containerId.trim();
        return { kind: "docker", container, label: service.name };
      }
      return null;
    }
    case "k8s": {
      if (
        target.resourceKind.toLowerCase() === "pod" &&
        target.resourceName.trim()
      ) {
        return {
          kind: "k8s",
          pod: target.resourceName.trim(),
          namespace: target.namespace.trim() || null,
          label: `${target.namespace}/${target.resourceName}`,
        };
      }
      return null;
    }
    case "caddy":
    case "apache":
    case "haproxy":
    case "traefik": {
      if (target.managedBy === "systemd" && target.unit?.trim()) {
        const unit = target.unit.trim();
        return { kind: "journal", unit, label: unit };
      }
      return null;
    }
    default:
      return null;
  }
}
