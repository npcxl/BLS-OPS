import { MacSegmentGroup } from "@/components/ui/mac-controls";
import { useCallback, useEffect, useRef, useState } from "react";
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
import { currentSession, label, useWatchSession, type SecurityCenterState } from "./use-security";

import { InspectionResult } from "./WatchTasks";
import { MailPanel } from "./MailPanel";
import { ChannelPicker, NotificationPanel } from "./NotificationPanel";
import { SecurityIcon } from "./SecurityIcon";
import { describeTarget, isService, presets, WatchTargetField } from "./WatchTargets";
import { WatchTargets, useWatchTargets } from "./PresetWatch";
import { DatabaseWatchForm } from "./DatabaseWatch";
import { WatchSources } from "./WatchSources";
import { QuickWatch, kindFor } from "./QuickWatch";

const paths = {
  firewall: presets.firewall.path, audit: presets.audit.path,
  waf: "/var/log/modsec_audit.log",
  lua: "/var/log/bls-ops/ip-events.jsonl", auth: "/var/log/auth.log",
  access: "/var/log/nginx/access.log", service: "/var/log/nginx/error.log",
};

const modes = { quick: "批量选择日志", threat: "网络与入侵", health: "服务状态", manual: "单独配置日志" };
type Mode = keyof typeof modes;
const paneKey = (mode: Mode) => mode === "health" ? "threat" : mode;
type ReportCount = (mode: Mode, count: number) => void;

