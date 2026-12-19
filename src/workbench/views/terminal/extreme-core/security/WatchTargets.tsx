import { i18n } from "@/i18n";
import { useTranslation } from "react-i18next";
import type { LogKind } from "@/api/security-center";
import { Field } from "@/components/ui/modal";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";

export const presets = {
  access: { path: "/var/log/nginx/access.log", title: "HTTP 流量",
    description: "同一分钟内，单个 IP 至少 120 次请求且 30 次返回 429 或 503，或至少 12 个来源受限、总请求达 300 次且 100 次返回 429 或 503。仅提示疑似 DoS，代理和业务高峰也可能触发。" },
  firewall: { path: "/var/log/kern.log", title: "防火墙与 SYN",
    description: "读取内核的 SYN 队列压力提示。也可填写 /var/log/ufw.log，识别同一来源 60 秒内被拦截的 10 个不同目标端口。" },
  auth: { path: "/var/log/auth.log", title: "SSH 登录",
    description: "统计 SSH 认证失败。相同来源和账号在 5 分钟内失败至少 5 次后登录成功时提醒核查，不记录账号或凭据。" },
  audit: { path: "/var/log/audit/audit.log", title: "账号变更",
    description: "识别 Linux 审计日志中成功的用户和组管理操作。正常维护也可能产生此类记录。" },
  waf: { path: "/var/log/modsec_audit.log", title: "Web 攻击",
    description: "依据 ModSecurity 的攻击标签识别疑似 SQL 注入、跨站脚本、命令执行、文件包含和服务端请求伪造。" },
  nginx: { path: "nginx:nginx.service", title: "Nginx / OpenResty",
    description: "读取 systemd 单元状态。容器部署请选择 Docker，填写网关容器名称。" },
  docker: { path: "docker:*", title: "Docker",
    description: "检查本机 Docker 的健康检查失败、反复重启及异常退出。输入容器名可单独值守，* 表示全部容器。" },
  kubernetes: { path: "kubernetes:default", title: "Kubernetes Pod",
    description: "使用服务器上的 kubectl 或 k3s 当前上下文，检查 Pod 崩溃循环、镜像拉取失败及异常阶段。* 表示所有命名空间。" },
  nodes: { path: "nodes:*", title: "Kubernetes 节点",
    description: "使用服务器上的 kubectl 或 k3s 当前上下文，检查节点 Ready 为 False 或 Unknown 的情况。" },
  systemd: { path: "systemd:sshd.service", title: "系统服务",
    description: "填写要持续运行的 systemd 服务单元，如 sshd.service 或 mysql.service。仅读取状态。" },
} as const;

export const serviceKinds = ["nginx", "docker", "kubernetes", "nodes", "systemd"] as const;
export const threats = ["access", "firewall", "auth", "audit", "waf"] as const;
export function isService(kind: string) {
  return serviceKinds.some(v => v === kind);
}

export function describeTarget(source: string, path: string) {
  if (path === "docker:*") return i18n.t("全部容器");
  if (path === "kubernetes:*") return i18n.t("全部命名空间");
  if (path === "nodes:*") return i18n.t("全部节点");
  return isService(source) ? path.slice(path.indexOf(":") + 1) : path;
}

export function WatchTargetField({ source, path, locked, onChange }: {
  source: LogKind; path: string; locked: boolean; onChange: (path: string) => void;
}) {
  const { t } = useTranslation();
  const service = isService(source);
  const target = service ? path.slice(path.indexOf(":") + 1) : path;
  const title = !service ? t("服务器日志路径") : source === "docker" ? t("容器名称")
    : source === "kubernetes" ? t("命名空间") : source === "nodes" ? t("检查范围") : t("服务单元");
  return <>
    <Field label={title}>
      {source === "nginx" ? <Select value={path} disabled={locked} ariaLabel={title}
        options={["nginx.service", "openresty.service"].map(name => ({ value: "nginx:" + name, label: name }))}
        onChange={onChange} />
        : <Input aria-label={t(presets[source as keyof typeof presets].title) + " · " + title} value={source === "nodes" ? t("全部节点") : target} readOnly={locked || source === "nodes"}
          onChange={e => onChange(service ? source + ":" + e.target.value : e.target.value)} />}
    </Field>
    <p className="text-12 leading-5 text-fg-muted">{t(presets[source as keyof typeof presets].description)}</p>
  </>;
}
