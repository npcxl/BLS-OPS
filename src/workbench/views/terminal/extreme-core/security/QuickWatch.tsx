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
import { label, type SecurityCenterState } from "./use-security";
import { ChannelPicker, NotificationPanel } from "./NotificationPanel";
import { InspectionResult } from "./WatchTasks";

export const dimensions: LogKind[] = ["access","waf","auth","service","lua"];
export const kindFor = (path: string): LogKind => /modsec/i.test(path) ? "waf" : /ip-events\.jsonl$/.test(path) ? "lua"
  : /auth\.log|secure$/.test(path) ? "auth" : /error\.log/.test(path) ? "service" : "access";
interface Choice { id: string; serverId: string; path: string; source: LogKind }
interface Outcome { error?: string; result?: ScanResult; saved?: string }
export function sourcesFor(serverId: string, paths: string[]): Choice[] {
  return [...new Set(paths)].map((path) => ({ id: JSON.stringify([serverId,path]), serverId, path, source: kindFor(path) }));
}
export function QuickWatch({ center, target, busy, setBusy }: {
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
  const sessionFor = (id: string) => connections[id]?.sessionId || (id === current && session)
    || Object.values(sessions).find((s) => s.serverId === id && s.status === "connected")?.sessionId || "";
  const sessionKey = JSON.stringify(ids.map((id) => [id, sessionFor(id)]));
  const connected = (id: string) => !!sessionFor(id);
  const name = (id:string) => servers.find((s) => s.id===id)?.name || id;
  const known = center.data.watches;
  const [probing, setProbing] = useState(false);
  useEffect(() => {
    let stale = false;
    const targets = (JSON.parse(sessionKey) as [string,string][]).filter(([,sid])=>sid);
    setProbing(true); setErrors({}); setFound({}); setConfirm(false);
    void Promise.all(targets.map(async ([id]) => {
      try {
        const preview=await securityApi.probe(id);
        if(!stale) setFound((prev) => ({...prev,[id]:sourcesFor(id,preview.paths)}));
      } catch(e) {
        if(!stale) setErrors((prev) => ({...prev,[id]:String(e)}));
      }
    })).finally(()=>{if(!stale)setProbing(false);});
    return () => {stale=true;};
  },[sessionKey,retry]);
  const rows = ids.flatMap((id) => found[id] ?? []);
  const existing = (row:Choice) => known.find((w) => w.serverId===row.serverId && w.path===row.path);
  const included = rows.filter((row)=>!excluded.includes(row.id));
  const pending = included.filter((row)=>!existing(row) && !results[row.id]?.saved);
  const routes = center.data.channels?.filter((ch)=>!!ch.enabled && channels.includes(ch.id)) ?? [];
  const execute = async (once:boolean) => {
    if(lock.current || probing || (!once && routes.length !== channels.length)) return;
    lock.current=true;setBusy(true);setConfirm(false);
    const list=once?included:pending;
    const saved:string[]=[];
    try {
      for(const [index,row] of list.entries()){
        setProgress((index+1)+"/"+list.length+" · "+name(row.serverId)+" · "+label(row.source));
        const input:WatchRequest={serverId:row.serverId,source:row.source,path:row.path,ai:!once && ai,
          threshold:20,channels:once?[]:channels,mail:once||!channels.length?0:level,createOnly:true};
        try {
          const outcome:Outcome=once?{result:await securityApi.inspect(input)}:{saved:(await securityApi.watch(input)).id};
          if(outcome.saved)saved.push(outcome.saved);
          setResults((prev)=>({...prev,[row.id]:{...outcome,saved:outcome.saved || prev[row.id]?.saved}}));
        }catch(e){
          setResults((prev)=>({...prev,[row.id]:{error:String(e)}}));
        }
      }
      if(saved.length){
        await center.refresh();
        if(saved.length===list.length){
          center.setServer(ids.length===1 ? target : "");
          center.saved(saved[0]);
          if(rows.length>1 || ids.length>1) center.select(null);
        }
      }
    }finally{lock.current=false;setBusy(false);setProgress("");}
  };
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
      <Button size="xs" disabled={busy||probing} onClick={()=>setRetry((v)=>v+1)}>{t("重新检测")}</Button>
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
      {errors[id] && <p className="break-all text-12 text-danger">{errors[id]}</p>}
      {found[id]?.map((row)=>{
        const prior=existing(row);
        const outcome=results[row.id];
        return <div className="mt-2 border-t border-fg/[0.06] pt-2" key={row.id}>
          <Checkbox disabled={busy} checked={!excluded.includes(row.id)}
            onChange={(e)=>setExcluded(e.target.checked?excluded.filter((v)=>v!==row.id):[...excluded,row.id])}
            label={label(row.source)+(prior?" · "+(prior.enabled?t("值守中"):t("已暂停")):"")} />
          <p className="ml-5 break-all text-11 text-fg-muted">{row.path}</p>
          {outcome?.error && <p role="alert" className="break-words text-12 text-danger">{outcome.error}</p>}
          {outcome?.saved && <p className="text-12 text-accent">{t("已添加")}</p>}
          {outcome?.result && <InspectionResult result={outcome.result} />}
        </div>;
      })}
      {found[id] && <p className="mt-2 break-words text-11 text-fg-muted">{t("未发现")} · {dimensions.filter((k)=>!found[id].some((r)=>r.source===k)).map(label).join("、")||"—"}</p>}
    </div>)}
    <p className="text-12 leading-5 text-fg-muted">{t("默认选中全部可读来源。已有订阅保留原设置。未发现的项目可通过单项配置补充。")}</p>
    <Checkbox label={t("允许 AI 研判")+" · "+(center.data.model || t("请先设置默认 AI 模型"))}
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
    {progress && <p role="status">{progress}</p>}
    <div className="flex flex-wrap justify-end gap-2">
      <Button variant="secondary" disabled={busy||probing||!included.length} onClick={()=>void execute(true)}>{t("立即巡检")} · {included.length}</Button>
      <Button variant="contrast" disabled={busy||probing||!pending.length||routes.length!==channels.length} onClick={()=>setConfirm(true)}>
        {t("开启值守")} · {pending.length}</Button>
    </div>
    {showSettings && <Modal open title={t("通知渠道")} width={600} onClose={()=>setSettings(false)}><NotificationPanel center={center}/></Modal>}
    <ConfirmDialog open={confirm} title={t("确认开启值守")} onConfirm={()=>void execute(false)} onCancel={()=>setConfirm(false)}
      description={<div className="space-y-2 break-words text-12">
        {ids.map((id)=><p key={id}>{name(id)} · {pending.filter((r)=>r.serverId===id).map((r)=>r.path).join("、")||"—"}</p>)}
        <p>{t("桌面在线值守")} · {t("首次从文件末尾开始，恢复后从上次位置继续。")}</p>
        <p>{ai?t("允许 AI 研判")+" · "+center.data.model:t("此来源未授权 AI")}</p>
        <p>{routes.length?routes.map((ch)=>ch.name).join("、")+" · P1–P"+level:t("未选择渠道，仅在应用内记录。")}</p>
      </div>} />
  </div>;
}
