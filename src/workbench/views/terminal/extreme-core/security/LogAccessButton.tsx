import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type LogAccessPlan, type LogKind } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { effectivePermission, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";

export function LogAccessButton({ server, path, source, missing, setBusy, onDone }: {
  server: string; path: string; source: LogKind; missing: boolean;
  setBusy: (busy: boolean) => void; onDone: () => void;
}) {
  const { t } = useTranslation();
  const host = useDomainStore(s => s.servers.find(v => v.id === server));
  const [plan, setPlan] = useState<LogAccessPlan>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);
  const title = (plan ? plan.action === "create" : missing) ? t("创建审计日志") : t("授予读取权限");
  const run = async (apply: boolean) => {
    if (pending || !host) return;
    setPending(true);
    setBusy(true);
    setError("");
    try {
      const permissions = useExtremePermissionsStore.getState();
      const store = useExtremeStore.getState();
      const mode = effectivePermission(permissions, store.serverId === server ? store.workspaceId : null, server);
      if (mode === "readonly") throw new Error(t("只读模式下不能创建文件或修改权限。"));
      if (!apply) {
        setPlan(await securityApi.planLogAccess(server, source, path));
      } else if (plan) {
        await securityApi.repairLogAccess(server, source, path, {
          sessionId: plan.sessionId, token: plan.token, confirmed: true, mode, protectedPaths: permissions.protectedPaths,
        });
        setPlan(undefined);
        setDone(true);
        onDone();
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setPending(false);
      setBusy(false);
    }
  };
  return <>
    <Button variant="secondary" size="xs" disabled={pending || !host} onClick={() => void run(false)}>
      {pending && !plan ? t("处理中") : title}
    </Button>
    {error && !plan && <p role="alert" className="break-words text-12 text-danger">{error}</p>}
    {done && <p role="status" className="text-12 text-success">{t("已复查，当前 SSH 账号可以读取。")}</p>}
    <ConfirmDialog open={!!plan} title={title} pending={pending} error={error || undefined}
      confirmLabel={title} onCancel={() => { setPlan(undefined); setError(""); }} onConfirm={() => void run(true)}
      description={plan && <div className="space-y-2 break-words text-13 leading-6">
        <b>{host?.name} · {plan.user}@{host?.host}</b>
        <p className="break-all font-mono text-12">{path}</p>
        {plan.action === "create" ? <>
          <p>{t("仅创建新文件，权限 0600，仅文件所有者可读写，不覆盖已有内容。")}</p>
          <p>{plan.matched ? t("发现匹配的 SecAuditLog 配置，尚未验证实际写入。")
            : t("未找到匹配的 SecAuditLog 配置。创建文件后仍需配置 ModSecurity 写入此路径。")}</p>
          <p>{t("不会安装或重启服务。收到可解析的 JSON 审计记录后才显示值守中。")}</p>
        </> : <p>{plan.action === "acl" ? t("使用已有的非交互 sudo 授权，通过 ACL 只为当前 SSH 账号增加此文件的读取权限。")
          : t("仅为文件所有者补充读取权限，其他账号的权限保持不变。")}</p>}
      </div>} />
  </>;
}
