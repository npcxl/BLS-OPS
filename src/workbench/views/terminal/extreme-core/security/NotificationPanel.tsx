import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { notifications, type NotifyChannel, type NotifyKind, type ChannelSettings, type Delivery } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { Checkbox, Input } from "@/components/ui/input";
import { Field } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { SecurityIcon } from "./SecurityIcon";
import { MailPanel } from "./MailPanel";
import { dateText, label, type SecurityCenterState } from "./use-security";

const titles: Record<NotifyKind, string> = { smtp: "邮件 · SMTP", dingtalk: "钉钉机器人", wecom: "企业微信群机器人",
  webhook: "自定义 Webhook", sms: "短信 API", twilio: "Twilio SMS" };
const initial: ChannelSettings = { kind: "dingtalk", name: "", endpoint: "", secret: "", recipient: "", sender: "" };

export function ChannelPicker({ channels, selected, change }: {
  channels: NotifyChannel[]; selected: string[]; change: (ids: string[]) => void;
}) {
  const { t } = useTranslation();
  const enabled = channels.filter((channel) => channel.enabled);
  const valid = selected.filter((id) => enabled.some((ch) => ch.id === id));
  return <div className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg bg-fg/[0.035] px-3 py-2 text-12">
    {enabled.length === 0 && <span className="text-fg-muted">{t("请先到安全中心的通知渠道添加接收方式")}</span>}
    {enabled.map((ch) => <Checkbox key={ch.id} checked={valid.includes(ch.id)} label={ch.name}
      onChange={(e) => change(e.target.checked ? [...valid, ch.id] : valid.filter((id) => id !== ch.id))} />)}
    {selected.length !== valid.length && <Button size="xs" onClick={() => change(valid)}>{t("移除失效渠道")}</Button>}
  </div>;
}

