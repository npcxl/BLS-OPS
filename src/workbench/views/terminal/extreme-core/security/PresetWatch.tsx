import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type LogPaths, type ScanResult, type Watch, type WatchRequest } from "@/api/security-center";
import { Check, ChevronRight, X } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { LogAccessButton } from "./LogAccessButton";
import { kindFor } from "./QuickWatch";
import { InspectionResult } from "./WatchTasks";
import { SecurityIcon } from "./SecurityIcon";
import { describeTarget, isService, presets, serviceKinds, threats, WatchTargetField } from "./WatchTargets";
import { currentSession, label, useWatchSession } from "./use-security";

type Preset = keyof typeof presets;
interface Outcome { result?: ScanResult; error?: string; saveError?: string }
export function useWatchTargets(monitored: Watch[], form: WatchRequest, server?: string) {
  const sid = useWatchSession(form.serverId);
  const { t } = useTranslation();
  const [selected, select] = useState<Preset[]>([]);
  const [paths, setPaths] = useState<Partial<Record<Preset, string>>>({});
  const [created, setCreated] = useState<Record<string, string>>({});
  const [outcomes, setOutcomes] = useState<Partial<Record<Preset, Outcome>>>({});
  const [progress, setProgress] = useState("");
  const probeServer = selected.some(source => !isService(source)) ? server : undefined;
  const [probe, setProbe] = useState<{ session: string; info: LogPaths }>();
  const info = probe?.session === sid ? probe.info : undefined;
  const [probeError, setProbeError] = useState("");
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    setProbe(undefined);
    setOutcomes({});
    setProbeError("");
    if (!probeServer) return;
    let current = true;
    void securityApi.logPaths(probeServer).then(result => {
      if (!current || currentSession(probeServer) !== sid) return;
      if (!result?.issues || !Array.isArray(result.paths) || (result.sessionId && result.sessionId !== sid))
        throw new Error(t("请核对服务器连接和监控设置"));
      setProbe({ session: sid, info: result });
    }).catch(cause => {
      if (current) setProbeError(cause instanceof Error ? cause.message : String(cause));
    });
    return () => { current = false; };
  }, [probeServer, retry, sid, t]);
  const recheck = () => setRetry(v => v + 1);
  const rows = selected.map(source => {
    const path = paths[source] ?? presets[source].path;
    const prior = monitored.find(w => w.path === path)?.id ?? created[path];
    const input: WatchRequest = { ...form, source, path, threshold: isService(source) ? 2 : form.threshold, createOnly: true };
    return { source, path, input, prior, outcome: outcomes[source] };
  });
  const pending = rows.filter(row => !row.prior);
  const duplicate = new Set(rows.map(r => r.path)).size < rows.length;
  const missing = !rows.length || rows.some(({source, path}) =>
    !(isService(source) ? path.slice(source.length + 1) : path).trim());
  function change(source: Preset, path: string) {
    setPaths(prev => ({ ...prev, [source]: path }));
    setOutcomes(prev => ({ ...prev, [source]: undefined }));
  }
  async function execute(once: boolean) {
    const list = once ? rows : pending;
    const saved: string[] = [];
    try {
      for (const [index, {source, input}] of list.entries()) {
        setProgress((index + 1) + "/" + list.length + " · " + label(source));
        let outcome: Outcome = {};
        try {
          if (!sid || currentSession(input.serverId) !== sid) throw new Error(t("请核对服务器连接和监控设置"));
          if (once) {
            outcome.result = await securityApi.inspect({ ...input, mail: 0, ai: false, channels: [] });
          } else {
            const { id } = await securityApi.watch(input);
            saved.push(id);
            setCreated(prev => ({ ...prev, [input.path]: id }));
          }
        } catch (cause) {
          const message = cause instanceof Error ? cause.message : String(cause);
          outcome = once ? { error: message } : { ...outcomes[source], saveError: message };
        }
        if (currentSession(input.serverId) === sid)
          setOutcomes(prev => ({ ...prev, [source]: outcome }));
      }
      return saved;
    } finally {
      setProgress("");
    }
  }
  const blocked = pending.filter(({ source, path, outcome }) => {
    if (isService(source)) return false;
    if (outcome?.error) return true;
    const result = outcome?.result;
    if (result) return !!result.gap || !!result.invalid || result.checked === 0;
    return !info?.paths.includes(path) || !!info.issues[path];
  });
  const probing = !!probeServer && !info && !probeError;
  return { rows, selected, select, change, pending, duplicate, missing, execute, progress,
    probeServer, info, probeError, recheck, blocked, probing };
}

