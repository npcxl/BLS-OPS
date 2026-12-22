import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type DatabaseMetric, type DatabasePoint, type DatabaseTarget, type DatabaseWatchRequest, type Watch } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { Checkbox, Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ChannelPicker } from "./NotificationPanel";
import { DatabaseReadings } from "./DatabaseReadings";
import { databaseIssue, type SecurityCenterState } from "./use-security";
import { formatModelName } from "@/workbench/model-display";

type Props = { center: SecurityCenterState; existing?: Watch; busy: boolean; setBusy: (value: boolean) => void };
export const policy = "OPS 运行时约每分钟只读采样，连续两次达到阈值或采集失败产生 P2 事件，连续两次正常后恢复。";
export function rulesFor(metrics: DatabaseMetric[]) {
  return Object.fromEntries(metrics.map(m => [m.key, m.limit]));
}
function grouped(metrics: DatabaseMetric[]) {
  const groups = new Map<string, DatabaseMetric[]>();
  for (const m of metrics) {
    if (!groups.has(m.group)) groups.set(m.group, []);
    groups.get(m.group)!.push(m);
  }
  return Array.from(groups);
}

export function DatabaseWatchForm(props: Props) {
  const { t } = useTranslation();
  const [targets, setTargets] = useState<DatabaseTarget[]>();
  const [error, setError] = useState("");
  const [reload, setReload] = useState(0);
  const original = props.existing?.database?.profileId;
  const [id, setId] = useState(original ?? "");
  useEffect(() => {
    let active = true;
    securityApi.databaseTargets().then(items => {
      if (!active) return;
      setTargets(items);
      if (!original && items.length === 1) setId(items[0].profileId);
    }).catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [reload, original]);
  const target = targets?.find(item => item.profileId === id);
  const duplicate = props.center.data.watches.find(w => w.database?.profileId === id && w.id !== props.existing?.id);
  const [saved, setSaved] = useState("");
  async function readBack(watchId: string) {
    props.setBusy(true);
    try {
      if (await props.center.refresh()) {
        props.center.setServer("");
        props.center.saved(watchId, "database");
      } else setSaved(watchId);
    } finally { props.setBusy(false); }
  }
  if (saved) return <div role="status" className="flex items-center justify-between text-warning">
    {t("已保存，列表刷新失败。")}<Button disabled={props.busy} onClick={() => void readBack(saved)}>{t("重试读取")}</Button>
  </div>;
  if (error || !targets?.length || (props.existing && !target)) return <div className="space-y-3 py-6 text-center text-fg-muted">
    <p role="status">{error || (!targets ? t("正在读取已保存的连接…") : props.existing ? t("数据库连接已删除") :
      t("未找到可值守的连接。请先在 OPS 中保存 MySQL、PostgreSQL、Redis 或 SQLite 连接。"))}</p>
    {(error || targets) && <Button onClick={() => { setError(""); setTargets(undefined); setReload(n => n + 1); }}>{t("重试读取")}</Button>}
  </div>;
  return <div className="space-y-3">
    <Select ariaLabel={t("数据库连接")} value={id} disabled={props.busy || !!props.existing}
      placeholder={t("请选择已保存的数据库连接")} options={targets.map(p => ({ value: p.profileId, label: p.name + " · " + p.engine, description: p.endpoint }))}
      onChange={setId} />
    {target && <div className="break-all font-mono text-12 text-fg-muted">{target.endpoint}</div>}
    {duplicate ? <div role="status">{t("此连接已创建值守。")} <Button onClick={() => props.center.edit(duplicate)}>{t("编辑")}</Button></div> :
      target && (target.binding ? <Settings key={target.profileId + target.binding} {...props} target={target} readBack={readBack} /> :
        <p role="alert" className="text-warning">{t("请先修复已保存的 SSH 隧道配置。")}</p>)}
  </div>;
}

export function DatabaseConnecting({ attempt }: { attempt: number }) {
  const { t } = useTranslation();
  if (!attempt) return null;
  return <p role="status" className="py-1 text-12 font-medium text-fg-muted">
    {attempt > 1 ? t("网络不稳定，正在进行第 {{n}}/3 次连接…", { n: attempt }) : t("正在自动连接并只读检查数据库…")}
  </p>;
}

function Settings({ target, center, existing, setBusy, busy, readBack }: Props & { target: DatabaseTarget; readBack: (id: string) => Promise<void> }) {
  const { t } = useTranslation();
  const changed = existing && existing.database?.binding !== target.binding;
  const [rules, setRules] = useState(() => rulesFor(!changed && existing?.database ? existing.database.metrics : target.metrics.filter(m => m.key !== "clientSessions")));
  const [ai, setAi] = useState(!changed && !!existing?.ai);
  const [channels, setChannels] = useState(!changed && existing?.channels || []);
  const [preview, setPreview] = useState<DatabasePoint>();
  const previewRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (preview) previewRef.current?.scrollIntoView?.({ block: "start" });
  }, [preview]);
  const [attempt, setAttempt] = useState(0);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState("");
  const metrics = target.metrics.filter(m => m.key in rules).map(m => ({ ...m, limit: rules[m.key] }));
  const invalid = metrics.some(m => m.limit !== null && !(m.limit > 0 && m.limit <= 1e12));
  const routes = center.data.channels?.filter(c => channels.includes(c.id) && c.enabled) ?? [];
  const submit = existing ? existing.enabled ? t("保存设置") : t("重新启用") : t("开启值守");
  function patch(next: typeof rules) {
    setRules(next);
    setPreview(undefined);
    setError("");
  }
  async function run(once: boolean) {
    if (busy || invalid || !target.binding) return;
    const input: DatabaseWatchRequest = { profileId: target.profileId, binding: target.binding, rules,
      watchId: existing?.id, revision: existing?.revision, ai: !once && ai, channels: once ? [] : channels };
    setBusy(true);
    setAttempt(1);
    setError("");
    setPreview(undefined);
    try {
      if (once) setPreview(await securityApi.inspectDatabase(input, setAttempt));
      else {
        const { id } = await securityApi.watchDatabase(input, setAttempt);
        setAttempt(0);
        setConfirm(false);
        await readBack(id);
      }
    } catch (e) { setError(databaseIssue(e)); }
    finally { setAttempt(0); setBusy(false); }
  }
  return <>
    {changed && <p role="alert" className="text-warning">{t("连接配置已变更，请重新核对并保存值守")}</p>}
    <fieldset disabled={busy} className="min-w-0 space-y-3">
      <div className="rounded-xl bg-fg/[0.04] p-3 text-12 leading-5">
        <p className="font-medium">{t("已选 {{n}} 项指标", { n: metrics.length })} · {t("不采集业务行或 SQL 正文。")}</p>
        <p className="text-fg-muted">{t(policy)}</p>
      </div>
      <p className="text-12 text-fg-muted">{t("展开分组调整指标和阈值。留空仅记录，累计值按原值比较。")}</p>
      <div className="divide-y divide-fg/10">
        {grouped(target.metrics).map(([group, items]) => {
          const count = items.filter(m => m.key in rules).length;
          const complete = count === items.length;
          return <details key={group}>
            <summary className="cursor-pointer py-2.5 font-medium"><span className="float-right text-12 tabular-nums text-fg-muted">{count} / {items.length}</span>{t(group)}</summary>
            <div className="mb-2 space-y-2 rounded-lg bg-fg/[0.03] p-3">
              {items.some(m => m.key === "clientSessions") && <p className="text-12 text-fg-muted">{t("仅统计采样时可见的连接，最多保留前 8 个 IP，随最近 20 次采样保存在本机。")}</p>}
              {items.some(m => m.key === "repeatRate") && <p className="text-12 text-fg-muted">{t("按语句指纹比较两次采样的执行次数。高频调用是排查循环脚本的线索。")}</p>}
              {items.length > 1 && <Button size="xs" onClick={() => {
                const next = { ...rules };
                for (const m of items) {
                  if (complete && m.key !== "latency") delete next[m.key];
                  else if (!(m.key in next)) next[m.key] = m.limit;
                }
                patch(next);
              }}>{complete ? t("取消可选项") : t("全选")}</Button>}
              {items.map(m => <div key={m.key} className="flex min-h-8 flex-wrap items-center justify-between gap-2">
                <Checkbox label={t(m.title)} checked={m.key in rules} disabled={m.key === "latency"}
                  onChange={e => {
                    const next = { ...rules };
                    if (e.target.checked) next[m.key] = m.limit;
                    else delete next[m.key];
                    patch(next);
                  }} />
                {m.key in rules && (m.unit === "bool" ? <Checkbox checked={rules[m.key] === 1} label={t("为是时告警")}
                  onChange={e => patch({ ...rules, [m.key]: e.target.checked ? 1 : null })} /> :
                  <div className="flex items-center gap-2 text-12 text-fg-muted">≥
                    <Input className="w-24" type="number" step="any" min={0} max={1e12} placeholder={t("仅记录")}
                      aria-label={t(m.title) + " · " + t("告警阈值")} value={rules[m.key] ?? ""}
                      onChange={e => patch({ ...rules, [m.key]: e.target.value ? Number(e.target.value) : null })} />
                    <span className="w-9">{m.unit === "次/s" ? t("次/s") : m.unit}</span>
                  </div>)}
              </div>)}
            </div>
          </details>;
        })}
      </div>
      {invalid && <p role="alert" className="text-danger">{t("告警阈值无效")}</p>}
      <Checkbox checked={ai} disabled={!center.data.model && !ai} onChange={e => setAi(e.target.checked)}
        label={t("允许 AI 研判") + " · " + (center.data.model ? formatModelName(center.data.model) : t("请先设置默认 AI 模型"))} />
      <p className="text-12 text-fg-muted">{t("通知渠道")} · {channels.length || t("不通知")}</p>
      <ChannelPicker channels={center.data.channels ?? []} selected={channels} change={setChannels} />
      {preview && <div ref={previewRef}><DatabaseReadings metrics={metrics} history={[preview]} once /></div>}
      {error && !confirm && <p role="alert" className="break-all text-danger">{error}</p>}
      <div className="sticky bottom-0 flex justify-end gap-2 border-t border-fg/10 bg-surface-1 py-2">
        {!confirm && <DatabaseConnecting attempt={attempt} />}
        <Button variant="secondary" disabled={busy || invalid} onClick={() => void run(true)}>{busy ? t("处理中") : t("检查一次")}</Button>
        <Button variant="contrast" disabled={busy || invalid || (ai && !center.data.model) || channels.length !== routes.length}
          onClick={() => { setError(""); setConfirm(true); }}>{submit}</Button>
      </div>
    </fieldset>
    <ConfirmDialog open={confirm} title={submit} confirmLabel={submit} pending={busy} error={error || undefined}
      onCancel={() => { setConfirm(false); setError(""); }} onConfirm={() => void run(false)}
      description={<div className="space-y-2 break-all">
        <p>{target.name} · {target.engine} · {target.endpoint}</p>
        {attempt ? <DatabaseConnecting attempt={attempt} /> : !error && <p className="text-12 text-fg-muted">{t("确认后自动连接，网络异常时最多尝试 3 次。")}</p>}
        <p>{t("已选 {{n}} 项指标", { n: metrics.length })} · {t(policy)}</p>
        {"clientSessions" in rules && <p>{t("仅统计采样时可见的连接，最多保留前 8 个 IP，随最近 20 次采样保存在本机。")}</p>}
        <p>{ai ? t("允许 AI 研判") + " · " + formatModelName(center.data.model) : t("此来源未授权 AI")}</p>
        <p>{t("通知渠道")} · {routes.map(c => c.name).join(", ") || t("不通知")}</p>
      </div>} />
  </>;
}

