import { useCallback, useEffect, useRef, useState } from "react";
import { automationApi, type Automation, type AutomationSpec } from "@/api/work-automation";
import { i18n } from "@/i18n";
import { effectivePermission, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useExtremeStore, type ExtremeAttachment } from "@/stores/extreme-store";
import { stageWorkspaceAttachment, verifyStagedAttachment } from "../attachments/staging";
import { conversationRequest, hasSecret, type ConversationCard } from "./conversation";

export function statusLabel(status: Automation["status"]) {
  const labels = {
    draft: "待确认", scheduled: "已计划", running: "执行中", paused: "已暂停",
    blocked: "已阻止", missed: "已错过", unknown: "待核实", success: "已完成", failed: "执行失败",
  };
  return i18n.t(labels[status]);
}

function policy({ workspaceId, serverId }: AutomationSpec) {
  const permissions = useExtremePermissionsStore.getState();
  return {
    mode: effectivePermission(permissions, workspaceId, serverId),
    protectedPaths: permissions.protectedPaths,
  };
}

function sessionFor(spec: AutomationSpec) {
  const state = useExtremeStore.getState();
  if (!state.workspaces.some((w) => w.id === spec.workspaceId && w.serverId === spec.serverId)) return "";
  return state.connections[spec.serverId]?.sessionId ??
    (state.serverId === spec.serverId ? state.sessionId : null) ?? "";
}

function post(spec: Pick<AutomationSpec, "workspaceId" | "serverId">, text: string, role: "user" | "assistant" = "assistant", automation?: { jobId?: string }) {
  const store = useExtremeStore.getState();
  if (store.workspaces.some((w) => w.id === spec.workspaceId && w.serverId === spec.serverId)) {
    const id = crypto.randomUUID();
    store.pushMessageTo(spec.workspaceId, { id, role, local: true, text, automation });
    return id;
  }
}

async function bindFile(spec: AutomationSpec) {
  if (policy(spec).mode === "readonly") throw new Error(i18n.t("只读模式下不能发布"));
  const state = useExtremeStore.getState();
  const { workspaceId, serverId } = spec;
  const sessionId = sessionFor(spec);
  if (!sessionId) throw new Error(i18n.t("请先连接目标服务器"));
  const items = workspaceId === state.workspaceId ? state.attachments :
    state.workspaces.find((w) => w.id === workspaceId)?.context?.attachments;
  const file = items?.find((item) => item.id === spec.attachmentId);
  if (!file || file.state !== "ready" || !/\.zip$/i.test(file.name)) throw new Error(i18n.t("请选择 ZIP 部署包"));
  const staged = file.stagedPath && !file.stagedCleaned && file.remoteServerId === serverId
    ? file
    : await stageWorkspaceAttachment({ workspaceId, serverId, sessionId, attachment: file });
  if (!staged.stagedPath) throw new Error(staged.remoteError ?? i18n.t("请重新上传部署包"));
  const verified = await verifyStagedAttachment(sessionId, staged, { workspaceId, serverId });
  if (!verified.ok || !verified.sha256) throw new Error(verified.reason ?? i18n.t("请重新上传部署包"));
  return { ...spec, path: staged.stagedPath, sha256: verified.sha256, fileName: file.name };
}

export type EditJob = { spec: AutomationSpec; dueAt: number; original?: Automation };