type Command = { item: NotifyChannel; action: "enable" | "disable" | "test" | "remove" };
export function NotificationPanel({ center }: { center: SecurityCenterState }) {
  const { t } = useTranslation();
  const [form, setForm] = useState(initial);
  const [view, setView] = useState<"channels" | "history" | "add">("channels");
  const [records, setRecords] = useState<Delivery[]>([]);
  const [confirm, setConfirm] = useState<Command>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const channels = center.data.channels ?? [];
  const load = async () => { try { setRecords((await notifications.list()).entries); } catch (e) { setError(String(e)); } };
  useEffect(() => {
    if (view !== "history") return;
    void load();
    const id = window.setInterval(load, 8000);
    return () => window.clearInterval(id);
  }, [view]);
  const run = async (cmd?: Command) => {
    if (busy) return;
    setBusy(true); setError(""); setNotice("");
    try {
      if (cmd) {
        await notifications.action(cmd.item.id, cmd.action);
        setNotice(cmd.action === "test" ? t("服务已受理测试请求，请核对接收端。") : t("渠道状态已更新"));
      } else {
        await notifications.create(form);
        setForm(initial); setView("channels");
        setNotice(t("渠道已添加。请在值守或自动化任务中勾选。"));
      }
      setConfirm(undefined);
      await center.refresh();
    } catch (e) { setError(String(e)); } finally { setBusy(false); }
  };
  const choose = (kind: NotifyKind) => { setForm({ ...initial, kind }); setView("add"); setError(""); setNotice(""); };
  const actions = { enable: t("启用"), disable: t("停用"), remove: t("移除"), test: t("发送测试通知") };
  const field = (key: keyof Omit<ChannelSettings,"kind">, title:string, placeholder="", secret=false) =>
    <Field label={t(title)}><Input type={secret ? "password" : "text"} autoComplete={secret ? "new-password" : "off"}
      value={form[key]} placeholder={placeholder} onChange={(e) => setForm({ ...form, [key]: e.target.value.trim() })} /></Field>;
  return <section className="mx-auto max-w-[760px] space-y-4">
    <div className="flex flex-wrap items-center gap-2">
      <Button size="sm" variant={view==="channels" ? "secondary" : "ghost"} onClick={() => setView("channels")}>{t("已接入")} · {channels.length}</Button>
      <Button size="sm" variant={view==="history" ? "secondary" : "ghost"} onClick={() => setView("history")}>{t("投递记录")}</Button>
      <Button variant="contrast" className="ml-auto" onClick={() => choose(initial.kind)}>{t("添加渠道")}</Button>
    </div>
    {view==="channels" && <>
      <p className="text-12 leading-5 text-fg-muted">{t("通知仅包含摘要，不发送原始日志、指令或模型回复。邮件中的来源 IP 默认脱敏。")}</p>
      {!channels.length && <div className="grid grid-cols-2 gap-2 max-[640px]:grid-cols-1">
        {(Object.keys(titles) as NotifyKind[]).map((kind) => <Button key={kind} variant="outline" size="lg" onClick={() => choose(kind)}><SecurityIcon kind={kind} small />{t(titles[kind])}</Button>)}
      </div>}
      {channels.map((ch) => <div key={ch.id} className="flex flex-wrap items-center gap-2 border-b border-fg/10 pb-3">
        <SecurityIcon kind={ch.kind} /><div className="mr-auto min-w-0 break-all"><b>{ch.name}</b>
          <p className="text-12 text-fg-muted">{t(titles[ch.kind])} · {ch.enabled ? t("已启用") : t("已停用")}</p></div>
        {ch.kind==="smtp" ? <Button size="sm" onClick={() => choose("smtp")}>{t("管理邮件")}</Button> :
          (["test",ch.enabled?"disable":"enable","remove"] as const).map((action) =>
            <Button key={action} size="sm" disabled={busy || (action==="test" && !ch.enabled)} onClick={() => {setError("");setConfirm({ item: ch, action });}}>{actions[action]}</Button>)}
      </div>)}
    </>}
    {view==="add" && <>
      <Field label={t("接收方式")}><Select value={form.kind} onChange={(value) => choose(value as NotifyKind)}
        options={(Object.keys(titles) as NotifyKind[]).map((kind) => ({ value: kind, label: t(titles[kind]) }))} /></Field>
      {form.kind==="smtp" ? <MailPanel center={center} /> : <fieldset disabled={busy} className="flex min-w-0 flex-col gap-3">
        {field("name","渠道名称",t("例如，生产值班组"))}
        {field("endpoint",form.kind==="twilio"?"Account SID":"HTTPS Webhook / API",form.kind==="twilio"?"AC…":"https://…",true)}
        {form.kind!=="wecom" && field("secret", form.kind==="twilio" ? "Auth Token" : form.kind==="dingtalk" ? "加签密钥（可选）" : "Bearer Token（可选）","",true)}
        {form.kind==="twilio" && field("sender","发送号码（国际格式）","+…")}
        {(form.kind==="twilio" || form.kind==="sms") && field("recipient","接收号码（国际格式）","+…",true)}
        {form.kind==="sms" && <p className="text-12">{t("适用于接收 JSON 的短信网关")} · POST {"{ to, message, id }"}</p>}
        {form.kind==="webhook" && <p className="text-12">POST {"{ id, title, message, source }"} · Idempotency-Key</p>}
        <p className="text-12 text-fg-muted">{t("地址和密钥保存在本机凭据管理器，仅支持公网 HTTPS。保存不会发送消息。")}</p>
        <Button variant="contrast" className="self-end" disabled={!form.name || !form.endpoint} onClick={() => void run()}>{t("保存渠道")}</Button>
      </fieldset>}
    </>}
    {view==="history" && <div>
      {!records.length && <p className="py-8 text-center text-fg-muted">{t("暂无投递记录")}</p>}
      {records.map((r,i) => <div key={i} className="flex flex-wrap items-center gap-2 border-b border-fg/10 py-3 text-12">
        <span className="text-fg-muted">{dateText(r.time)}</span><strong>{r.channel}</strong><span>{r.phase}</span>
        <span className="ml-auto">{r.status==="accepted"?t("已受理"):label(r.status)} · {r.attempts}</span>
        <span className="w-full break-all text-fg-muted">{r.event} {r.reason}</span>
      </div>)}
    </div>}
    {notice && <p role="status" className="text-12">{notice}</p>}
    {error && !confirm && <p role="alert" className="break-all text-danger">{error}</p>}
    <ConfirmDialog open={!!confirm} title={confirm ? actions[confirm.action] : ""} pending={busy} error={error || undefined}
      description={confirm?.item.name+" · "+(confirm?.action==="test" ? t("将真实发送一条通知，短信可能产生费用。") :
        confirm?.action==="enable" ? t("启用后可在任务中选择此渠道。") : t("将取消此渠道待发送的通知并移除值守订阅。"))}
      onCancel={() => {setConfirm(undefined); setError("");}} onConfirm={() => void run(confirm)} />
  </section>;
}
