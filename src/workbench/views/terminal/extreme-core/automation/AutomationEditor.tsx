import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { AutomationSpec } from "@/api/work-automation";
import { ShieldCheck, Workflow } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Input, Textarea } from "@/components/ui/input";
import { Field, Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { useExtremeStore } from "@/stores/extreme-store";
import { readAttachment } from "../attachments";
import { AutomationTimePicker, useLocalMinute } from "./AutomationTimePicker";
import { ScheduleOptions } from "./ScheduleOptions";
import type { AutomationController, EditJob } from "./use-automations";

export function AutomationEditor({ initial, controller }: {
  initial: EditJob; controller: AutomationController;
}) {
  const { t } = useTranslation();
  const [spec, setSpec] = useState(initial.spec);
  const [time, setTime] = useState(initial.dueAt);
  const now = useLocalMinute();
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
  const save = async (schedule: boolean) => {
    setError("");
    setBusy(true);
    try {
      await controller.save({ spec, dueAt: time, original: initial.original }, schedule);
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
      const entry = await readAttachment(file, { id: "att-" + crypto.randomUUID(), path: file.name, t });
      if (entry.state !== "ready") throw new Error(entry.error ?? t("请重新上传部署包"));
      useExtremeStore.getState().setAttachmentsIn(bound.id, (items) => [...items, entry]);
      patch({ attachmentId: entry.id, fileName: entry.name, path: "", sha256: "" });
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
  return (
    <Modal open title={initial.original ? t("编辑自动化任务") : t("新建自动化任务")} width={600}
      headerPrefix={<Workflow size={17} aria-hidden="true" />} busy={busy} onClose={() => controller.edit(null)}
      footer={<>
        <Button disabled={busy} onClick={() => controller.edit(null)}>{t("取消")}</Button>
        <Button disabled={busy} variant="secondary" onClick={() => void save(false)}>
          {initial.original?.status === "scheduled" ? t("取消计划并存为草稿") : t("保存草稿")}
        </Button>
        <Button disabled={busy || !bound || !(time > now) || !spec.title.trim() || (deploy && !confirmed)}
          variant="primary" onClick={() => void save(true)}>
          {busy ? t("处理中") : deploy ? t("确认并定时发布") : t("确认并定时巡检")}
        </Button>
      </>}>
      <fieldset className="flex min-w-0 flex-col gap-3" disabled={busy}>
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
        {textField("title", t("任务名称"), t("例如，更新官网前端"))}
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
          {spec.prompt && <p className="max-h-20 overflow-auto break-words rounded-lg bg-fg/[0.04] p-2 text-12 text-fg-muted">{spec.prompt}</p>}
          <div className="flex gap-1 rounded-lg bg-fg/[0.045] p-1">
            {(["file", "git"] as const).map((source) => (
              <button type="button" key={source} aria-pressed={spec.source === source}
                className="flex-1 cursor-pointer rounded-md py-1.5 text-12 text-fg-muted aria-pressed:bg-content aria-pressed:text-fg aria-pressed:shadow-sm"
                onClick={() => { patch({ source }); setConfirmed(false); }}>{source === "file" ? t("ZIP 部署包") : t("Git 仓库")}</button>
            ))}
          </div>
          {spec.source === "git" ? (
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
          <div className="grid grid-cols-[minmax(0,1fr)_150px] gap-3">
            {textField("target", t("线上静态目录"), "/opt/my-app/dist")}
            {textField("output", t("产物目录（相对路径）"), "dist")}
          </div>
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
          <Field label={t("巡检内容")}>
            <Textarea rows={4} value={spec.prompt} placeholder={t("检查磁盘占用、失败服务和最近的错误日志")}
              onChange={(event) => patch({ prompt: event.target.value })} />
          </Field>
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