const pathIssues = {
  missing: "该日志路径不存在。请核对服务器上的实际文件路径。",
  denied: "当前 SSH 账号无权读取该日志或访问上级目录。请核对文件和目录权限。",
  not_file: "该路径不是普通文件，请选择具体的日志文件。",
  unsafe: "该路径包含符号链接，请填写允许目录内的真实文件路径。",
  unavailable: "暂时无法检查此路径，请稍后重试。",
} as const;

function LogPathHint({ info, source, path, change, failed }: {
  info: LogPaths; source: Preset; path: string; change: (next: string) => void; failed: boolean;
}) {
  const { t } = useTranslation();
  const issue = info.issues[path];
  const alternatives = info.paths.filter(candidate => candidate !== path && kindFor(candidate) === source);
  if (!failed && !issue && info.paths.includes(path)) {
    return <p className="text-12 text-success">{t("当前 SSH 账号可读取此日志")}</p>;
  }
  if (!issue && !alternatives.length && !failed) return <p className="text-warning">{t("尚未验证该目标，请检查一次。")}</p>;
  return <div className="space-y-1 text-12 leading-5">
    {!failed && issue && <p className="text-warning">{t(pathIssues[issue])}</p>}
    {source === "waf" && !alternatives.length && issue === "missing" &&
      <p className="text-fg-muted">{t("可先创建日志文件。请确认 ModSecurity 的 SecAuditLog 指向该文件，容器部署请使用宿主机挂载路径。")}</p>}
    {alternatives.map(candidate =>
      <Button key={candidate} size="xs" variant="secondary" className="mr-1 h-auto max-w-full break-all py-1 text-left"
        onClick={() => change(candidate)}>{t("使用可读路径")} · {candidate}</Button>)}
  </div>;
}

