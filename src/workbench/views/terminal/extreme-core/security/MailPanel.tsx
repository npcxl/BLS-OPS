import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { MailPreview } from "./MailPreview";
import { Checkbox, Input } from "@/components/ui/input";
import { Field } from "@/components/ui/modal";
import type { SecurityCenterState } from "./use-security";

export function MailPanel({ center }: { center: SecurityCenterState }) {
  const { t } = useTranslation();
  const saved = center.data.mail;
  const [form, setForm] = useState(saved ?? { host: "", sender: "", recipient: "" });
  const [password, setPassword] = useState("");
  const [action, setAction] = useState<"save" | "test" | "remove">();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const names = { save: t("保存邮件配置"), test: t("发送测试邮件"), remove: t("移除邮件配置") };
  async function confirm() {
    if (busy || !action) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      if (action === "save") await securityApi.mail("save", form, password);
      else await securityApi.mail(action);
      if (action === "remove") setForm({ host: "", sender: "", recipient: "" });
      setAction(undefined);
      setPassword("");
      await center.refresh();
      setNotice(action === "test" ? t("邮件服务已接受，请核对收件箱。") :
        action === "save" ? t("已保存，请为需要通知的来源开启邮件。") : t("已移除邮件配置"));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  }
  return <div className="mx-auto flex max-w-[680px] flex-col gap-4 text-13">
    <div><h2 className="text-15 font-semibold">SMTP · TLS 465</h2>
      <p className="mt-1 text-12 text-fg-muted">{t("授权码仅保存在本机。告警邮件包含服务器名称、事件摘要和编号，来源 IP 默认脱敏。")}</p>
    </div>
    <Field label={t("SMTP 服务器")}><Input value={form.host} placeholder="smtp.example.com" autoComplete="off"
      onChange={(e) => setForm({ ...form, host: e.target.value.trim() })} /></Field>
    <Field label={t("发件邮箱与登录账号")}><Input value={form.sender} type="email" autoComplete="off"
      onChange={(e) => setForm({ ...form, sender: e.target.value.trim() })} /></Field>
    <Field label={t("邮箱授权码")}><Input value={password} type="password" autoComplete="new-password"
      onChange={(e) => setPassword(e.target.value)} /></Field>
    <Field label={t("收件邮箱")}><Input value={form.recipient} type="email"
      onChange={(e) => setForm({ ...form, recipient: e.target.value.trim() })} /></Field>
    <Checkbox checked={!!form.includeIp} label={t("在安全告警邮件中显示完整来源 IP")}
      onChange={(e) => setForm({ ...form, includeIp: e.target.checked })} />
    <div className="flex flex-wrap items-center gap-2">
      <MailPreview />
      {saved && <>
        <Button onClick={() => setAction("remove")}>{names.remove}</Button>
        <Button variant="secondary" onClick={() => setAction("test")}>{names.test}</Button>
      </>}
      <Button className="ml-auto" variant="contrast" disabled={!form.host || !form.recipient || !form.sender || !password}
        onClick={() => setAction("save")}>{names.save}</Button>
    </div>
    {notice && <p role="status">{notice}</p>}
    <div className="rounded-xl bg-fg/[0.04] p-4 leading-6 text-fg-muted">
      <p>{t("同一来源和接口的同级同类提醒在 10 分钟内合并。级别升高会再次通知。")}</p>
      <p>{t("提交前失败最多重试两次。提交结果未知时不重复发送。")}</p>
    </div>
    <ConfirmDialog open={!!action} title={action ? names[action] : ""} onConfirm={() => void confirm()}
      onCancel={() => { setAction(undefined); setError(""); }} pending={busy} error={error || undefined}
      description={<div className="break-all">
        <p>{action === "save" ? form.host : saved?.host} · {action === "save" ? form.recipient : saved?.recipient}</p>
        <p>{action === "test" ? t("将向已保存的收件人发送一封真实测试邮件。") :
          saved ? t("变更配置会关闭原有邮件订阅并取消待发邮件，请重新授权。") : t("保存后可按来源单独开启告警。")}</p>
      </div>} />
  </div>;
}
