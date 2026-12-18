import { useTranslation } from "react-i18next";
import type { Automation } from "@/api/work-automation";
import { Clock, Copy, ExternalLink, MessageSquare, Pause, Pencil, Rocket, Server, ShieldCheck, Trash2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { useExtremeStore } from "@/stores/extreme-store";
import { AutomationStatus, isHistory, scheduleTime, ScheduleCountdown } from "./AutomationStatus";
import { AutomationTimePicker } from "./AutomationTimePicker";
import { frequencyOf, frequencyNames } from "./schedule";
import type { AutomationController } from "./use-automations";

interface DetailProps {
  job: Automation;
  now: number;
  pending: boolean;
  edit: AutomationController["edit"];
  onChat: (id: string) => void;
  onPause: () => void;
  onDelete: () => void;
}

export function AutomationDetail({ job, now, pending, edit, onChat, onPause, onDelete }: DetailProps) {
  const { t, i18n } = useTranslation();
  const { spec, dueAt, status, result } = job;
  const workspace = useExtremeStore((s) => s.workspaces.find((w) =>
    w.id === spec.workspaceId && w.serverId === spec.serverId));
  const deploy = spec.kind === "deploy";
  const history = isHistory(job);
  const scheduled = status === "scheduled";
  const editable = !history && status !== "running";
  const openEditor = () => edit(history ? { spec, dueAt: 0 } : { original: job, spec, dueAt });
  const time = dueAt ? scheduleTime(dueAt, i18n.language) : t("待设置时间");
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  return (
    <div className="min-w-0 pb-10">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <h1 className="min-w-0 flex-1 basis-56 break-words text-[23px] font-semibold leading-[1.4] tracking-tight">
          {spec.title || t("未命名任务")}
        </h1>
        {status !== "running" && <div className="flex items-center gap-1">
          <Tooltip label={t("删除自动化任务")}>
            <Button className="w-[30px] p-0 hover:bg-danger/10 hover:text-danger" aria-label={t("删除自动化任务")}
              disabled={pending} onClick={onDelete}><Trash2 size={15} /></Button>
          </Tooltip>
          {scheduled && <Button disabled={pending} onClick={onPause}>
            <Pause size={14} />{pending ? t("处理中") : t("暂停")}
          </Button>}
          <Button variant={scheduled ? "secondary" : "contrast"} disabled={pending} onClick={openEditor}>
            {scheduled ? <Pencil size={14} /> : <Clock size={14} />}
            {status === "draft" ? t("确认计划") : scheduled ? t("编辑") : t("重新安排")}
          </Button>
        </div>}
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-13 text-fg-muted">
        <span role="status"><AutomationStatus job={job} now={now} /></span>
        <span className="inline-flex items-center gap-1.5">
          {deploy ? <Rocket size={15} /> : <ShieldCheck size={15} />}
          {deploy ? t("静态站点发布") : t("只读巡检")}
        </span>
        <span className="inline-flex min-w-0 max-w-full items-center gap-1.5">
          <Server size={14} className="shrink-0" />
          <span className="truncate">{workspace?.server || t("原对话不可用")}</span>
        </span>
        {workspace && <Button size="xs" className="-mx-1.5 text-12" onClick={() => onChat(workspace.id)}>
          <MessageSquare size={13} />{t("打开对话")}<ExternalLink size={11} />
        </Button>}
      </div>

      <div className="my-7 flex flex-wrap justify-between gap-x-10 gap-y-4 border-y border-line/65 py-5">
        <div>
          <div className="mb-1 flex items-center gap-1.5 text-12 text-fg-muted">
            <Clock size={14} />{t("计划时间")}
          </div>
          {editable ? <AutomationTimePicker value={dueAt} now={now}
            onChange={(next) => edit({ original: job, spec, dueAt: next })}
            trigger={(props) => <button type="button" disabled={pending} {...props}
              className="group -mx-2 flex cursor-pointer items-center gap-2 rounded-lg px-2 text-left text-[19px] font-medium leading-8 tabular-nums transition-colors hover:bg-fg/[0.05]">
              {time}<Pencil size={14} className="text-fg-subtle transition-colors group-hover:text-fg" />
            </button>} />
            : <div className="text-[19px] font-medium leading-8 tabular-nums">{time}</div>}
          <p className="mt-1 text-12 text-fg-muted">{[t("以本地电脑时间为准"), zone].filter(Boolean).join(" · ")}</p>
          <p className="mt-1 text-12 text-fg-muted">{t(frequencyNames[frequencyOf(spec.schedule)])}
            {spec.schedule?.frequency==="interval" && " · "+spec.schedule.minutes+" min"}
            {!!spec.schedule?.until && " · "+t("截止")+" "+scheduleTime(spec.schedule.until,i18n.language)}
            {!!spec.channels?.length && " · "+t("通知渠道")+" "+spec.channels.length}</p>
        </div>
        {scheduled && dueAt > now && <ScheduleCountdown key={dueAt} dueAt={dueAt} />}
        {(history || status === "running" || status === "paused") && (
          <div>
            <p className="mb-1 text-12 text-fg-muted">{t("最近更新")}</p>
            <p className="text-14 font-medium leading-8 tabular-nums">{scheduleTime(job.updatedAt, i18n.language)}</p>
          </div>
        )}
      </div>

      {result && <section className="mb-7">
        <div className="mb-2 flex items-center justify-between">
          <h2 className="text-14 font-semibold">{t("执行结果")}</h2>
          <Button size="xs" onClick={() => void copyTextWithFeedback(result)}><Copy size={13} />{t("复制结果")}</Button>
        </div>
        <div className="select-text whitespace-pre-wrap break-words text-14 leading-6">{result}</div>
      </section>}
      {spec.prompt && <section className="mb-6">
        <h2 className="mb-2 text-14 font-semibold">{deploy ? t("任务说明") : t("巡检内容")}</h2>
        <p className="select-text whitespace-pre-wrap break-words text-14 leading-6">{spec.prompt}</p>
      </section>}
      {deploy && <section className="mb-6">
        <h2 className="mb-3 text-14 font-semibold">{t("发布配置")}</h2>
        <dl className="grid grid-cols-[minmax(0,30%)_minmax(0,1fr)] gap-x-4 gap-y-3 text-13 leading-5">
          {[
            ...(spec.source === "git" ? [
              [t("仓库地址"), spec.repo || t("未指定")],
              [t("分支或标签"), spec.gitRef || t("未指定")],
            ] : [[t("ZIP 部署包"), spec.fileName || t("未指定")]]),
            [t("产物目录（相对路径）"), spec.output],
            [t("线上静态目录"), spec.target || t("待设置目录")],
            [t("切换前后 HTTP 检查（可选）"), spec.health],
          ].filter(([, value]) => value).map(([label, value]) => (
            <div className="contents" key={label}>
              <dt className="break-words text-fg-muted">{label}</dt>
              <dd className="select-text break-all font-mono">{value}</dd>
            </div>
          ))}
        </dl>
      </section>}
      {scheduled && <p className="text-12 leading-5 text-fg-muted">{t("请保持应用运行和 SSH 在线，超时 5 分钟不补跑。")}</p>}
      {status === "paused" && <p className="text-13 text-fg-muted">{t("任务已暂停，重新安排后才会执行。")}</p>}
      {status === "draft" && <p className="text-13 text-fg-muted">{t("确认计划后才会执行。")}</p>}
    </div>
  );
}
