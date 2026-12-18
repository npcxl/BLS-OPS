import { useCallback, useEffect, useRef, useState } from "react";
import { automationApi, type Automation, type AutomationSpec } from "@/api/work-automation";
import { i18n } from "@/i18n";
import { effectivePermission, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useExtremeStore, type ExtremeAttachment } from "@/stores/extreme-store";
import { stageWorkspaceAttachment, verifyStagedAttachment } from "../attachments/staging";
import { automationRequest, emptySpec } from "./request";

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

function post(spec: AutomationSpec, text: string, role: "user" | "assistant" = "assistant") {
  const store = useExtremeStore.getState();
  if (store.workspaces.some((w) => w.id === spec.workspaceId && w.serverId === spec.serverId)) {
    store.pushMessageTo(spec.workspaceId, { id: crypto.randomUUID(), role, local: true, text });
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
  const capturing = useRef(new Set<string>());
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
              + "\n\n" + finished.result);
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

  function capture(text: string, attachments: ExtremeAttachment[], accepted: (owner: string) => void) {
    const intent = automationRequest(text, attachments);
    if (!intent) return false;
    const store = useExtremeStore.getState();
    const owner = store.workspaceId ?? store.ensureWorkspace();
    if (!owner || !store.serverId) {
      store.setNotice(i18n.t("请先连接目标服务器"));
      return true;
    }
    if (capturing.current.has(owner)) return true;
    if (/(?:https?:\/\/[^\s/]+@|(?:token|password|api[_-]?key|密码)\s*[:=：]|-----BEGIN .*PRIVATE KEY)/i.test(text)) {
      store.setNotice(i18n.t("请移除密钥后再创建自动化任务"));
      return true;
    }
    capturing.current.add(owner);
    const spec = { ...emptySpec(owner, store.serverId, i18n.language), ...intent.patch };
    void automationApi.save(spec, intent.dueAt, false, policy(spec)).then((job) => {
      post(spec, text, "user");
      post(spec, i18n.t("已加入自动化任务，确认时间和执行条件后才会运行。"));
      accepted(owner);
      if (useExtremeStore.getState().workspaceId === owner) edit({ spec, dueAt: job.dueAt, original: job });
      void refresh();
    }).catch((cause) => {
      store.setNotice(i18n.t("未创建自动化任务") + " · " + String(cause));
    }).finally(() => capturing.current.delete(owner));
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
    if (schedule) post(spec, [i18n.t("已计划"), spec.title, new Date(job.dueAt).toLocaleString()].join(" · "));
    edit(null);
    void refresh();
  }

  async function change(job: Automation, action: "pause" | "delete") {
    await automationApi.change(job, action);
    if (action === "delete") {
      setJobs((rows) => rows.filter((row) => row.id !== job.id));
      select((current) => current === job.id ? null : current);
    }
    await refresh();
  }

  return { jobs, error, refresh, editing, edit, save, capture, change, selected, select };
}

export type AutomationController = ReturnType<typeof useAutomations>;
