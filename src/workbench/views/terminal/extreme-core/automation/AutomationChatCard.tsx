import { createContext, useContext, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ArrowRight, ChevronRight, Clock, FileCode2, Folder, Server, ShieldCheck } from "@/components/icons";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import { AutomationEventIcon, AutomationKindIcon, AutomationStatus, isHistory, scheduleTime } from "./AutomationStatus";
import { AutomationTextReview } from "./AutomationTextReview";
import { useLocalMinute } from "./AutomationTimePicker";
import { frequencyNames, frequencyOf } from "./schedule";
import { asPreview } from "./conversation";
import { siteFromText } from "./request";
import type { AutomationController } from "./use-automations";

export const AutomationChatContext = createContext<(AutomationController & {
  setDraft: (text: string) => void;
  openTask: (id: string) => void;
}) | null>(null);

export function AutomationChatCard({ message }: { message: ExtremeMessage }) {
  const controller = useContext(AutomationChatContext);
  const { t, i18n } = useTranslation();
  const owner = useExtremeStore(s => s.workspaceId);
  const server = useExtremeStore(s => s.serverId);
  const latest = useExtremeStore(s => s.messages[s.messages.length - 1]?.id === message.id);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const serverName = useExtremeStore(s => s.server);
  const summary = <p className="flex min-w-0 items-center gap-1.5 text-12 text-fg-muted">
    <AutomationEventIcon status={message.automation?.status} /><span className="truncate" title={message.text}>{message.text}</span>
  </p>;
  if (!controller || !owner || !latest) return summary;
  const { jobs, cards, edit, change, show } = controller;
  const scoped = jobs.filter(j => j.spec.workspaceId === owner && j.spec.serverId === server);
  const card = cards[owner]?.messageId === message.id ? cards[owner] : undefined;
  const saved = scoped.find(j => j.id === message.automation?.jobId);
  // A receipt follows the scheduler. Pending edits keep their original revision for conflict checks.
  const followsJob = !card?.preview || (card.preview.action === "view" && card.preview.original?.status !== "draft");
  const preview = saved && followsJob ? asPreview(saved) : card?.preview;
  const panel = "w-full min-w-0 max-w-[34rem] space-y-3 rounded-2xl border border-line bg-content p-3.5 text-13 leading-5 shadow-sm";
  if (card?.methodQuestion) {
    const choose = (answer: string, work: boolean) => {
      const state = useExtremeStore.getState();
      if (state.workspaceId !== owner || state.serverId !== server || state.messages[state.messages.length - 1]?.id !== message.id) return;
      if (work) controller.capture(answer, [], () => {});
      else if (state.draft !== answer) controller.setDraft([answer, state.draft].filter(Boolean).join("\n"));
    };
    const work = preview ? [t("使用 Work 自动化任务")] : [t("静态站点发布"), t("只读巡检")];
    return <section className={panel}>
      <p className="font-medium">{message.text}</p>
      <p className="text-12 text-fg-muted">{t("Work 支持静态站点发布和只读巡检，不能定时运行任意脚本。需要保存或运行脚本，请说明路径和操作。")}</p>
      <div className="flex flex-wrap gap-2">
        {work.map(label => <Button key={label} size="sm" variant="secondary" onClick={() => choose(label, true)}>{label}</Button>)}
        <Button size="sm" variant="secondary" onClick={() => choose(t("只生成 Shell 脚本代码，不写入服务器，不执行，不排期。"), false)}>{t("只生成 Shell 脚本")}</Button>
      </div>
    </section>;
  }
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
  if (!preview || preview.spec.workspaceId !== owner || preview.spec.serverId !== server) return summary;
  const { spec, dueAt, original, reference, action } = preview;
  const live = original && scoped.find(j => j.id === original.id);
  const stale = original && (!live || live.revision !== original.revision || live.status !== original.status);
  const running = original?.status === "running";
  const history = original && isHistory(original);
  const receipt = live && action === "view" && live.status !== "draft" && !history;
  const editingSchedule = live?.status === "scheduled" && !stale && (!action || action === "resume");
  const deploy = spec.kind === "deploy";
  const html = preview.html !== undefined && !reference;
  const site = deploy ? siteFromText(spec.prompt) : "";
  const originalTitle = original?.spec.title;
  const originalTime = original?.dueAt;
  const formatTime = (at: number) => {
    if (!at) return t("待设置时间");
    const date = new Date(at);
    return date.toDateString() === new Date().toDateString()
      ? t("今天 {{time}}", { time: date.toLocaleTimeString(i18n.language, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }) })
      : scheduleTime(at, i18n.language);
  };
  const transition = action === "pause" || action === "delete";
  const reviewable = card && original && !stale && !running && !history && !transition &&
    !card.saving && !card.unresolved && !preview.clarify && action !== "view" && original.spec.kind === spec.kind;
  const reviewField = (field: "title" | "prompt") => {
    if (!reviewable || (field === "prompt" && deploy)) return null;
    const before = original.spec[field];
    const review = card.reviews?.[field] ?? { suggestion: spec[field], history: [] };
    if (before === review.suggestion) return null;
    return <AutomationTextReview key={field} field={field} original={before} review={review}
      onChange={(value, next) => controller.reviewText(card, field, value, next)} />;
  };
  const titleReview = reviewField("title");
  const promptReview = reviewField("prompt");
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
  const time = [originalTime !== undefined && originalTime !== dueAt ? formatTime(originalTime) + " → " + formatTime(dueAt) : formatTime(dueAt), t(frequencyNames[frequencyOf(spec.schedule)])].join(" · ");
  const source = html ? "index.html · " + t("HTML 单页") : spec.source === "git"
    ? spec.repo && [spec.repo, spec.gitRef].join(" · ") : spec.fileName;
  const fields = [
    ...(deploy ? [
      [t("上次写入"), reference],
      [t("任务说明"), spec.prompt !== spec.title ? spec.prompt : ""],
      [t("产物目录（相对路径）"), spec.output !== "." ? spec.output : ""],
      [t("切换前后 HTTP 检查（可选）"), spec.health],
    ] : [[t("巡检内容"), promptReview ? "" : spec.prompt]]),
    [t("通知"), spec.notify === "errors" ? t("仅失败通知") : spec.notify === "all" ? t("每次通知") : t("关闭通知")],
  ];
  const rows = [
    { icon: Server, label: t("服务器"), value: serverName || server },
    { icon: Clock, label: t("计划时间"), value: time, missing: !dueAt },
    ...(deploy ? [
      ...(site ? [{ icon: Server, label: t("目标域名"), value: site, missing: false }] : []),
      { icon: FileCode2, label: t("发布来源"), value: source || t("请补充发布内容"), missing: html ? !preview.html?.trim() : !source },
      { icon: Folder, label: t("目标目录"), value: spec.target || t("待设置目录"), missing: !spec.target },
    ] : []),
  ];
  const pending = !live || !action || action === "resume" || live.status === "draft";
  const hint = pending && !preview.clarify && deploy && !spec.target
    ? t("请回复目标目录或点击编辑") : pending && !preview.clarify ? t("回复“提交吧”进入确认") : "";
  return <section aria-label={t(receipt ? "自动化任务" : "自动化任务预览")} className={panel}>
    <div className="flex items-center gap-2.5">
      <span className="flex size-8 shrink-0 items-center justify-center rounded-xl bg-accent/10 text-accent">
        <AutomationKindIcon spec={spec} size={18} />
      </span>
      <div className="min-w-0 flex-1">
        <p className="truncate text-11 text-fg-muted">{t(deploy ? "静态站点发布" : "只读巡检")}</p>
        <p className="truncate font-semibold" title={spec.title}>{spec.title || t("未命名任务")}</p>
      </div>
      {(!live || editingSchedule) ? <DraftStatus dueAt={dueAt} incomplete={rows.some(row => row.missing)} />
        : <AutomationStatus job={live} now={Date.now()} />}
    </div>
    {!titleReview && originalTitle && originalTitle !== spec.title && <p className="break-words text-12 text-fg-muted">{t("原任务")} · {originalTitle}</p>}
    <dl className="space-y-2 rounded-xl bg-fg/[0.035] px-3 py-2.5 text-12">
      {rows.map(({ icon: Icon, label, value, missing }) => <div key={label} className="grid grid-cols-[minmax(0,32%)_minmax(0,1fr)] items-start gap-2">
        <dt className="flex items-center gap-1.5 text-fg-muted"><Icon size={13} className="shrink-0" />{label}</dt>
        <dd className={missing ? "font-medium text-warning" : "break-words [overflow-wrap:anywhere]"}>{value}</dd>
      </div>)}
    </dl>
    {(titleReview || promptReview) && <div className="space-y-2">
      {titleReview}
      {promptReview}
      {((titleReview && !card?.reviews?.title?.complete) || (promptReview && !card?.reviews?.prompt?.complete)) &&
        <p className="text-11 text-fg-muted">{t("仅修改草稿，未处理的改动会带入编辑器。")}</p>}
    </div>}
    {deploy && <p className="flex items-start gap-1.5 text-12 text-fg-muted">
      <ShieldCheck className="mt-0.5 shrink-0 text-success" size={15} />{t("先验证静态文件，通过后替换整个目录。复检失败会尝试恢复。")}
    </p>}
    <div className="flex flex-wrap items-start gap-2">
      <details className="min-w-0 flex-1 text-12 text-fg-muted">
        <summary className="w-fit cursor-pointer select-none leading-6 hover:text-fg">
          {t(receipt ? deploy ? "发布配置" : "巡检内容" : "查看详情")}
        </summary>
        <dl className="mt-2 grid grid-cols-[minmax(0,30%)_minmax(0,1fr)] gap-x-3 gap-y-1.5">
          {fields.map(([label, value]) => value ? <div className="contents" key={label}>
            <dt className="text-fg-muted">{label}</dt><dd className="max-h-28 overflow-auto whitespace-pre-wrap break-all">{value}</dd>
          </div> : null)}
        </dl>
        {html && preview.html && <pre className="mt-2 max-h-28 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-fg/[0.04] p-2 font-mono text-11">{preview.html}</pre>}
      </details>
      {receipt && <Button size="xs" className="text-12 text-fg-muted"
        onClick={() => controller.openTask(live.id)}>{t("任务详情")}<ChevronRight size={13} /></Button>}
    </div>
    {deploy && !action && !stale && preview.clarify && <p className="text-12 font-medium">{t("要用自动化任务发布，还是只准备文件？")}</p>}
    {deploy && site && !spec.target && <p className="rounded-lg bg-warning/10 px-3 py-2 text-12 text-fg">
      {t("请回复 {{site}} 对应的站点目录。发布会替换整个目录，不能随意指定。", { site })}
    </p>}
    {live?.status === "draft" && <p className="text-12 text-fg-muted">{t("已加入自动化任务，确认排期后才会执行。")}</p>}
    {card?.saveError && <p role="alert" className="break-words text-12 text-danger">{card.saveError}</p>}
    {card?.unresolved && <div className="space-y-1 text-12">
      <p>{t("没能确定这条消息要改哪项发布设置。可以继续编辑，也可以作为新问题。")}</p>
      <Button size="xs" variant="secondary" onClick={() => {
        const state = useExtremeStore.getState();
        if (state.workspaceId !== owner || state.serverId !== server || state.messages[state.messages.length - 1]?.id !== message.id) return;
        state.pushMessageTo(owner, { id: crypto.randomUUID(), role: "assistant", local: true, text: t("已退出发布预览，未执行任何操作。") });
        controller.setDraft([state.draft, card.unresolved].filter(Boolean).join("\n"));
      }}>{t("作为新问题编辑")}</Button>
    </div>}
    {reference && !spec.attachmentId && !spec.repo && <p className="text-12 text-fg-muted">{t("上次写入的文件仅供参考，发布需要 ZIP 部署包或 Git 仓库。")}</p>}
    {editingSchedule &&
      <p className="text-12 text-warning">{t("确认更改前，原计划仍然有效。")}</p>}
    {card?.saving ? <p role="status">{t("正在保存自动化草稿，请稍候。")}</p> :
    stale ? <p role="status">{t("任务状态已变化，请重新打开")}</p> : transition ? (
      allowed ? <div className="flex flex-wrap gap-2">
        <Button disabled={busy} onClick={() => show(original)}>{t("取消")}</Button>
        <Button disabled={busy} variant="secondary" onClick={() => void apply()}>
          {t(action === "pause" ? "确认暂停" : "确认删除任务")}
        </Button>
      </div> : <p>{t("当前状态不支持此操作，任务未更改。")}</p>
    ) : !receipt && !running && <>
      {preview.changed === false && !action && <p className="text-12 text-fg-muted">{t("未识别到字段变化，请在编辑器中核对。")}</p>}
      {history && <p className="text-12 text-fg-muted">{t("重新安排将新建任务，原记录保持不变。")}</p>}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line/60 pt-2">
        {hint && !card?.unresolved && !(site && !spec.target) && <span className="text-12 text-fg-muted">{hint}</span>}
        {card && !original && !preview.clarify && !action &&
          <Button size="sm" variant="secondary" onClick={() => void controller.saveChatDraft(card)}>{t("加入自动化任务")}</Button>}
        {preview.clarify && !action && <Button size="xs" onClick={() => {
          const store = useExtremeStore.getState();
          if (store.workspaceId !== owner || store.serverId !== server) return;
          const instruction = html ? t("只准备 HTML 文件并给出路径，不发布，不安排任务，不创建脚本。")
            : t("只准备文件并给出路径，不发布，不安排任务，不创建脚本。");
          controller.setDraft([store.draft, instruction].filter(Boolean).join("\n"));
        }}>{t("仅准备文件")}</Button>}
        <Button size="sm" variant="contrast" className="ms-auto" onClick={() => edit({ spec, dueAt, html: html ? preview.html : undefined, original: history ? undefined : original })}>
          {t(history ? "重新安排" : action === "resume" ? "核对并恢复" : "编辑并确认")}<ArrowRight size={13} />
        </Button>
      </div>
    </>}
    {error && <p className="break-words text-danger" role="alert">{error}</p>}
  </section>;
}

function DraftStatus({dueAt, incomplete}: { dueAt: number; incomplete: boolean }) {
  const { t } = useTranslation();
  const now = useLocalMinute(dueAt);
  return <span role="status" className="shrink-0 rounded-full bg-warning/10 px-2 py-0.5 text-11 font-medium text-warning">
    {t(dueAt && dueAt <= now ? "请重新选时间" : incomplete ? "待补充" : "待确认")}
  </span>;
}
