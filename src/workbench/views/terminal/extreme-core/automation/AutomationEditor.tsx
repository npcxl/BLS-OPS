import { useCreationSheet } from "@/platform/macos/creation";
import { frequencyNames } from "./schedule";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { AutomationSpec } from "@/api/work-automation";
import { ShieldCheck, Workflow } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Input, Textarea } from "@/components/ui/input";
import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { Field, Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { useExtremeStore } from "@/stores/extreme-store";
import { htmlPackage, localPackage, testPage } from "./html-package";
import { siteFromText } from "./request";
import { AutomationTimePicker, useLocalMinute } from "./AutomationTimePicker";
import { ReviewableTaskField } from "./AutomationTextReview";
import { ScheduleOptions } from "./ScheduleOptions";
import type { AutomationController, EditJob } from "./use-automations";

export function AutomationEditor({ initial, controller }: {
  initial: EditJob; controller: AutomationController;
}) {
  const { t } = useTranslation();
  const [spec, setSpec] = useState(initial.spec);
  const [inline, setInline] = useState(initial.html !== undefined);
  const [html, setHtml] = useState(initial.html ?? "");
  const [time, setTime] = useState(initial.dueAt);
  const now = useLocalMinute(time);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const workspaces = useExtremeStore((s) => s.workspaces);
  const currentId = useExtremeStore((s) => s.workspaceId);
  const files = useExtremeStore((s) => s.attachments);
  const bound = workspaces.find((item) => item.id === spec.workspaceId && item.serverId === spec.serverId);
  const packages = (currentId === bound?.id ? files : bound?.context?.attachments ?? [])
    .filter((item) => /\.zip$/i.test(item.name) && item.state === "ready" && !item.inlineText);
  const [confirmed, setConfirmed] = useState(false);
  const patch = (values: Partial<AutomationSpec>) => {
    setConfirmed(false);
    setSpec((prev) => ({ ...prev, ...values }));
  };
  const deploy = spec.kind === "deploy";
  const singlePage = deploy && inline;
  const missingSource = deploy && (singlePage ? !html.trim() : spec.source === "git" ? !spec.repo.trim() : !spec.attachmentId);
  const missingTarget = deploy && !spec.target.trim();
  const next = time && time <= now ? t("原定时间已过，请重新选择时间。")
    : !time ? t("请选择将来的执行时间")
    : missingTarget ? t("请填写要替换的站点目录，例如 /opt/demo/dist。")
    : missingSource ? t("请补充发布内容") : "";
  const packageFile = (file: File) => localPackage(spec.workspaceId, spec.serverId, file);
  const site = deploy ? siteFromText(spec.prompt) : "";
  const save = async (schedule: boolean) => {
    setError("");
    setBusy(true);
    try {
      let resolved = spec;
      if (singlePage && html.trim() && (!spec.attachmentId || html !== initial.html || spec.attachmentId !== initial.spec.attachmentId)) {
        if (!/<(?:html|body)\b/i.test(html) || new TextEncoder().encode(html).length > 8_388_608) {
          throw new Error(t("请输入包含 html 或 body 标签且不超过 8 MB 的页面。"));
        }
        resolved = { ...spec, source: "file", output: ".", repo: "", ...await packageFile(htmlPackage(html)) };
        // Reuse this exact attachment on retry if validation or staging fails.
        setSpec(resolved);
        setInline(false);
      }
      await controller.save({ spec: resolved, dueAt: time, original: initial.original }, schedule);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };
  const selectFile = async (file: File) => {
    if (!bound) return;
    setBusy(true);
    setError("");
    try {
      patch(await packageFile(file));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };
  const textField = (key: "title" | "repo" | "gitRef" | "output" | "target" | "health", label: string, hint = "") => (
    <Field label={label}>
      <Input value={spec[key]} placeholder={hint} onChange={(event) => patch({ [key]: event.target.value })} />
    </Field>
  );
  const reviewSchedule = !!(spec.additional?.length || spec.schedule?.until || spec.channels?.length);
  const nativeForm = useCreationSheet(!initial.original, {
    title:t("新建自动化任务"), primaryOpensDetails:deploy || reviewSchedule, explicit:true, cancel:() => controller.edit(null),
    detail:t("Schedule and Deployment…"), primary:deploy ? t("Configure deployment…") : reviewSchedule ? t("Schedule and Deployment…") : t("确认并定时巡检"),
    test:t("保存草稿"),
    hint:error || (deploy ? t("请补充发布内容") :
      [t("使用默认 AI 模型，只读执行。"), t("请保持应用运行和 SSH 在线，超时 5 分钟不补跑。")].join(" ")),
    fields:[
      { key:"title", label:t("任务名称"), value:spec.title, required:true },
      { key:"target", label:t("服务器与对话"), type:"choice", value:bound?.id ?? "", required:true,
        options:[["",t("请选择服务器对话")], ...workspaces.filter(w => w.serverId).map(w =>
          [w.id,[w.server,w.host,w.title || t("新聊天")].filter(Boolean).join(" · ")])] },
      { key:"time", label:t("选择日期和时间"), type:"time", value:String(time || Math.ceil((Date.now()+600000)/60000)*60000) },
      ...(!deploy ? [{ key:"repeat", label:t("重复方式"), type:"choice" as const, value:spec.schedule?.frequency || "once",
        options:Object.entries(frequencyNames).map(([id,name]) => [id,t(name)]) },
        { key:"minutes", label:t("间隔分钟数（5 至 10080）"), value:String(spec.schedule?.minutes ?? 60) }] : []),
      { key:"prompt", label:deploy ? t("任务说明") : t("巡检内容"), type:"memo", value:spec.prompt },
    ],
    apply:v => {
      const target = workspaces.find(w => w.id === v.target);
      const changed = spec.workspaceId !== v.target;
      const frequency = v.repeat as NonNullable<AutomationSpec["schedule"]>["frequency"];
      setTime(Number(v.time));
      setError("");
      patch({ title:v.title, prompt:v.prompt, workspaceId:v.target, serverId:target?.serverId ?? "",
        ...(changed ? {additional:[], attachmentId:"", fileName:"", path:"", sha256:"", target:"", health:""} : {}),
        ...(!deploy ? {schedule:{ ...spec.schedule, frequency, minutes:frequency === "interval" ? Number(v.minutes) : 60,
          until:spec.schedule?.until ?? 0 }} : {}) });
    },
    run:async action => {
      if (spec.schedule?.frequency === "interval" && (!Number.isInteger(spec.schedule.minutes) ||
          spec.schedule.minutes < 5 || spec.schedule.minutes > 10080)) {
        setError(t("间隔分钟数（5 至 10080）"));
        return;
      }
      if (action === "test") return save(false);
      // Deployment always needs the full source/target review and explicit approval.
      if (deploy || spec.kind !== "check") return;
      if (!bound || !Number.isFinite(time) || time <= Date.now() || !spec.title.trim()) {
        setError(!bound ? t("请先建立服务器对话，再选择执行目标。") : t("请选择将来的执行时间"));
        return;
      }
      return save(true);
    },
  });
  if (nativeForm) return null;
  return (
    <Modal open title={initial.original ? t("编辑自动化任务") : t("新建自动化任务")} width={600}
      headerPrefix={<Workflow size={17} aria-hidden="true" />} busy={busy} onClose={() => controller.edit(null)}
      footer={<>
        <Button disabled={busy} onClick={() => controller.edit(null)}>{t("取消")}</Button>
        <Button disabled={busy} variant="secondary" onClick={() => void save(false)}>
          {initial.original?.status === "scheduled" ? t("取消计划并存为草稿") : t("保存草稿")}
        </Button>
        <Button disabled={busy || !bound || !(time > now) || !spec.title.trim() || missingTarget || missingSource || (deploy && !confirmed)}
          variant="primary" onClick={() => void save(true)}>
          {busy ? t("处理中") : deploy ? t("确认并定时发布") : t("确认并定时巡检")}
        </Button>
      </>}>
      <fieldset className="flex min-w-0 flex-col gap-3" disabled={busy}>
        {initial.spec.prompt && deploy && next && <p role="status" className="rounded-lg bg-warning/10 px-3 py-2 text-12 text-warning">{next}</p>}
        <div className="grid grid-cols-2 gap-3 max-[510px]:grid-cols-1">
          <Field label={t("任务类型")}>
            <Select value={spec.kind} ariaLabel={t("任务类型")}
              options={[{ value: "check", label: t("只读巡检") }, { value: "deploy", label: t("静态站点发布") }]}
              onChange={(kind) => patch({ kind: kind === "deploy" ? "deploy" : "check", additional: [], schedule: undefined })} />
          </Field>
          <AutomationTimePicker value={time} now={now} recurring={!!spec.schedule?.frequency && spec.schedule.frequency !== "once"} onChange={(next) => {
            setTime(next);
            setConfirmed(false);
            setError("");
          }} />
        </div>
        <ReviewableTaskField field="title" original={initial.original?.spec.title} value={spec.title}
          onChange={title => patch({ title })}>
          {textField("title", t("任务名称"), t("例如，更新官网前端"))}
        </ReviewableTaskField>
        <Field label={t("服务器与对话")}>
          <Select ariaLabel={t("服务器与对话")} value={bound?.id ?? ""} placeholder={t("请选择服务器对话")}
            options={workspaces.filter((w) => w.serverId).map((w) => ({
              value: w.id, label: [w.server, w.host, w.title || w.messages.find((m) => m.role === "user")?.text.slice(0, 30) || t("新聊天")].filter(Boolean).join(" · "),
            }))} onChange={(id) => {
              const workspace = workspaces.find((w) => w.id === id);
              setConfirmed(false);
              patch({ workspaceId: id, serverId: workspace?.serverId ?? "", additional: [], attachmentId: "", fileName: "", path: "", sha256: "", target: "", health: "" });
            }} />
        </Field>
        {!bound && <p className="text-12 text-danger">{t("请先建立服务器对话，再选择执行目标。")}</p>}
        <ScheduleOptions spec={spec} time={time} patch={patch} creating={!initial.original} />
        {deploy ? <>
          {site && <p className="break-all text-12 text-fg-muted">{t("目标域名")} · {site} · {t("请核对站点目录，任务不会自动配置域名。")}</p>}
          {spec.prompt && spec.prompt !== spec.title && <details className="text-12 text-fg-muted">
            <summary className="cursor-pointer">{t("任务说明")}</summary>
            <p className="max-h-20 overflow-auto break-words py-1">{spec.prompt}</p>
          </details>}
          <div className={inline ? "min-w-0" : "grid grid-cols-[minmax(0,1fr)_150px] gap-3 max-[480px]:grid-cols-1"}>
            {textField("target", t("线上静态目录"), "/opt/my-app/dist")}
            {!inline && textField("output", t("产物目录（相对路径）"), "dist")}
          </div>
          <MacSegmentedControl
            aria-label={t("部署来源")}
            selectionRole="button"
            fullWidth
            value={inline ? "html" : spec.source}
            onChange={(next) => {
              const source = next as "file" | "git" | "html";
              setInline(source === "html");
              patch(source === "html"
                ? { source: "file", output: ".", repo: "", attachmentId: "", fileName: "", path: "", sha256: "" }
                : { source });
            }}
            options={[
              { value: "file", label: t("ZIP 部署包") },
              { value: "git", label: t("Git 仓库") },
              { value: "html", label: t("HTML 单页") },
            ]}
          />
          {inline ? <>
            <Field label="index.html">
              <Textarea rows={5} className="font-mono" value={html} placeholder={t("粘贴完整 HTML，或使用测试页")}
                onChange={(event) => { setHtml(event.target.value); setConfirmed(false); }} />
            </Field>
            <div className="flex flex-wrap items-center gap-2 text-12">
              {!html.trim() && <Button size="xs" variant="secondary" onClick={() => {
                setHtml(testPage(t("自动化发布测试")));
                setConfirmed(false);
              }}>{t("使用测试页")}</Button>}
              <span className="text-warning">{t("仅包含 index.html，发布会替换整个目录。请使用独立的测试站点。")}</span>
            </div>
          </> : spec.source === "git" ? (
            <div className="grid grid-cols-[minmax(0,1fr)_128px] gap-3">
              {textField("repo", t("仓库地址"), "https://example.org/team/site.git")}
              {textField("gitRef", t("分支或标签"), "main")}
            </div>
          ) : (
            <div className="flex min-w-0 items-center gap-2">
              <Select className="min-w-0 flex-1" ariaLabel={t("ZIP 部署包")} placeholder={t("请选择 ZIP 部署包")}
                value={spec.attachmentId} options={packages.map((item) => ({ value: item.id, label: item.name }))}
                onChange={(attachmentId) => {
                  setConfirmed(false);
                  patch({ attachmentId, fileName: packages.find((v) => v.id === attachmentId)?.name ?? "", path: "", sha256: "" });
                }} />
              <label className="cursor-pointer rounded-lg bg-fg/[0.06] px-3 py-2 text-12 hover:bg-fg/10">
                {t("选择文件")}
                <input className="sr-only" type="file" accept=".zip" disabled={!bound}
                  onChange={(e) => { const next = e.target.files?.[0]; if (next) void selectFile(next); e.target.value = ""; }} />
              </label>
            </div>
          )}
          {textField("health", t("切换前后 HTTP 检查（可选）"), "http://127.0.0.1:8080/")}
          <div className="rounded-lg bg-fg/[0.035] p-3 text-12 leading-5 text-fg-muted">
            <div className="flex items-center gap-1.5 font-medium text-fg"><ShieldCheck size={15} />{t("验证通过后再替换")}</div>
            <p>{t("只发布已构建的静态文件。检查 index.html 和引用的本地脚本、样式。切换后复检失败会尝试恢复原目录。")}</p>
            <p>{spec.source === "git" ? t("到点拉取指定分支或标签，使用服务器已有的 Git 凭据。") : t("确认时暂存文件，到点重新校验 SHA-256。请保留暂存副本。")}</p>
            <p>{t("远端需要 Linux、Python 3 和原子目录交换支持。旧版保留在同级备份目录。")}</p>
          </div>
          <label className="flex items-start gap-2 break-all text-12">
            <input type="checkbox" className="mt-0.5" checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
            <span>{t("我确认仅按以上条件替换整个目录")} · {bound?.server} {spec.target || "…"}</span>
          </label>
        </> : (
          <ReviewableTaskField field="prompt" original={initial.original?.spec.kind === "check" ? initial.original.spec.prompt : undefined}
            value={spec.prompt} onChange={prompt => patch({ prompt })}>
            <Field label={t("巡检内容")}>
              <Textarea rows={4} value={spec.prompt} placeholder={t("检查磁盘占用、失败服务和最近的错误日志")}
                onChange={(event) => patch({ prompt: event.target.value })} />
            </Field>
          </ReviewableTaskField>
        )}
        <p className="text-12 leading-5 text-fg-muted">
          {!deploy && t("使用默认 AI 模型，只读执行。")}
          {t("请保持应用运行和 SSH 在线，超时 5 分钟不补跑。")}
        </p>
        {error && <p className="break-words text-12 text-danger" role="alert">{error}</p>}
      </fieldset>
    </Modal>
  );
}