export function WatchPanel({ center, editing, onAddServer }: {
  center: SecurityCenterState; editing: Watch | "new"; onAddServer: () => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  const active = useExtremeStore((s) => s.serverId);
  const watch = editing === "new" ? undefined : editing;
  // Keep visited forms alive for this server only. The two preset tabs share
  // one submission, while manual and discovered logs have separate drafts.
  const [panes, setPanes] = useState<Mode[]>([watch ? (isService(watch.source) ? "health" : "manual")
    : center.data.channels ? "quick" : "manual"]);
  const mode = panes[0];
  const [counts, setCounts] = useState<Partial<Record<Mode, number>>>({});
  const report = useCallback<ReportCount>((key, count) => {
    setCounts(old => old[key] === count ? old : { ...old, [key]: count });
  }, []);
  const navigate = (key: Mode) => {
    if (key !== mode) setPanes(previous => [key, ...previous.filter(v => paneKey(v) !== paneKey(key))]);
  };
  const [target, setTarget] = useState(watch?.serverId || servers.find(s => s.id === center.server)?.id ||
    servers.find((s) => s.id === active)?.id || (servers.length === 1 ? servers[0].id : ""));
  const host = servers.find((s) => s.id === target);
  const [busy, setBusy] = useState(false);
  const close = () => { center.edit(null); center.setRequest(""); };
  const databaseFirst = center.scope === "database" || center.server.startsWith("db:");
  const databaseForm = <DatabaseWatchForm center={center} existing={watch} busy={busy} setBusy={setBusy} />;
  const serverForm = <>
    {servers.length ? <Field label={t("服务器")}>
      <Select ariaLabel={t("选择服务器")} value={target} disabled={busy || !!watch}
        options={servers.map((s) => ({ value: s.id, label: s.name + " · " + s.host }))}
        placeholder={t("请选择一台已保存的服务器")} onChange={(id) => {
          if (id !== target && center.request && center.server) center.setRequest("");
          if (id !== target) { setPanes([mode]); setCounts({}); }
          setTarget(id);
        }} />
    </Field> : <Button variant="contrast" onClick={() => { close(); onAddServer(); }}>{t("新建服务器")}</Button>}
    {!watch && host && <div role="group" aria-label={t("值守类别")}
      className="sticky -top-3 z-10 flex flex-wrap items-center gap-1 bg-surface-1 py-2">
      <MacSegmentGroup value={mode} fullWidth>
        {(Object.keys(modes) as Mode[]).map(key =>
          <Button key={key} size="sm" variant={mode === key ? "secondary" : "ghost"} disabled={busy}
            className="min-w-0 grow gap-1 px-1.5" aria-label={t(modes[key])}
            aria-description={counts[key] ? t("已选 {{n}} 个", { n: counts[key] }) : undefined}
            aria-pressed={mode === key} onClick={() => navigate(key)}>
            {t(modes[key])}
            {!!counts[key] && <span className={"min-w-4 rounded-full px-1 text-center text-11 tabular-nums " +
              (mode === key ? "bg-fg text-surface-1" : "bg-fg/[0.07] text-fg-muted")}>{counts[key]}</span>}
          </Button>)}
      </MacSegmentGroup>
    </div>}
    {host ? panes.map(key =>
      <div key={target + ":" + paneKey(key)} hidden={key !== mode} inert={key !== mode}
        className={key === mode ? "contents" : "hidden"}>
        {key === "quick" ? <QuickWatch center={center} target={target} busy={busy} setBusy={setBusy} report={report} /> :
          <WatchForm mode={key} center={center} server={target} existing={watch} busy={busy} setBusy={setBusy}
            close={close} report={report} navigate={navigate} />}
      </div>) : <p className="text-fg-muted">{t("先选择服务器，再检测可用日志。")}</p>}
  </>;
  return <Modal open title={watch ? t("编辑值守") : t("新建值守")} headerPrefix={<SecurityIcon kind="watch" size={21} />}
    className="watch-sheet" width={600} busy={busy} onClose={close} closeOnBackdrop={false}>
    <div className="flex min-w-0 flex-col gap-4 pb-2 text-13">
      {!!center.request && <p className="break-words rounded-lg bg-fg/[0.045] p-3 leading-6">{t("来自对话")} · {center.request}</p>}
      {watch ? watch.source === "database" ? databaseForm : serverForm : <WatchSources initial={databaseFirst ? "database" : "server"} busy={busy} database={databaseForm}>{serverForm}</WatchSources>}
    </div>
  </Modal>;
}

function WatchForm({ center, server, mode, existing, busy, setBusy, close, report, navigate }: {
  report: ReportCount; navigate: (mode: Mode) => void;
  mode: Mode; center: SecurityCenterState; server: string; existing?: Watch; busy: boolean; setBusy: (v: boolean) => void; close: () => void;
}) {
  const { t } = useTranslation();
  const { data, refresh, request } = center;
  const [showMail, setShowMail] = useState(false);
  const service = mode === "health";
  const preset = service || mode === "threat";
  const multiple = preset && !existing;
  const [configured, setConfigured] = useState(!!existing || preset);
  const host = useDomainStore((s) => s.servers.find((v) => v.id === server));
  const session = useWatchSession(server);
  const connected = !!session;
  const [pendingRead, setPendingRead] = useState<{ id?: string; multiple?: boolean }>();
  const [preview, setPreview] = useState<CollectorPreview>();
  const [result, setResult] = useState<ScanResult>();
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");

  const [confirm, setConfirm] = useState<"apply" | "watch">();
  useEffect(() => {
    setPreview(undefined);
    setResult(undefined);
    setConfirm(undefined);
  }, [session]);
  const lock = useRef(false);
  const initial = service ? "nginx" : /登录|ssh/i.test(request) ? "auth" : "access";
  const [form, setForm] = useState<WatchRequest>({
    serverId: server, source: existing?.source === "database" ? initial : existing?.source ?? initial, path: existing?.path ?? presets[initial].path,
    threshold: existing?.threshold ?? 20, ai: !!existing?.ai,
    channels: existing?.channels ?? (data.channels ? [] : undefined),
    mail: existing?.mail ?? (/邮件|邮箱/.test(request) && data.mail ? 2 : 0),
  });
  const monitored = data.watches.filter((item) => item.serverId === server);
  const batch = useWatchTargets(monitored, form, multiple && connected ? server : undefined);
  const healthCount = batch.selected.filter(isService).length;
  const threatCount = batch.selected.length - healthCount;
  const manualCount = configured && form.path.trim() ? 1 : 0;
  useEffect(() => {
    if (existing) return;
    if (multiple) {
      report("health", healthCount);
      report("threat", threatCount);
    } else report("manual", manualCount);
  }, [existing, multiple, healthCount, threatCount, manualCount, report]);
  const hasLogs = multiple ? batch.rows.some(row => !isService(row.source)) : !service;
  const hasServices = multiple ? batch.rows.some(row => isService(row.source)) : service;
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
    if (currentSession(server) !== session || info.sessionId !== session)
      throw new Error(t("请核对服务器连接和监控设置"));
    setPreview(info);
  });
  const readBack = async (receipt: { id?: string; multiple?: boolean }) => {
    if (!await refresh()) {
      setPendingRead(receipt);
      return;
    }
    setPendingRead(undefined);
    if (receipt.id) {
      if (receipt.multiple) center.setServer(server);
      center.saved(receipt.id);
      if (receipt.multiple) center.select(null);
    }
  };
  const save = async (input: WatchRequest) => {
    const { id } = await securityApi.watch({ ...input, createOnly: !existing });
    await readBack({ id });
  };
  const collecting = monitored.find((item) => item.path === form.path);
  const duplicate = !!collecting && collecting.id !== existing?.id;
  const invalidThreshold = hasLogs && (!Number.isInteger(form.threshold) || form.threshold < 1 || form.threshold > 10000);
  const routes = data.channels?.filter((c) => c.enabled && form.channels?.includes(c.id));
  const invalidRoutes = routes ? !routes.length || routes.length !== form.channels?.length : !data.mail;
  const recipients = routes ? routes.map((c) => c.name).join(", ") : data.mail?.recipient;
  const invalidPolicy = (form.mail > 0 && invalidRoutes) || (form.ai && !data.model) || invalidThreshold;
  const missingTarget = multiple ? batch.missing || batch.duplicate : !(service ? form.path.slice(form.source.length + 1) : form.path).trim();
  const invalid = !!pendingRead || missingTarget || invalidPolicy || (multiple ? !batch.pending.length || batch.probing || !!batch.blocked.length : duplicate);
  const luaConflict = monitored.some((w) => w.path === paths.lua && w.id !== existing?.id);
  const commit = () => run(async () => {
    if (!session || currentSession(server) !== session || pendingRead)
      throw new Error(t("请核对服务器连接和监控设置"));
    if (confirm === "watch") {
      if (invalid || !connected || (existing && existing.id !== collecting?.id)) throw new Error(t("请核对服务器连接和监控设置"));
      if (!multiple) return save(form);
      setConfirm(undefined);
      const saved = await batch.execute(false);
      if (saved.length === batch.pending.length) {
        await readBack({ id: saved[0], multiple: batch.rows.length > 1 });
      } else {
        if (saved.length) await readBack({});
        setNotice(t("已开启 {{done}} 项，{{failed}} 项失败。修正后可重试，已开启的任务会跳过。", {
          done: saved.length, failed: batch.pending.length - saved.length,
        }));
      }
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
  const saving = multiple ? t("开启值守") + " · " + batch.pending.length : !existing ? t("开启值守") : existing.enabled ? t("保存设置") : t("重新启用");
  return <>
    <div className="flex flex-wrap items-center gap-2">
      <div className="min-w-0 flex-1">
        <p className="font-medium">{connected ? t("SSH 已连接") : t("SSH 未连接")}</p>
        <p className="mt-1 text-12 text-fg-muted">{multiple && connected && (!service || hasLogs) ? t("自动检测日志可读性。创建文件或修改权限前会请你确认。") : service ? t("仅查询服务状态，不执行重启、部署或配置变更。") : connected ? t("只读检测可用日志，不修改服务器配置。") : t("连接后可检测日志、检查一次或开启值守。")}</p>
      </div>
      {!connected ? <Button disabled={busy} variant="contrast" onClick={() => void run(async () => {
        if (!await enterExtremeForServer(host)) throw new Error(t("请先连接目标服务器"));
      })}>{t("连接服务器")}</Button> : preset ? null :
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
          <SecurityIcon kind={kindFor(path)} small /><span className="min-w-0 flex-1"><span className="block">{label(kindFor(path))}</span>
            <span className="break-all font-mono text-12 text-fg-muted">{path}</span></span>
          <span className="text-12 text-fg-muted">{tracked ? t("查看值守") : configured && form.path === path ? t("已选择") : t("选择")}</span>
        </button>;
      })}
    </div>}
    {!configured && <Button className="self-start" variant="secondary" disabled={busy} onClick={() => setConfigured(true)}>
      {t("手动填写日志路径")}
    </Button>}
    {configured && <fieldset disabled={busy || !!pendingRead} className="flex min-w-0 flex-col gap-3 border-t border-fg/10 pt-4">
      {multiple ? <WatchTargets onOther={() => navigate(service ? "threat" : "health")} setBusy={setBusy} service={service} batch={batch} view={id => { close(); center.select(id); }} />
        : preset ? <WatchTargetField source={form.source} path={form.path} locked onChange={path => patch({ path })} /> : <>
      <div className="grid grid-cols-[minmax(145px,1fr)_minmax(0,2fr)] gap-3 max-[720px]:grid-cols-1">
        <Field label={t("日志类型")}><Select disabled={!!existing} value={form.source} ariaLabel={t("日志类型")}
          options={Object.keys(paths).map((v) => ({ value: v, label: label(v) }))}
          onChange={(v) => patch({ source: v as LogKind, path: paths[v as keyof typeof paths] })} /></Field>
        <Field label={t("服务器日志路径")}><Input readOnly={!!existing} value={form.path} onChange={(e) => patch({ path: e.target.value })} /></Field>
      </div>
      <p className="text-12 leading-5 text-fg-muted">{form.source === "lua" ? t("SQL 注入标签需要已有 WAF 判定。未核实代理链时，来源 IP 可能是代理地址。") :
        form.source === "service" ? t("提取服务错误信号，原始日志留在服务器。") :
        t(presets[form.source].description)}</p>
      </>}
      <div className="grid grid-cols-2 gap-3 max-[700px]:grid-cols-1">
        {hasLogs && <Field label={t(multiple ? "日志事件升级为 P2 的次数" : "同一事件升级为 P2 的次数")}><Input type="number" min={1} max={10000} value={form.threshold || ""}
          onChange={(e) => patch({ threshold: Number(e.target.value) })} /></Field>}
        <Field label={t("通知条件")}><Select value={String(form.mail)} ariaLabel={t("通知条件")}
          options={[t("不通知"), t("仅 P1 紧急"), t("P1 和 P2"), t("所有级别")].map((v, i) => ({ value: String(i), label: v })).filter(v => !hasServices || hasLogs || form.mail === 1 || v.value !== "1")}
          onChange={(v) => patch({ mail: Number(v) })} /></Field>
      </div>
      {hasServices && <p className="text-12 leading-5 text-fg-muted">{t("连续两次确认同一异常才产生 P2 事件。")}</p>}
      {hasServices && form.mail === 1 && <p className="text-12 text-warning">{t("仅通知 P1 时，服务异常只在应用内记录。")}</p>}
      {invalidThreshold && <p role="alert" className="text-12 text-danger">{t("请输入 1 到 10000 之间的整数")}</p>}
      {!multiple && duplicate && <Button className="self-start" size="sm" variant="secondary" onClick={() => { close(); center.select(collecting!.id); }}>{t("该目标已在值守，查看任务")}</Button>}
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
    {(multiple ? batch.rows.length === 1 && hasLogs : !service && (preview || configured)) && <details className="text-12 leading-5 text-fg-muted">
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
        const folder = await securityApi.exportNode(multiple ? batch.rows[0].input : form);
        setNotice(t("已导出，请查看目录中的 README.md") + " · " + folder);
      })}>{t("导出节点包")}</Button>
    </div>}
    </details>}
    <p className="text-12 leading-5 text-fg-muted">{t("需 Linux、Python 3.8+ 和在线 SSH。应用退出或休眠时停止采集。")}</p>
    {result && <InspectionResult result={result} />}
    {busy && !confirm && !multiple && <p role="status">{t("处理中")}…</p>}
    {pendingRead && <div role="alert">{t("已保存，列表刷新失败。")}
      <Button disabled={busy} onClick={() => void run(() => readBack(pendingRead))}>{t("重试读取")}</Button></div>}
    {notice && <p role="status" className="text-12 text-fg-muted">{notice}</p>}
    {error && !confirm && <p className="break-words text-danger" role="alert">{error}</p>}
    <div className={"flex flex-wrap items-center justify-end gap-2" + (multiple ? " sticky -bottom-3 z-10 border-t border-fg/10 bg-surface-1 py-3" : "")}>
      {batch.progress && <span role="status" className="mr-auto text-12 text-fg-muted">{batch.progress}</span>}
      <Button disabled={busy} onClick={close}>{t("取消")}</Button>
      {configured && <>
        <Button variant="secondary" disabled={busy || !connected || missingTarget || invalidThreshold}
          onClick={() => void run(async () => {
            setResult(undefined);
            if (multiple) await batch.execute(true);
            else {
              const scan = await securityApi.inspect({ ...form, ai: false, mail: 0 });
              if (currentSession(server) === session) setResult(scan);
            }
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
      summaryRows={confirm === "watch" ? [
        { label: t("服务器"), value: [host.name, host.host].filter(Boolean).join(" · ") },
        ...(multiple ? batch.pending : [form]).map(({ source, path }) => ({
          label: label(source), value: describeTarget(source, path), path: !isService(source),
        })),
        ...(hasServices ? [{ label: t("服务状态"), value: t("连续两次确认同一异常才产生 P2 事件。") }] : []),
        ...(hasLogs ? [
          { label: t("告警阈值"), value: t("同一事件累计 {{n}} 次时升级为 P2", { n: form.threshold }) },
          { label: t("桌面在线值守"), value: t("首次从文件末尾开始，恢复后从上次位置继续。") },
        ] : []),
        { label: t("AI 研判"), value: form.ai ? data.model || "—" : t("此来源未授权 AI") },
        { label: t("通知渠道"), value: form.mail > 0 ? (recipients || "—") + " · P1–P" + form.mail : t("不通知") },
      ] : undefined}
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
          {multiple ? batch.pending.map(({ source, path }) =>
            <p key={source} className="break-all">{label(source)} · {describeTarget(source, path)}</p>)
            : <p>{label(form.source)} · {describeTarget(form.source, form.path)}</p>}
          {hasServices && <p>{t("连续两次确认同一异常才产生 P2 事件。")}</p>}
          {hasLogs && <p>{t("首次从文件末尾开始，恢复后从上次位置继续。")} · P2 ≥ {form.threshold}</p>}
          {form.ai && <p>{t("允许 AI 研判")} · {data.model}</p>}
          {form.mail > 0 && <p>{t("通知渠道")} · {recipients} · P1–P{form.mail}</p>}
        </>}
      </div>}
      onCancel={() => { setConfirm(undefined); setError(""); }} onConfirm={commit} />
  </>;
}
