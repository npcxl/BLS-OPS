import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type CollectorPreview, type LogKind, type ScanResult, type Watch, type WatchRequest } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { Checkbox, Input } from "@/components/ui/input";
import { Field, Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { effectivePermission, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { enterExtremeForServer } from "../enter-extreme";
import { label, useWatchConnection, type SecurityCenterState } from "./use-security";

import { ShieldCheck } from "@/components/icons";
import { InspectionResult } from "./WatchTasks";
import { MailPanel } from "./MailPanel";
import { ChannelPicker, NotificationPanel } from "./NotificationPanel";
import { QuickWatch, kindFor } from "./QuickWatch";

const paths: Record<LogKind, string> = {
  waf: "/var/log/modsec_audit.log",
  lua: "/var/log/bls-ops/ip-events.jsonl", auth: "/var/log/auth.log",
  access: "/var/log/nginx/access.log", service: "/var/log/nginx/error.log",
};

export function WatchPanel({ center, editing, onAddServer }: {
  center: SecurityCenterState; editing: Watch | "new"; onAddServer: () => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  const active = useExtremeStore((s) => s.serverId);
  const watch = editing === "new" ? undefined : editing;
  const [quick, setQuick] = useState(!watch && !!center.data.channels);
  const [target, setTarget] = useState(watch?.serverId || center.server ||
    servers.find((s) => s.id === active)?.id || (servers.length === 1 ? servers[0].id : ""));
  const host = servers.find((s) => s.id === target);
  const [busy, setBusy] = useState(false);
  const close = () => { center.edit(null); center.setRequest(""); };
  return <Modal open title={watch ? t("编辑值守") : t("新建值守")} headerPrefix={<ShieldCheck size={17} />}
    width={600} busy={busy} onClose={close} closeOnBackdrop={false}>
    <div className="flex min-w-0 flex-col gap-4 pb-2 text-13">
      {!!center.request && <p className="break-words rounded-lg bg-fg/[0.045] p-3 leading-6">{t("来自对话")} · {center.request}</p>}
      {servers.length ? <Field label={t("服务器")}>
        <Select ariaLabel={t("选择服务器")} value={target} disabled={busy || !!watch}
          options={servers.map((s) => ({ value: s.id, label: s.name + " · " + s.host }))}
          placeholder={t("请选择一台已保存的服务器")} onChange={(id) => {
            if (id !== target && center.request && center.server) center.setRequest("");
            setTarget(id);
          }} />
      </Field> : <Button variant="contrast" onClick={() => { close(); onAddServer(); }}>{t("新建服务器")}</Button>}
      {!watch && host && <div className="flex flex-wrap gap-1">
        <Button size="sm" variant={quick ? "secondary" : "ghost"} disabled={busy} aria-pressed={quick}
          onClick={() => setQuick(true)}>{t("批量选择日志")}</Button>
        <Button size="sm" variant={quick ? "ghost" : "secondary"} disabled={busy} aria-pressed={!quick}
          onClick={() => setQuick(false)}>{t("单独配置日志")}</Button>
      </div>}
      {host && quick ? <QuickWatch key={target} center={center} target={target} busy={busy} setBusy={setBusy} /> :
        host ? <WatchForm key={target} center={center} server={target} existing={watch} busy={busy} setBusy={setBusy} close={close} />
        : <p className="text-fg-muted">{t("先选择服务器，再检测可用日志。")}</p>}
    </div>
  </Modal>;
}

function WatchForm({ center, server, existing, busy, setBusy, close }: {
  center: SecurityCenterState; server: string; existing?: Watch; busy: boolean; setBusy: (v: boolean) => void; close: () => void;
}) {
  const { t } = useTranslation();
  const { data, refresh, request } = center;
  const [showMail, setShowMail] = useState(false);
  const [configured, setConfigured] = useState(!!existing);
  const host = useDomainStore((s) => s.servers.find((v) => v.id === server));
  const connected = useWatchConnection(server);
  const [preview, setPreview] = useState<CollectorPreview>();
  const [result, setResult] = useState<ScanResult>();
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");

  const [confirm, setConfirm] = useState<"apply" | "watch">();
  const lock = useRef(false);
  const initial = /登录|ssh/i.test(request) ? "auth" : "access";
  const [form, setForm] = useState<WatchRequest>({
    serverId: server, source: existing?.source ?? initial, path: existing?.path ?? paths[initial],
    threshold: existing?.threshold ?? 20, ai: !!existing?.ai,
    channels: existing?.channels ?? (data.channels ? [] : undefined),
    mail: existing?.mail ?? (/邮件|邮箱/.test(request) && data.mail ? 2 : 0),
  });
  const monitored = data.watches.filter((item) => item.serverId === server);
  const patch = (values: Partial<WatchRequest>) => {
    setResult(undefined);
    setError("");
    setForm((prev) => ({ ...prev, ...values }));
  };
  const run = async (action: () => Promise<void>) => {
    if (lock.current) return;
    lock.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await action();
      setConfirm(undefined);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
      lock.current = false;
    }
  };
  const probe = (site = "") => run(async () => {
    setResult(undefined);
    setPreview(undefined);
    const info = await securityApi.probe(server, site);
    setPreview(info);
  });
  const save = async (input: WatchRequest) => {
    const { id } = await securityApi.watch({ ...input, createOnly: !existing });
    await refresh();
    center.saved(id);
  };
  const collecting = monitored.find((item) => item.path === form.path);
  const duplicate = !!collecting && collecting.id !== existing?.id;
  const invalidThreshold = !Number.isInteger(form.threshold) || form.threshold < 1 || form.threshold > 10000;
  const routes = data.channels?.filter((c) => c.enabled && form.channels?.includes(c.id));
  const invalidRoutes = routes ? !routes.length || routes.length !== form.channels?.length : !data.mail;
  const recipients = routes ? routes.map((c) => c.name).join(", ") : data.mail?.recipient;
  const invalidPolicy = (form.mail > 0 && invalidRoutes) || (form.ai && !data.model) || invalidThreshold;
  const invalid = !form.path.trim() || invalidPolicy || duplicate;
  const luaConflict = monitored.some((w) => w.path === paths.lua && w.id !== existing?.id);
  const commit = () => run(async () => {
    if (confirm === "watch") {
      if (invalid || !connected || (existing && existing.id !== collecting?.id)) throw new Error(t("请核对服务器连接和监控设置"));
      await save(form);
    } else if (confirm === "apply" && preview) {
      if (!connected || (!preview.installed && (invalidPolicy || luaConflict))) throw new Error(t("请核对服务器连接和监控设置"));
      const store = useExtremeStore.getState();
      const permissions = useExtremePermissionsStore.getState();
      const change = await securityApi.apply({
        serverId: server, sessionId: preview.sessionId, site: preview.site ?? "", token: preview.token,
        mode: effectivePermission(permissions, store.serverId === server ? store.workspaceId : null, server),
        protectedPaths: permissions.protectedPaths, undo: preview.installed, confirmed: true,
      });
      setPreview(undefined);
      setConfirm(undefined);
      if (change.installed) {
        setConfigured(true);
        patch({ source: "lua", path: paths.lua });
        try {
          await save({ ...form, source: "lua", path: paths.lua });
        } catch (cause) {
          await refresh();
          throw new Error(t("网关已重载，值守未开启。请在下方重新保存值守。") + " " + String(cause));
        }
      } else {
        await refresh();
        setNotice(t("已恢复原配置并暂停对应的 Lua 值守。"));
      }
    }
  });
  if (!host) return null;
  const applyLabel = preview?.installed ? t("撤回 Lua 采集") : t("安装并开启 Lua 值守");
  const saving = !existing ? t("开启值守") : existing.enabled ? t("保存设置") : t("重新启用");
  return <>
    <div className="flex flex-wrap items-center gap-2">
      <div className="min-w-0 flex-1">
        <p className="font-medium">{connected ? t("SSH 已连接") : t("SSH 未连接")}</p>
        <p className="mt-1 text-12 text-fg-muted">{connected ? t("只读检测可用日志，不修改服务器配置。") : t("连接后可检测日志、检查一次或开启值守。")}</p>
      </div>
      {!connected ? <Button disabled={busy} variant="contrast" onClick={() => void run(async () => {
        if (!await enterExtremeForServer(host)) throw new Error(t("请先连接目标服务器"));
      })}>{t("连接服务器")}</Button> :
        <Button variant={!configured ? "contrast" : "secondary"} disabled={busy} onClick={() => void probe()}>
          {preview ? t("重新检测") : t("检测可用日志")}
        </Button>}
    </div>
    {preview && existing && <p role="status" className="break-all text-12 text-fg-muted">{preview.paths.includes(form.path)
      ? t("已检测到当前日志") : t("未在常用路径中发现此日志，可点击「检查一次」验证。")}</p>}
    {preview && !existing && <div className="flex flex-col gap-1">
      <h3 className="mb-1 font-medium">{preview.paths.length ? t("选择一份日志") : t("未检测到可用日志，请手动填写路径。")}</h3>
      {preview.paths.map((path) => {
        const tracked = monitored.find((w) => w.path === path);
        return <button key={path} type="button" disabled={busy}
          aria-pressed={configured && form.path === path}
          className="flex cursor-pointer flex-wrap items-center justify-between gap-1.5 rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-fg/[0.045] aria-pressed:bg-fg/[0.08]"
          onClick={() => {
            if (tracked) { close(); center.select(tracked.id); return; }
            patch({ source: kindFor(path), path });
            setConfigured(true);
          }}>
          <span className="min-w-0"><span className="block">{label(kindFor(path))}</span>
            <span className="break-all font-mono text-12 text-fg-muted">{path}</span></span>
          <span className="text-12 text-fg-muted">{tracked ? t("查看值守") : configured && form.path === path ? t("已选择") : t("选择")}</span>
        </button>;
      })}
    </div>}
    {!configured && <Button className="self-start" variant="secondary" disabled={busy} onClick={() => setConfigured(true)}>
      {t("手动填写日志路径")}
    </Button>}
    {configured && <fieldset disabled={busy} className="flex min-w-0 flex-col gap-3 border-t border-fg/10 pt-4">
      <div className="grid grid-cols-[minmax(145px,1fr)_minmax(0,2fr)] gap-3 max-[720px]:grid-cols-1">
        <Field label={t("日志类型")}><Select disabled={!!existing} value={form.source} ariaLabel={t("日志类型")}
          options={Object.keys(paths).map((v) => ({ value: v, label: label(v) }))}
          onChange={(v) => patch({ source: v as LogKind, path: paths[v as LogKind] })} /></Field>
        <Field label={t("服务器日志路径")}><Input readOnly={!!existing} value={form.path} onChange={(e) => patch({ path: e.target.value })} /></Field>
      </div>
      <p className="text-12 leading-5 text-fg-muted">{form.source === "lua" ? t("SQL 注入标签需要已有 WAF 判定。未核实代理链时，来源 IP 可能是代理地址。") :
        form.source === "waf" ? t("读取 ModSecurity 单行 JSON 的规则标签。出现 SQL 注入标签时提示疑似攻击，无法据此确认是否已拦截。") :
        form.source === "access" ? t("支持标准 combined 日志。仅统计认证、拒绝、限流和服务错误，不读取请求参数。") :
        form.source === "auth" ? t("仅采集 SSH 失败记录，不读取凭据。") : t("提取服务错误信号，原始日志留在服务器。")}</p>
      <div className="grid grid-cols-2 gap-3 max-[700px]:grid-cols-1">
        <Field label={t("同一事件升级为 P2 的次数")}><Input type="number" min={1} max={10000} value={form.threshold || ""}
          onChange={(e) => patch({ threshold: Number(e.target.value) })} /></Field>
        <Field label={t("通知条件")}><Select value={String(form.mail)} ariaLabel={t("通知条件")}
          options={[t("不通知"), t("仅 P1 紧急"), t("P1 和 P2"), t("所有级别")].map((v, i) => ({ value: String(i), label: v }))}
          onChange={(v) => patch({ mail: Number(v) })} /></Field>
      </div>
      {invalidThreshold && <p role="alert" className="text-12 text-danger">{t("请输入 1 到 10000 之间的整数")}</p>}
      {duplicate && <p role="alert" className="text-12 text-danger">{t("这份日志已有值守任务，请直接编辑。")}</p>}
      {form.mail > 0 && <div className="space-y-1.5 text-12">
        <div className="flex items-center gap-2">
          {data.channels ? t("通知渠道") : data.mail?.recipient || t("请先在邮件通知中配置收件人")}
          <Button variant="secondary" size="xs" onClick={() => setShowMail(true)}>{data.channels ? t("管理渠道") : t("配置邮件")}</Button>
        </div>
        {data.channels && <ChannelPicker channels={data.channels} selected={form.channels ?? []} change={(channels) => patch({ channels })} />}
      </div>}
      <Checkbox checked={form.ai} disabled={!data.model && !form.ai} onChange={(e) => patch({ ai: e.target.checked })}
        label={t("允许 AI 研判") + " · " + (data.model ?? t("请先设置默认 AI 模型"))} />
      <p className="text-12 leading-5 text-fg-muted">{t("仅向所选模型发送脱敏统计，P1、P2 自动分析。每台服务器每小时最多 12 次研判。")}</p>
    </fieldset>}
    {(preview || configured) && <details className="text-12 leading-5 text-fg-muted">
      <summary className="cursor-pointer select-none font-medium">{t("高级设置")}</summary>
      {preview && <div className="my-2">
        <b>{preview.mode === "openresty" ? "OpenResty" : t("现有日志接入")}</b>
        <p className="my-1 break-words">{preview.note}</p>
        {preview.sites.length > 1 && <Select ariaLabel={t("选择站点")} options={preview.sites.map((v) => ({ value: v, label: v }))}
          disabled={busy} value={preview.site ?? ""} onChange={(v) => void probe(v)} />}
        {preview.token && (preview.installed || !existing) && <Button className="mt-2" variant="secondary"
          disabled={busy || !connected || (!preview.installed && (invalidPolicy || luaConflict))}
          onClick={() => { setError(""); setConfirm("apply"); }}>{applyLabel}</Button>}
      </div>}
      {configured && <div className="my-3">
      <h3 className="font-medium">{t("独立常驻值守")}</h3>
      <p className="my-2 text-12 leading-5 text-fg-muted">{t("按上方来源导出 Linux 节点包。独立采集和发信，需要在节点配置专用凭据。桌面 AI 研判与节点分开运行。")}</p>
      <Button variant="secondary" disabled={busy} onClick={() => void run(async () => {
        const folder = await securityApi.exportNode(form);
        setNotice(t("已导出，请查看目录中的 README.md") + " · " + folder);
      })}>{t("导出节点包")}</Button>
    </div>}
    </details>}
    <p className="text-12 leading-5 text-fg-muted">{t("依赖 Linux、Python 3.8+ 和在线 SSH。约每 15 秒读取，退出或休眠期间无法实时告警。事件保留 30 天。")}</p>
    {result && <InspectionResult result={result} />}
    {busy && !confirm && <p role="status">{t("处理中")}…</p>}
    {notice && <p role="status" className="text-12 text-fg-muted">{notice}</p>}
    {error && !confirm && <p className="break-words text-danger" role="alert">{error}</p>}
    <div className="flex flex-wrap items-center justify-end gap-2">
      <Button disabled={busy} onClick={close}>{t("取消")}</Button>
      {configured && <>
        <Button variant="secondary" disabled={busy || !connected || !form.path.trim() || invalidThreshold}
          onClick={() => void run(async () => {
            setResult(undefined);
            setResult(await securityApi.inspect({ ...form, ai: false, mail: 0 }));
          })}>{t("检查一次")}</Button>
        <Button variant="contrast" disabled={busy || !connected || invalid}
          onClick={() => { setError(""); setConfirm("watch"); }}>{saving}</Button>
      </>}
    </div>
    {showMail && <Modal open title={data.channels ? t("通知渠道") : t("邮件通知")} onClose={() => setShowMail(false)} width={560}>
      {data.channels ? <NotificationPanel center={center} /> : <MailPanel center={center} />}
    </Modal>}
    <ConfirmDialog open={!!confirm} pending={busy} error={error || undefined}
      title={confirm === "apply" ? applyLabel : saving}
      description={<div className="break-words text-13 leading-6">
        <b>{host.name} · {host.host}</b>
        {confirm === "apply" && preview ? <>
          <p>{preview.site}</p><p>{preview.note}</p>
          {preview.changes.map((p) => <p key={p} className="break-all font-mono text-12">{p}</p>)}
          <p>{t("将检查配置并平滑重载网关，变更失败会尝试恢复。不会封禁 IP。")}</p>
          {!preview.installed && <>
            <p>{paths.lua} · P2 ≥ {form.threshold}</p>
            <p>{form.ai ? t("允许 AI 研判") + " · " + data.model : t("此来源未授权 AI")}</p>
            <p>{form.mail ? t("通知渠道") + " · " + recipients + " · P1–P" + form.mail : t("不通知")}</p>
          </>}
        </> : <>
          <p>{label(form.source)} · {form.path} · P2 ≥ {form.threshold}</p><p>{t("首次从文件末尾开始，恢复后从上次位置继续。")}</p>
          {form.ai && <p>{t("允许 AI 研判")} · {data.model}</p>}
          {form.mail > 0 && <p>{t("通知渠道")} · {recipients} · P1–P{form.mail}</p>}
        </>}
      </div>}
      onCancel={() => { setConfirm(undefined); setError(""); }} onConfirm={commit} />
  </>;
}