export function useAutomations() {
  const [jobs, setJobs] = useState<Automation[]>([]);
  const [selected, select] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [editing, edit] = useState<EditJob | null>(null);
  const request = useRef(0);
  const inflight = useRef(new Set<string>());
  const [cards, setCards] = useState<Record<string, ConversationCard>>({});
  const refresh = useCallback(async () => {
    const token = ++request.current;
    try {
      const rows = await automationApi.list();
      if (!Array.isArray(rows)) throw new Error(i18n.t("无法读取自动化任务列表"));
      if (token === request.current) {
        setJobs(rows);
        setError("");
      }
    } catch (cause) {
      if (token === request.current) setError(String(cause));
    }
  }, []);

  useEffect(() => {
    void refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  useEffect(() => {
    const pending = jobs.filter((job) => job.status === "scheduled").sort((a,b) => a.dueAt-b.dueAt);
    if (!pending.length && !jobs.some((job) => job.status === "running")) return;
    const tick = () => {
      const occupied = new Set(jobs.filter((job) => job.status === "running" || inflight.current.has(job.id))
        .map((job) => job.spec.serverId));
      for (const job of pending) {
        if (job.dueAt > Date.now() || inflight.current.has(job.id)) continue;
        if (occupied.has(job.spec.serverId) && Date.now() - job.dueAt <= 300_000) continue;
        occupied.add(job.spec.serverId);
        inflight.current.add(job.id);
        void automationApi.run(job, sessionFor(job.spec), policy(job.spec)).then((finished) => {
          if (finished) {
            post(finished.spec, [i18n.t("自动化任务"), finished.spec.title, statusLabel(finished.status)].join(" · ")
              + "\n\n" + finished.result, "assistant", { jobId: finished.id });
            void refresh();
          }
        }).catch((cause) => setError(String(cause))).finally(() => inflight.current.delete(job.id));
      }
      if (inflight.current.size || jobs.some((job) => job.status === "running")) void refresh();
    };
    const timer = window.setInterval(tick, 5000);
    const delay = (pending[0]?.dueAt ?? Infinity) - Date.now();
    const soon = delay > 0 && delay < 5000 ? window.setTimeout(tick, delay) : undefined;
    // A just-restored session can already have overdue jobs. Keep timers stable
    // during refreshes and try again immediately when the connection returns.
    const unsubscribe = useExtremeStore.subscribe((next,prev) => {
      if(next.connections!==prev.connections || next.sessionId!==prev.sessionId) tick();
    });
    document.addEventListener("visibilitychange", tick);
    return () => {
      window.clearInterval(timer);
      window.clearTimeout(soon);
      unsubscribe();
      document.removeEventListener("visibilitychange", tick);
    };
  }, [jobs, refresh]);

  function show(job: Automation) {
    post(job.spec, i18n.t("自动化任务") + " · " + job.spec.title, "assistant", { jobId: job.id });
  }

  function capture(text: string, attachments: ExtremeAttachment[], accepted: (owner: string) => void) {
    const store = useExtremeStore.getState();
    const scope = { workspaceId: store.workspaceId ?? "", serverId: store.serverId ?? "", locale: i18n.language };
    const intent = conversationRequest(text, attachments, scope, jobs, store.messages, cards[scope.workspaceId]);
    if (!intent) return false;
    if (hasSecret(text)) {
      store.setNotice(i18n.t("请移除密钥后再创建自动化任务"));
      return true;
    }
    const owner = store.workspaceId ?? store.ensureWorkspace();
    if (!owner || !store.serverId) {
      store.setNotice(i18n.t("请先连接目标服务器"));
      return true;
    }
    scope.workspaceId = owner;
    const preview = intent.preview;
    if (preview) {
      if (!preview.original) preview.spec = { ...preview.spec, workspaceId: owner };
      const last = store.messages[store.messages.length - 1];
      const task = last?.role === "assistant" && last.taskId ? store.tasks[last.taskId] : undefined;
      if (!preview.reference && preview.spec.kind === "deploy" && /这个|上面|刚才|刚刚/.test(text)
          && task?.workspaceId === owner && task.serverId === scope.serverId) {
        const paths = new Set(task.steps.filter(step => step.state === "success" && !step.stale &&
          step.sourceTool === "write_file" && step.remotePath?.endsWith(".html")).map(step => step.remotePath));
        if (paths.size === 1) preview.reference = [...paths][0];
      }
    }
    post(scope, text, "user");
    const summary = preview ? [i18n.t("自动化任务预览"), preview.spec.title, i18n.t("尚未提交")].join(" · ")
      : i18n.t("请选择当前对话中的自动化任务");
    const messageId = post(scope, summary, "assistant", {});
    if (messageId) setCards(prev => ({ ...prev, [owner]: { ...intent, messageId } }));
    accepted(owner);
    return true;
  }

  async function save(input: EditJob, schedule: boolean) {
    let { spec } = input;
    if (schedule) {
      if (!(input.dueAt > Date.now())) throw new Error(i18n.t("请选择将来的执行时间"));
      if (![spec,...spec.additional??[]].every((target)=>useExtremeStore.getState().workspaces.some((w) => w.id === target.workspaceId && w.serverId === target.serverId))) {
        throw new Error(i18n.t("请选择服务器对话"));
      }
      if (spec.kind === "deploy" && spec.source === "file") spec = await bindFile(spec);
    }
    const job = await automationApi.save(spec, input.dueAt, schedule, policy(spec), input.original);
    // Keep an open detail in place, including when rescheduling creates a new job.
    setJobs((rows) => [job, ...rows.filter((row) => row.id !== job.id)]);
    select((current) => current ? job.id : null);
    post(spec, [i18n.t(schedule ? "已计划" : "草稿已保存"), spec.title,
      job.dueAt ? new Date(job.dueAt).toLocaleString() : i18n.t("待设置时间")].join(" · "), "assistant", { jobId: job.id });
    edit(null);
    void refresh();
  }

  async function change(job: Automation, action: "pause" | "delete") {
    await automationApi.change(job, action);
    post(job.spec, [i18n.t(action === "delete" ? "自动化任务已删除" : "已暂停"), job.spec.title].join(" · "),
      "assistant", action === "pause" ? { jobId: job.id } : undefined);
    if (action === "delete") {
      setJobs((rows) => rows.filter((row) => row.id !== job.id));
      select((current) => current === job.id ? null : current);
    }
    await refresh();
  }

  return { jobs, cards, show, error, refresh, editing, edit, save, capture, change, selected, select };
}

export type AutomationController = ReturnType<typeof useAutomations>;
