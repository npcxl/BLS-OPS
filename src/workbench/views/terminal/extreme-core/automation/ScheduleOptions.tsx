import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AutomationSpec, Frequency } from "@/api/work-automation";
import { notifications, type NotifyChannel } from "@/api/security-center";
import { Checkbox, CONTROL_HEIGHT, CONTROL_TEXT, controlBase, Input } from "@/components/ui/input";
import { Field } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { nativeReady } from "@/platform/macos/bridge";
import { useCalendarDateInput } from "@/platform/macos/inputs";
import { ChannelPicker } from "../security/NotificationPanel";
import { useExtremeStore } from "@/stores/extreme-store";
import { frequencyNames, frequencyOf, upcoming } from "./schedule";
import { scheduleTime } from "./AutomationStatus";

function day(time: number) {
  const d = new Date(time);
  return time ? new Date(+d-d.getTimezoneOffset()*60000).toISOString().slice(0,10) : "";
}
export function ScheduleOptions({spec, patch, time, creating}:{
  spec: AutomationSpec; patch: (v:Partial<AutomationSpec>)=>void; time:number; creating:boolean;
}) {
  const {t,i18n}=useTranslation();
  const openCalendarDate=useCalendarDateInput();
  const [channels,setChannels]=useState<NotifyChannel[]>([]);
  const [error,setError]=useState("");
  const frequency=frequencyOf(spec.schedule);
  const rule={ minutes:spec.schedule?.minutes??60, until:spec.schedule?.until??0, frequency };
  const notify=spec.notify || "off";
  const workspaces=useExtremeStore(s=>s.workspaces);
  const additional=spec.additional??[];
  const choices=workspaces.filter((w,i,all)=>w.serverId && w.serverId!==spec.serverId && all.findIndex((v)=>v.serverId===w.serverId)===i);
  useEffect(()=>{
    if (notify==="off") return;
    let active=true;
    void notifications.list().then((data)=>{if(active) setChannels(data.channels);}).catch((cause)=>{if(active)setError(String(cause));});
    return ()=>{active=false;};
  },[notify]);
  const dates=upcoming(time,rule);
  return <>
    {spec.kind==="check" && <>
      {creating && spec.serverId && !!choices.length && <details className="rounded-lg bg-fg/[0.04] p-2.5 text-12">
        <summary className="cursor-pointer">{t("同时巡检其他服务器")} · {1+additional.length}</summary>
        <div className="mt-2 flex flex-col gap-2">
          {choices.map((w)=><Checkbox key={w.id} checked={additional.some((a)=>a.serverId===w.serverId)}
            label={[w.server,w.host,w.title].filter(Boolean).join(" · ")}
            onChange={(e)=>patch({ additional:e.target.checked?[...additional,{serverId:w.serverId!,workspaceId:w.id}]:
              additional.filter((a)=>a.serverId!==w.serverId) })} />)}
          <p className="text-fg-muted">{t("各服务器独立排期和记录结果，绑定所列对话。")}</p>
        </div>
      </details>}
      <div className="grid grid-cols-2 gap-3 max-[540px]:grid-cols-1">
        <Field label={t("重复方式")}>
          <Select value={frequency} ariaLabel={t("重复方式")} options={Object.entries(frequencyNames).map(([value,name])=>({value,label:t(name)}))}
            onChange={(value)=>patch({schedule:{...rule,frequency:value as Frequency,until:value==="once"?0:rule.until}})} />
        </Field>
        {frequency!=="once" && <Field label={t("截止日期（可选）")}>
          {nativeReady() ? (
            <button
              type="button"
              className={`${controlBase} ${CONTROL_HEIGHT.md} ${CONTROL_TEXT.md} flex w-full cursor-pointer items-center justify-between px-2.5 text-left tabular-nums`}
              onClick={(e)=>{
                const minDay = time ? new Date(time) : null;
                const minMs = minDay ? new Date(minDay.getFullYear(), minDay.getMonth(), minDay.getDate()).getTime() : undefined;
                openCalendarDate(e.currentTarget, {
                  title: t("截止日期（可选）"),
                  hint: "",
                  locale: i18n.language,
                  value: rule.until || minMs || Date.now(),
                  min: minMs,
                  confirm: t("确定"),
                  cancel: t("取消"),
                  clear: rule.until ? t("清空") : undefined,
                }, (selected)=>{
                  if (!selected) {
                    patch({schedule:{...rule,until:0}});
                    return;
                  }
                  const picked = new Date(selected);
                  patch({schedule:{...rule,until:new Date(picked.getFullYear(),picked.getMonth(),picked.getDate(),23,59,59,999).getTime()}});
                });
              }}
            >
              <span className={rule.until ? "text-fg" : "text-fg-subtle"}>{day(rule.until) || "—"}</span>
            </button>
          ) : (
            <Input type="date" min={day(time)} value={day(rule.until)}
              onChange={(e)=>patch({schedule:{...rule,until:e.target.value?new Date(e.target.value+"T23:59:59.999").getTime():0}})} />
          )}
        </Field>}
        {frequency==="interval" && <Field label={t("间隔分钟数（5 至 10080）")}>
          <Input type="number" min={5} max={10080} value={rule.minutes||""} onChange={(e)=>patch({schedule:{...rule,minutes:Number(e.target.value)}})} />
        </Field>}
      </div>
      {frequency!=="once" && <div className="rounded-lg bg-fg/[0.035] p-3 text-12 leading-5">
        <p>{t("接下来执行")} · {Intl.DateTimeFormat().resolvedOptions().timeZone}</p>
        {frequency==="weekdays" && time>0 && [0,6].includes(new Date(time).getDay()) ?
          <p className="text-danger">{t("首次执行时间应为周一至周五")}</p> :
          dates.map((d)=><p key={d} className="tabular-nums text-fg-muted">{scheduleTime(d,i18n.language)}</p>)}
        {!time && <span>{t("请确认首次执行时间")}</span>}
        <p>{t("错过执行窗口会跳至下个周期，不集中补跑。")}</p>
      </div>}
    </>}
    <Field label={t("结果通知")}>
      <Select ariaLabel={t("结果通知")} value={notify}
        options={[{value:"off",label:t("不通知")},{value:"errors",label:t("仅异常或错过")},{value:"all",label:t("每次执行结果")}]}
        onChange={(value)=>patch({ notify:value as AutomationSpec["notify"], channels:value==="off"?[]:spec.channels })} />
    </Field>
    {notify!=="off" && <>
      <ChannelPicker channels={channels} selected={spec.channels??[]} change={(ids)=>patch({channels:ids})} />
      {error && <p className="text-12 text-danger">{error}</p>}
    </>}
  </>;
}
