import { createContext, useContext, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Clock, Pencil } from "@/components/icons";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import { AutomationStatus, isHistory, scheduleTime } from "./AutomationStatus";
import { frequencyNames, frequencyOf } from "./schedule";
import { asPreview } from "./conversation";
import { siteFromText } from "./request";
import type { AutomationController } from "./use-automations";

export const AutomationChatContext = createContext<AutomationController | null>(null);

export function AutomationChatCard({ message }: { message: ExtremeMessage }) {
  const controller = useContext(AutomationChatContext);
  const { t, i18n } = useTranslation();
  const owner = useExtremeStore(s => s.workspaceId);
  const server = useExtremeStore(s => s.serverId);
  const latest = useExtremeStore(s => s.messages[s.messages.length - 1]?.id === message.id);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  if (!controller || !owner || !latest) return null;
  const { jobs, cards, edit, change, show } = controller;
  const scoped = jobs.filter(j => j.spec.workspaceId === owner && j.spec.serverId === server);
  const card = cards[owner]?.messageId === message.id ? cards[owner] : undefined;
  const saved = scoped.find(j => j.id === message.automation?.jobId);
  const preview = card?.preview ?? (saved ? asPreview(saved) : undefined);
  const panel = "w-full max-w-[34rem] space-y-2 rounded-xl border border-line bg-content p-3.5 text-13 leading-5";
  if (card?.choices) {
    const matches = scoped.filter(j => card.choices?.includes(j.id));
    return <section className={panel}>
      {!matches.length && <p>{controller.error ? t("无法读取自动化任务列表") : t("当前对话没有可选的自动化任务")}</p>}
      {matches.map(job => <button type="button" key={job.id} onClick={() => show(job)}
        className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-fg/5">
        <span className="break-all">{job.spec.title} · {job.dueAt ? scheduleTime(job.dueAt, i18n.language) : t("待设置时间")}</span>
        <AutomationStatus job={job} now={Date.now()} />
      </button>)}
    </section>;
  }
  if (!preview || preview.spec.workspaceId !== owner || preview.spec.serverId !== server) return null;
  const { spec, dueAt, original, reference, action } = preview;
  const live = original && scoped.find(j => j.id === original.id);
  const stale = original && (!live || live.revision !== original.revision || live.status !== original.status);
  const running = original?.status === "running";
  const history = original && isHistory(original);
  const deploy = spec.kind === "deploy";
  const site = deploy ? siteFromText(spec.prompt) : "";
  const originalTitle = original?.spec.title;
  const originalTime = original?.dueAt;
  const formatTime = (at: number) => at ? scheduleTime(at, i18n.language) : t("待设置时间");
  const transition = action === "pause" || action === "delete";
  const allowed = original && !running && (action === "delete" || (action === "pause" && original.status === "scheduled"));
  const apply = async () => {
    if (!original || !allowed || busy || stale || !transition) return;
    setBusy(true);
    try {
      await change(original, action);
    } catch (cause) {
      setError(String(cause));
      void controller.refresh();
    } finally {
      setBusy(false);
    }
  };
  const fields = [
    [t("计划时间"), [originalTime !== undefined && originalTime !== dueAt ? formatTime(originalTime) + " → " + formatTime(dueAt) : formatTime(dueAt), t(frequencyNames[frequencyOf(spec.schedule)])].join(" · ")],
    ...(deploy ? [
      [t("目标域名"), site], [t("上次写入"), reference],
      [t("任务说明"), spec.prompt !== spec.title ? spec.prompt : ""],
      [t("发布来源"), spec.source === "git" ? [spec.repo, spec.gitRef].join(" · ") : spec.fileName || t("请选择 ZIP 部署包或 Git 仓库")],
      [t("产物目录（相对路径）"), spec.output], [t("线上静态目录"), spec.target || t("待设置目录")],
      [t("切换前后 HTTP 检查（可选）"), spec.health],
    ] : [[t("巡检内容"), spec.prompt]]),
    [t("通知"), spec.notify === "errors" ? t("仅失败通知") : spec.notify === "all" ? t("每次通知") : t("关闭通知")],
  ];
  return <section aria-label={t("自动化任务预览")} className={panel}>
    <div className="flex flex-wrap items-center gap-2 font-medium"><Clock size={15} />
      <span className="min-w-0 flex-1 break-words">{spec.title || t("未命名任务")}</span>
      {live && <AutomationStatus job={live} now={Date.now()} />}
    </div>
    {originalTitle && originalTitle !== spec.title && <p className="break-words text-12 text-fg-muted">{t("原任务")} · {originalTitle}</p>}
    <dl className="grid grid-cols-[minmax(0,30%)_minmax(0,1fr)] gap-x-3 gap-y-1.5">
      {fields.map(([label, value]) => value ? <div className="contents" key={label}>
        <dt className="text-fg-muted">{label}</dt><dd className="max-h-28 overflow-auto whitespace-pre-wrap break-all">{value}</dd>
      </div> : null)}
    </dl>
    {deploy && site && !spec.target && <p className="text-12 text-fg-muted">{t("域名不能确定线上目录，请核对站点目录。")}</p>}
    {reference && !spec.attachmentId && !spec.repo && <p className="text-12 text-fg-muted">{t("上次写入的文件仅供参考，发布需要 ZIP 部署包或 Git 仓库。")}</p>}
    {original?.status === "scheduled" && !saved && !stale && <p className="text-12 text-warning">{t("确认更改前，原计划仍然有效。")}</p>}
    {stale ? <p role="status">{t("任务状态已变化，请重新打开")}</p> : transition ? (
      allowed ? <div className="flex flex-wrap gap-2">
        <Button disabled={busy} onClick={() => show(original)}>{t("取消")}</Button>
        <Button disabled={busy} variant="secondary" onClick={() => void apply()}>
          {t(action === "pause" ? "确认暂停" : "确认删除任务")}
        </Button>
      </div> : <p>{t("当前状态不支持此操作，任务未更改。")}</p>
    ) : !running && <>
      {preview.changed === false && !action && <p className="text-12 text-fg-muted">{t("未识别到字段变化，请在编辑器中核对。")}</p>}
      {history && <p className="text-12 text-fg-muted">{t("重新安排将新建任务，原记录保持不变。")}</p>}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line/60 pt-2">
        <span className="text-12 text-fg-muted">{t("可以继续说“改成 20 分钟后”或“修改任务名称”")}</span>
        <Button size="xs" variant="secondary" onClick={() => edit({ spec, dueAt, original: history ? undefined : original })}>
          <Pencil size={13} />{t(history ? "重新安排" : action === "resume" ? "核对并恢复" : "编辑并确认")}
        </Button>
      </div>
    </>}
    {error && <p className="break-words text-danger" role="alert">{error}</p>}
  </section>;
}
