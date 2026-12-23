import { nativeReady } from "@/platform/macos/bridge";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type LogKind, type ScanResult, type WatchRequest } from "@/api/security-center";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Modal } from "@/components/ui/modal";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import { enterExtremeForServer } from "../enter-extreme";
import { currentSession, label, watchState, watchStates, type SecurityCenterState } from "./use-security";
import { ChannelPicker, NotificationPanel } from "./NotificationPanel";
import { SecurityIcon } from "./SecurityIcon";
import { formatModelName } from "@/workbench/model-display";
import { InspectionResult } from "./WatchTasks";

export const dimensions: LogKind[] = ["access","waf","auth","service","lua","firewall","audit"];
export const kindFor = (path: string): LogKind => /modsec/i.test(path) ? "waf" : /ip-events\.jsonl$/.test(path) ? "lua"
  : /(?:ufw|kern)\.log$/.test(path) ? "firewall" : /audit\.log$/.test(path) ? "audit"
  : /auth\.log|secure$/.test(path) ? "auth" : /error\.log/.test(path) ? "service" : "access";
interface Choice { id: string; serverId: string; path: string; source: LogKind }
interface Outcome { error?: string; result?: ScanResult; session: string }
interface Receipt { row: Choice; status: "已存在" | "已跳过" | "已添加" | "失败"; saved?: string; error?: string }
export function sourcesFor(serverId: string, paths: string[]): Choice[] {
  return [...new Set(paths)].map((path) => ({ id: JSON.stringify([serverId,path]), serverId, path, source: kindFor(path) }));
}
export function QuickWatch({ center, target, busy, setBusy, report }: {
  report: (key: "quick", count: number) => void;
  center: SecurityCenterState; target: string; busy: boolean; setBusy: (value:boolean) => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  const connections = useExtremeStore((s) => s.connections);
  const current = useExtremeStore((s) => s.serverId);
  const session = useExtremeStore((s) => s.sessionId);
  const sessions = useSessionStore((s) => s.sessions);
  const [extra, setExtra] = useState<string[]>([]);
  const [found, setFound] = useState<Record<string,Choice[]>>({});
  const [errors, setErrors] = useState<Record<string,string>>({});
  const [excluded, setExcluded] = useState<string[]>([]);
  const [results, setResults] = useState<Record<string,Outcome>>({});
  const [ai, setAi] = useState(false);
  const [channels, setChannels] = useState<string[]>([]);
  const [level, setLevel] = useState(2);
  const [confirm, setConfirm] = useState(false);
  const [showSettings,setSettings] = useState(false);
  const [progress, setProgress] = useState("");
  const [retry,setRetry] = useState(0);
  const lock = useRef(false);
  const ids = useMemo(() => [target, ...extra], [target,extra]);
  const sessionFor = (id: string) => (id === current && session) || connections[id]?.sessionId
    || Object.values(sessions).find((s) => s.serverId === id && s.status === "connected")?.sessionId || "";
  const sessionKey = JSON.stringify(ids.map((id) => [id, sessionFor(id)]));
  const connected = (id: string) => !!sessionFor(id);
  const name = (id:string) => servers.find((s) => s.id===id)?.name || id;
  const known = center.data.watches;
  const [probing, setProbing] = useState(false);
  const [readFailed, setReadFailed] = useState(false);
  const [receipts, setReceipts] = useState<Record<string, Receipt>>({});
  const cache = useRef(new Map<string, { sid: string; rows: Choice[] }>());
  useEffect(() => {
    let stale = false;
    const targets = JSON.parse(sessionKey) as [string,string][];
    setProbing(true);
    setErrors({});
    setConfirm(false);
    for (const [id, item] of cache.current) {
      if (!targets.some(([key, sid]) => id === key && sid === item.sid)) cache.current.delete(id);
    }
    setFound(Object.fromEntries([...cache.current].map(([id, item]) => [id, item.rows])));
    void Promise.all(targets.map(async ([id, sid]) => {
      if (!sid || cache.current.has(id)) return;
      try {
        const preview = await securityApi.probe(id);
        if (stale || currentSession(id) !== sid) return;
        if (preview.sessionId !== sid) throw new Error(t("请核对服务器连接和监控设置"));
        const rows = sourcesFor(id, preview.paths);
        if (!rows.length) throw new Error(t("未发现"));
        cache.current.set(id, { sid, rows });
        setFound(prev => ({ ...prev, [id]: rows }));
      } catch (e) {
        if (!stale) setErrors(prev => ({ ...prev, [id]: String(e) }));
      }
    })).finally(() => { if (!stale) setProbing(false); });
    return () => { stale = true; };
  }, [sessionKey, retry, t]);
  const rows = ids.flatMap(id => found[id] ?? []);
  const incomplete = ids.some(id => !connected(id) || !!errors[id] || !found[id]?.length);
  const status = (id: string) => !connected(id) ? t("SSH 未连接") : errors[id] || "";
  const readBack = async () => {
    const ok = await center.refresh();
    setReadFailed(!ok);
    return ok;
  };
  const existing = (row:Choice) => known.find((w) => w.serverId===row.serverId && w.path===row.path);
  const included = rows.filter((row)=>!excluded.includes(row.id));
  useEffect(() => {
    if (!probing) report("quick", included.length);
  }, [included.length, probing, report]);
  const pending = included.filter((row)=>!existing(row) && !receipts[row.id]?.saved);
  const routes = center.data.channels?.filter((ch)=>!!ch.enabled && channels.includes(ch.id)) ?? [];
  const execute = async (once: boolean) => {
    if (lock.current || probing || (!once && (readFailed || routes.length !== channels.length))) return;
    lock.current = true;
    setBusy(true);
    setConfirm(false);
    const list = once ? included : pending;
    if (!once) {
      // Keep the submitted paths even when subsequent discovery drops an offline host.
      setReceipts(previous => {
        const next = { ...previous };
        for (const row of rows) {
          if (next[row.id]?.saved) continue;
          if (excluded.includes(row.id)) next[row.id] = { row, status: "已跳过" };
          else if (existing(row)) next[row.id] = { row, status: "已存在" };
        }
        return next;
      });
    }
    const saved: string[] = [];
    try {
      for (const [index, row] of list.entries()) {
        setProgress((index + 1) + "/" + list.length + " · " + name(row.serverId) + " · " + label(row.source));
        const input: WatchRequest = { serverId: row.serverId, source: row.source, path: row.path, ai: !once && ai,
          threshold: 20, channels: once ? [] : channels, mail: once || !channels.length ? 0 : level, createOnly: true };
        const sid = sessionFor(row.serverId);
        try {
          if (!sid || currentSession(row.serverId) !== sid || cache.current.get(row.serverId)?.sid !== sid)
            throw new Error(t("请核对服务器连接和监控设置"));
          if (once) {
            const result = await securityApi.inspect(input);
            if (currentSession(row.serverId) === sid)
              setResults(prev => ({ ...prev, [row.id]: { session: sid, result } }));
          } else {
            const { id } = await securityApi.watch(input);
            saved.push(id);
            setReceipts(prev => ({ ...prev, [row.id]: { row, saved: id, status: "已添加" } }));
          }
        } catch (cause) {
          const error = String(cause);
          if (once) setResults(prev => ({ ...prev, [row.id]: { error, session: sid } }));
          else setReceipts(prev => ({ ...prev, [row.id]: { row, error, status: "失败" } }));
        }
      }
      if (saved.length && await readBack() && saved.length === list.length && !incomplete &&
          ids.length === 1 && rows.length === 1 && sessionFor(target) === currentSession(target)) {
        center.setServer(target);
        center.saved(saved[0]);
      }
    } finally {
      lock.current = false;
      setBusy(false);
      setProgress("");
    }
  };
  const receiptLine = (receipt: Receipt) =>
    <p key={receipt.row.id} role={receipt.error ? "alert" : "status"}
      className={"break-all text-12 " + (receipt.error ? "text-danger" : "text-fg-muted")}>
      {receipt.row.path} · {t(receipt.status)} {receipt.error}
    </p>;
  const savedItem = rows.map(row => receipts[row.id]?.saved).find(Boolean);
  return <div className="flex min-w-0 flex-col gap-3">
    {servers.length>1 && !center.request && <details>
      <summary className="cursor-pointer text-12 text-fg-muted">{t("同时值守其他服务器")} · {extra.length}</summary>
      <div className="mt-2 flex flex-wrap gap-3">
        {servers.filter((s)=>s.id!==target).map((s)=><Checkbox key={s.id} disabled={busy} checked={extra.includes(s.id)}
          onChange={(e)=>setExtra(e.target.checked?[...extra,s.id]:extra.filter((id)=>id!==s.id))} label={s.name+" · "+s.host} />)}
      </div>
    </details>}
    <div className="flex flex-wrap items-center gap-2">
      <h3 className="mr-auto font-medium">{probing?t("正在识别日志来源"):t("已选择")+" "+included.length+" / "+rows.length}</h3>
      <Button size="xs" disabled={busy||probing} onClick={() => {
        if (!incomplete) cache.current.clear();
        setRetry(v => v + 1);
      }}>{t("重新检测")}</Button>
      <Button size="xs" variant="secondary" disabled={busy||!rows.length}
        onClick={()=>setExcluded(included.length===rows.length?rows.map((r)=>r.id):[])}>{included.length===rows.length?t("取消全选"):t("全选")}</Button>
    </div>
    {ids.map((id)=><div key={id} className="rounded-xl border border-fg/10 px-3 py-2">
      <div className="flex items-center gap-2">
        <b className="mr-auto truncate text-13">{name(id)}</b>
        {!connected(id) && <Button size="xs" variant="secondary" disabled={busy} onClick={()=> {
          const host=servers.find((s)=>s.id===id);
          if(host) void enterExtremeForServer(host).catch((e)=>setErrors((prev)=>({...prev,[id]:String(e)})));
        }}>{t("连接服务器")}</Button>}
      </div>
      {status(id) && <p role="alert" className="break-all text-12 text-danger">{status(id)}</p>}
      {Object.values(receipts).filter(({ row }) => row.serverId === id &&
        !found[id]?.some(item => item.id === row.id)).map(receiptLine)}
      {found[id]?.map((row)=>{
        const prior=existing(row);
        const outcome = results[row.id]?.session === sessionFor(id) ? results[row.id] : undefined;
        const title = label(row.source)+(prior?" · "+t(watchStates[watchState(prior)]):"");
        const toggle = (checked: boolean) => setExcluded(checked ? excluded.filter(v=>v!==row.id) : [...excluded,row.id]);
        const wide = nativeReady();
        return <div className={wide ? undefined : "mt-2 border-t border-fg/[0.06] pt-2"} key={row.id}>
          {wide ? <label className="watch-source">
            <Checkbox disabled={busy} checked={!excluded.includes(row.id)} aria-label={title}
              onChange={e=>toggle(e.target.checked)} />
            <SecurityIcon small kind={row.source} />
            <span className="min-w-0">
              <span className="block">{title}</span>
              {!receipts[row.id] && <span className="block text-12 text-fg-muted">{row.path}</span>}
            </span>
          </label> : <div className="flex items-center gap-2"><SecurityIcon small kind={row.source} />
            <Checkbox disabled={busy} checked={!excluded.includes(row.id)}
              onChange={e=>toggle(e.target.checked)} label={title} /></div>}
          {receipts[row.id] ? receiptLine(receipts[row.id]) :
            !wide && <p className="ml-5 break-all text-11 text-fg-muted">{row.path}</p>}
          {outcome?.error && <p role="alert" className="break-words text-12 text-danger">{outcome.error}</p>}
          {outcome?.result && <InspectionResult result={outcome.result} />}
        </div>;
      })}
      {found[id] && <p className="mt-2 break-words text-11 text-fg-muted">{t("未发现")} · {dimensions.filter((k)=>!found[id].some((r)=>r.source===k)).map(label).join("、")||"—"}</p>}
    </div>)}
    <p className="text-12 leading-5 text-fg-muted">{t("默认选中全部可读来源。已有订阅保留原设置。未发现的项目可通过单项配置补充。")}</p>
    <Checkbox label={t("允许 AI 研判")+" · "+(center.data.model ? formatModelName(center.data.model) : t("请先设置默认 AI 模型"))}
      checked={ai} disabled={busy||!center.data.model} onChange={(e)=>setAi(e.target.checked)} />
    <div className="flex flex-wrap items-center gap-2">
      <b className="mr-auto font-medium">{t("通知渠道")}</b>
      <Button size="xs" disabled={busy} onClick={()=>setSettings(true)}>{t("管理渠道")}</Button>
      <Select className="!w-[140px]" size="sm" ariaLabel={t("优先级")} disabled={busy} value={String(level)}
        options={[t("仅 P1 紧急"),t("P1 和 P2"),t("所有级别")].map((v,i)=>({label:v,value:String(i+1)}))}
        onChange={(v)=>setLevel(Number(v))} />
    </div>
    <ChannelPicker channels={center.data.channels??[]} selected={channels} change={setChannels} />
    {!channels.length && <p className="text-12 text-fg-muted">{t("未选择渠道，仅在应用内记录。")}</p>}
    {readFailed && <div role="alert">{t("已保存，列表刷新失败。")}
      <Button disabled={busy} onClick={() => void readBack()}>{t("重试读取")}</Button></div>}
    {progress && <p role="status">{progress}</p>}
    <div className="watch-actions flex flex-wrap justify-end gap-2">
      <Button variant="secondary" disabled={busy||probing||!included.length} onClick={()=>void execute(true)}>{t("立即巡检")} · {included.length}</Button>
      {savedItem && !incomplete && !pending.length && !readFailed && <Button disabled={busy || probing} onClick={() => {
        center.setServer(ids.length === 1 ? target : "");
        center.saved(savedItem);
        if (rows.length > 1 || ids.length > 1) center.select(null);
      }}>{t("完成")}</Button>}
      <Button variant="contrast" disabled={busy||readFailed||probing||!pending.length||routes.length!==channels.length} onClick={()=>setConfirm(true)}>
        {t("开启值守")} · {pending.length}</Button>
    </div>
    {showSettings && <Modal open title={t("通知渠道")} width={600} onClose={()=>setSettings(false)}><NotificationPanel center={center}/></Modal>}
    <ConfirmDialog open={confirm} title={t("确认开启值守")} onConfirm={()=>void execute(false)} onCancel={()=>setConfirm(false)}
      summaryRows={confirm ? [
        ...ids.map(id => {
          const paths = pending.filter(r => r.serverId === id).map(r => r.path);
          const state = status(id);
          return { label: name(id), value: state || paths.join("\n") || t("已跳过"), path: !state && !!paths.length };
        }),
        { label: t("桌面在线值守"), value: t("首次从文件末尾开始，恢复后从上次位置继续。") },
        { label: t("AI 研判"), value: ai ? center.data.model || "—" : t("此来源未授权 AI") },
        { label: t("通知渠道"), value: routes.length ? routes.map(ch => ch.name).join("、") + " · P1–P" + level : t("未选择渠道，仅在应用内记录。") },
      ] : undefined}
      description={<div className="space-y-2 break-words text-12">
        {ids.map((id)=><p key={id}>{name(id)} · {status(id) || pending.filter(r=>r.serverId===id).map(r=>r.path).join("、") || t("已跳过")}</p>)}
        <p>{t("桌面在线值守")} · {t("首次从文件末尾开始，恢复后从上次位置继续。")}</p>
        <p>{ai?t("允许 AI 研判")+" · "+center.data.model:t("此来源未授权 AI")}</p>
        <p>{routes.length?routes.map((ch)=>ch.name).join("、")+" · P1–P"+level:t("未选择渠道，仅在应用内记录。")}</p>
      </div>} />
  </div>;
}