export function WatchTargets({ batch, service, view, setBusy, onOther }: {
  onOther: () => void;
  setBusy: (busy: boolean) => void;
  batch: ReturnType<typeof useWatchTargets>; service: boolean; view: (id: string) => void;
}) {
  const { t } = useTranslation();
  const { selected, select, rows, change } = batch;
  const { probeServer, info, probeError, recheck } = batch;
  const group: readonly Preset[] = service ? serviceKinds : threats;
  const current = rows.filter(row => group.includes(row.source));
  const other = rows.filter(row => !group.includes(row.source));
  const otherNeedsReview = other.some(row => batch.blocked.includes(row) || row.outcome?.error || row.outcome?.saveError ||
    !(isService(row.source) ? row.path.split(":")[1] : row.path)?.trim());
  const all = group.every(kind => selected.includes(kind));
  const clearGroup = () => select(selected.filter(kind => !group.includes(kind)));
  const remove = (kind: Preset) => select(selected.filter(k => k !== kind));
  return <>
    <div className="flex flex-wrap items-center gap-2 text-12">
      <span className="mr-auto text-fg-muted tabular-nums" aria-live="polite">
        {t("本类已选 {{n}} / {{total}}", { n: current.length, total: group.length })}
        {" · "}{t("两类合计 {{n}} 项", { n: rows.length })}
      </span>
      {probeServer && <Button size="xs" disabled={!info && !probeError} onClick={recheck}>
        {info || probeError ? t("重新检测") : t("正在识别日志来源")}
      </Button>}
      {!!current.length && !all && <Button size="xs" onClick={clearGroup}>{t("清空本类")}</Button>}
      <Button size="xs" variant="secondary" onClick={() => all ? clearGroup()
        : select([...selected, ...group.filter(k => !selected.includes(k))])}>
        {all ? t("取消本类全选") : t("全选本类")}
      </Button>
    </div>
    <div className="grid grid-cols-3 gap-2 max-[520px]:grid-cols-2" role="group"
      aria-label={service ? t("服务状态") : t("网络与入侵")}>
      {group.map(kind => {
        const checked = selected.includes(kind);
        return <button type="button" key={kind} role="checkbox" aria-checked={checked}
          title={t(presets[kind].description)}
          className="flex min-h-11 min-w-0 cursor-pointer items-center gap-1.5 rounded-[10px] border border-fg/10 px-2 py-1.5 text-left text-12 text-fg-muted transition-colors hover:bg-fg/[0.04] aria-checked:border-fg/40 aria-checked:bg-fg/[0.045] aria-checked:text-fg"
          onClick={() => checked ? remove(kind) : select([...selected, kind])}>
          <SecurityIcon kind={kind} small /><span className="min-w-0 flex-1 break-words font-medium">{t(presets[kind].title)}</span>
          <span aria-hidden="true" className={"flex size-3.5 shrink-0 items-center justify-center rounded-[4px] border " +
            (checked ? "border-fg bg-fg text-surface-1" : "border-fg/30")}>{checked && <Check size={12} />}</span>
        </button>;
      })}
    </div>
    {!current.length && <p className="text-12 leading-5 text-fg-muted">{t(service
      ? "勾选要检查的服务，再为每项设置目标。"
      : "勾选日志来源，检测疑似 DoS、异常登录等风险。")}</p>}
    {probeError && <p role="alert" className="break-words text-12 text-warning">{probeError}</p>}
    {!!batch.blocked.length && batch.blocked.length < batch.pending.length &&
      <Button className="self-start" variant="secondary" size="xs"
        onClick={() => select(selected.filter(k => !batch.blocked.some(row => row.source === k)))}>
        {t("取消勾选不可用项")} · {batch.blocked.length}
      </Button>}
    {!!other.length && <button type="button" onClick={onOther}
      className="flex w-full cursor-pointer items-center gap-2 rounded-lg bg-fg/[0.035] px-3 py-2 text-left text-12 text-fg-muted hover:bg-fg/[0.07]">
      <span className="font-medium text-fg">{t(service ? "网络与入侵" : "服务状态")}</span>
      <span className="mr-auto">{t("已选 {{n}} 个", { n: other.length })}</span>
      {otherNeedsReview && <span className="text-warning">{t("需检查")}</span>}
      <span>{t("查看已选")}</span><ChevronRight size={13} />
    </button>}
    {current.map(({source, path, prior, outcome}) =>
      <div key={source} className="flex min-w-0 flex-col gap-1.5 border-t border-fg/[0.08] pt-2">
        <div className="flex items-start gap-1">
          <details className="min-w-0 flex-1" open={rows.length === 1 || !!outcome?.error}>
            <summary className="cursor-pointer text-12 leading-6">
              <span className="ml-1 inline-flex max-w-[90%] items-center gap-2 align-middle">
                <SecurityIcon kind={source} small /><span className="shrink-0 font-medium">{t(presets[source].title)}</span>
                <span className="truncate text-fg-muted" title={path}>{describeTarget(source, path).trim() || t("请填写目标")}</span>
              </span>
            </summary>
            <div className="mt-2 space-y-1.5">
              <WatchTargetField source={source} path={path} locked={false} onChange={next => change(source, next)} />
            </div>
          </details>
          {current.length > 1 && !outcome?.error && info?.paths.includes(path) && !info.issues[path] &&
            <span title={t("当前 SSH 账号可读取此日志")} className="inline-flex items-center gap-1 text-11 leading-6 text-success">
              <Check size={12}/>{t("可读")}
            </span>}
          {prior && <Button size="xs" variant="secondary" onClick={() => view(prior)}>{t("该目标已在值守，查看任务")}</Button>}
          <Button size="xs" aria-label={t("取消选择 {{name}}", { name: t(presets[source].title) })} onClick={() => remove(source)}><X size={14}/></Button>
        </div>
        {outcome?.saveError && <p role="alert" className="break-words text-12 text-danger">{outcome.saveError}</p>}
        {outcome?.error && <p role="alert" className="break-words text-12 text-danger">{outcome.error}</p>}
        {info && !outcome?.result && !isService(source) && (current.length < 2 || !info.paths.includes(path) || !!outcome?.error) && <LogPathHint info={info} source={source} path={path}
          change={next => change(source, next)} failed={!!outcome?.error} />}
        {probeServer && info && (info.issues[path] === "denied" || (source === "waf" && info.issues[path] === "missing")) &&
          <div><LogAccessButton key={path + info.sessionId} source={source} path={path} server={probeServer} setBusy={setBusy}
            missing={info.issues[path] === "missing"} onDone={() => { change(source, path); recheck(); }} /></div>}
        {outcome?.result && <InspectionResult result={outcome.result} />}
      </div>)}
    {batch.duplicate && <p role="alert" className="text-12 text-danger">{t("同一路径只能创建一条值守，请修改重复项。")}</p>}
  </>;
}
