import { useEffect, useMemo, useRef, useState } from "react";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import type { DraftTextCard } from "../chat-context";
import type { ModelSelection } from "../model-choice";
import type { TaskCardModel } from "../task-view";
import { deployStepOutcome } from "../step-state";
import { isTerminal } from "../task";
import { useOpsLanguage } from "./ops-language";
import type { PromptBarSource, PromptBarCommand } from "@/components/ui/prompt-bar";

type Tab = "tasks" | "tools" | "library" | "history" | "usage";
interface Schedule {
  id: string;
  serverId: string;
  sessionId: string;
  workspaceId: string;
  text: string;
  when: number;
  state: "armed" | "missed" | "sent" | "sending" | "failed";
  selection: ModelSelection;
}
type Favorite = { id: string; text: string };
interface Input {
  busy: boolean;
  visible: boolean;
  draft: string;
  onDraft: (value: string) => void;
  onCard: (card: DraftTextCard) => boolean;
  notify: (text: string) => void;
  resume: (task: TaskCardModel, extra: string) => Promise<void>;
  check: (
    text: string,
    workspaceId: string,
    selection: ModelSelection,
    accepted: () => void,
  ) => Promise<boolean>;
  selection: () => ModelSelection;
}
function readFavorites(key: string): Favorite[] {
  try {
    const rows: unknown = JSON.parse(localStorage.getItem(key) || "[]");
    return Array.isArray(rows)
      ? rows.filter((row) => typeof row?.id === "string" && typeof row.text === "string").slice(0, 60)
      : [];
  } catch {
    return [];
  }
}
function plainMessage(message: ExtremeMessage): ExtremeMessage {
  // Branch only the transcript. No live task IDs, approvals or file ownership.
  return {
    id: crypto.randomUUID(),
    role: message.role,
    text: message.text,
    createdAt: message.createdAt,
    model: message.model,
    local: message.local,
  };
}
export function useTaskTools(input: Input) {
  const l = useOpsLanguage();
  const workspaceId = useExtremeStore((s) => s.workspaceId);
  const serverId = useExtremeStore((s) => s.serverId);
  const sessionId = useExtremeStore((s) => s.sessionId);
  const messages = useExtremeStore((s) => s.messages);
  const attachments = useExtremeStore((s) => s.attachments);
  const tasks = useExtremeStore((s) => s.tasks);
  const [panel, show] = useState<{ owner: string | null; tab: Tab; taskId?: string }>();
  const open = (tab: Tab, taskId?: string) => show({ owner: workspaceId, tab, taskId });
  const close = () => show(undefined);
  const [jobs, setJobs] = useState<Schedule[]>([]);
  const [revision, refresh] = useState(0);
  const key = "bls-ops.task-templates.v1." + (serverId || "local");
  const favorites = useMemo(() => readFavorites(key), [key, revision]);
  const update = (list: Favorite[]) => {
    try {
      localStorage.setItem(key, JSON.stringify(list.slice(0, 60)));
      refresh((n) => n + 1);
    } catch {
      input.notify(l("模板保存失败", "Unable to save template"));
    }
  };
  const save = (text: string) => {
    const value = text.trim();
    if (value) update([{ id: crypto.randomUUID(), text: value }, ...favorites.filter((f) => f.text !== value)]);
  };
  const own = useMemo(
    () =>
      Object.values(tasks)
        .filter((t) => workspaceId && t.workspaceId === workspaceId)
        .sort((a, b) => b.createdAt - a.createdAt),
    [tasks, workspaceId],
  );
  const blocked = input.busy || !workspaceId || !sessionId || !serverId || !input.visible;
  const lock = useRef(false);
  const available = () => {
    const s = useExtremeStore.getState();
    return (
      !blocked &&
      !lock.current &&
      s.active &&
      s.serverId === serverId &&
      s.sessionId === sessionId &&
      s.workspaceId === workspaceId &&
      !s.queuedSends.some((item) => item.workspaceId === workspaceId) &&
      !Object.values(s.tasks).some((task) => task.workspaceId === workspaceId && !isTerminal(task.status))
    );
  };
  async function runCheck(text: string, selection: ModelSelection, accepted: () => void) {
    if (!workspaceId || !available()) return false;
    lock.current = true;
    let released = false;
    try {
      return await input.check(text, workspaceId, selection, () => {
        released = true;
        lock.current = false;
        accepted();
      });
    } catch (error) {
      input.notify(String(error));
      return false;
    } finally {
      if (!released) lock.current = false;
    }
  }
  const schedule = (text: string, when: number) => {
    if (!serverId || !workspaceId || !sessionId || !text.trim() || !(when > Date.now())) {
      input.notify(l("请连接服务器并选择未来时间", "Connect and choose a future time"));
      return;
    }
    const job: Schedule = {
      id: crypto.randomUUID(),
      serverId,
      workspaceId,
      sessionId,
      text: text.trim(),
      state: "armed",
      when,
      selection: input.selection(),
    };
    setJobs((rows) => [...rows, job]);
  };
  const latest = useRef({ jobs, available, runCheck, workspaceId, serverId, sessionId, input });
  useEffect(() => {
    latest.current = { jobs, available, runCheck, workspaceId, serverId, sessionId, input };
  });
  const claimed = useRef(new Set<string>());
  const armed = jobs.some((j) => j.state === "armed");
  useEffect(() => {
    if (!armed) return;
    const timer = window.setInterval(() => {
      const live = latest.current;
      const job = live.jobs.find(
        (j) => j.state === "armed" && j.when <= Date.now() && !claimed.current.has(j.id),
      );
      if (!job) return;
      claimed.current.add(job.id);
      const mark = (state: Schedule["state"]) =>
        setJobs((list) => list.map((j) => (j.id === job.id ? { ...j, state } : j)));
      const model = live.input.selection();
      if (
        Date.now() - job.when > 60000 ||
        job.workspaceId !== live.workspaceId ||
        job.serverId !== live.serverId ||
        job.sessionId !== live.sessionId ||
        !live.available() ||
        model.providerId !== job.selection.providerId ||
        model.model !== job.selection.model
      ) {
        mark("missed");
        return;
      }
      mark("sending");
      let sent = false;
      void live
        .runCheck("[Scheduled read-only check] " + job.text, job.selection, () => {
          sent = true;
          mark("sent");
        })
        .finally(() => {
          if (!sent) mark("failed");
        });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [armed]);
  const guard = (task: TaskCardModel) =>
    task.workspaceId === workspaceId &&
    (task.serverId ? task.serverId === serverId : task.sessionId === sessionId) &&
    available();
  const actions = {
    blocked,
    details: (task: TaskCardModel) => open("tools", task.id),
    verify: (task: TaskCardModel) => {
      if (!guard(task))
        return input.notify(
          l("请确认原服务器已连接且任务空闲", "Check the original connection and task state"),
        );
      const targets = task.steps.filter(
        (s) =>
          !s.stale &&
          s.category !== "internal" &&
          deployStepOutcome(s) === "success" &&
          (s.risk === "write" || s.risk === "danger" || (task.kind === "deploy" && s.kind !== "verify")),
      );
      if (
        !targets.length ||
        targets.some(
          (s) =>
            (s.serverId && s.serverId !== serverId) ||
            (!s.serverId &&
              ((s.sessionId && s.sessionId !== task.sessionId) || (s.server && s.server !== task.server))),
        )
      ) {
        return input.notify(l("请分别在原服务器核验变更", "Verify each target on its original server"));
      }
      const prompt = l(
        "只读核验以下已执行操作的实际结果，逐项给出依据，目标不明确时标记未核实。禁止重复执行。",
        "Verify these completed operations read-only. Cite evidence for each, mark ambiguous targets unverified and do not repeat operations.",
      );
      const changes = targets.map((s) => ({
        operation: s.title,
        target: s.remotePath || s.command || s.detail,
      }));
      close();
      void runCheck(
        prompt + "\n" + JSON.stringify({ task: task.id, goal: task.goal, changes }),
        input.selection(),
        () => {},
      );
    },
    resume: (task: TaskCardModel) => {
      if (!guard(task)) return input.notify(l("请在原对话空闲后继续", "Resume in the original idle chat"));
      const failed = [...task.steps]
        .reverse()
        .find((s) => s.category !== "internal" && deployStepOutcome(s) === "failed");
      close();
      void input.resume(
        task,
        l(
          "先只读核对已完成的步骤，从失败处继续，避免重复变更。",
          "Check completed steps read-only and resume at the failure. Avoid repeating changes.",
        ) + (failed ? " " + failed.id + " · " + failed.title : ""),
      );
    },
  };
  function branch(index: number) {
    const state = useExtremeStore.getState();
    if (blocked || !available() || !messages[index]) {
      input.notify(l("请等待当前对话空闲", "Wait for this chat to become idle"));
      return;
    }
    const transcript = messages
      .slice(0, index + 1)
      .filter((m) => m.text.trim())
      .map(plainMessage);
    if (!transcript.length) return;
    state.addWorkspace([]);
    const fresh = useExtremeStore.getState();
    if (!fresh.workspaceId || fresh.workspaceId === workspaceId || fresh.serverId !== serverId) return;
    fresh.setMessages(transcript);
    fresh.renameWorkspace(fresh.workspaceId, l("分支 · ", "Branch · ") + transcript[0].text.slice(0, 42));
    close();
  }
  const sources = useMemo(() => {
    const sources: PromptBarSource[] = [];
    const add = (key: string, name: string, description: string, text: string) => {
      sources.push({
        key,
        name: name.slice(0, 54),
        description,
        action: () => {
          if (workspaceId === useExtremeStore.getState().workspaceId)
            input.onCard({ kind: "quote", id: crypto.randomUUID(), text });
        },
      });
    };
    for (const a of attachments.filter((a) => a.remotePath && a.uploadState !== "cleaned").slice(-20)) {
      add(
        "file-" + a.id,
        a.name,
        l("远程文件路径", "Remote file path"),
        JSON.stringify({ file: a.remotePath, serverId }),
      );
    }
    const seen = new Set<string>();
    for (let i = messages.length - 1; i >= 0 && seen.size < 30; i--) {
      for (const part of messages[i].parts ?? []) {
        if (part.kind !== "service-list") continue;
        for (const item of part.list.items) {
          if (
            seen.has(item.serviceId) ||
            seen.size >= 30 ||
            (item.serverId ? item.serverId !== serverId : item.sessionId !== sessionId)
          )
            continue;
          seen.add(item.serviceId);
          add(
            "service-" + item.serviceId,
            item.name,
            l("服务快照", "Service snapshot"),
            JSON.stringify({
              service: item.name,
              server: item.serverName,
              observedAt: item.verifiedAt,
              status: item.statusText,
              kind: item.kind,
              serviceId: item.serviceId,
              paths: item.configPaths?.slice(0, 5),
            }),
          );
        }
      }
    }
    for (const task of own.filter((t) => isTerminal(t.status) && t.result).slice(0, 12)) {
      add(
        "result-" + task.id,
        task.goal || task.title,
        l("历史结果", "Historical result"),
        JSON.stringify({
          task: task.id,
          server: task.server,
          time: task.updatedAt,
          result: task.result.slice(0, 1200),
        }),
      );
    }
    return sources;
  }, [messages, attachments, workspaceId, sessionId, serverId, own, input.onCard, l]);
  const commands: PromptBarCommand[] = [
    { key: "tasks", name: l("任务总览", "Task overview"), action: () => open("tasks") },
    { key: "tools", name: l("工具调用记录", "Tool activity"), action: () => open("tools") },
    { key: "schedule", name: l("定时与模板", "Schedules and templates"), action: () => open("library") },
    { key: "branch", name: l("对话版本与分支", "Chat versions and branches"), action: () => open("history") },
    { key: "usage", name: l("模型用量", "Model usage"), action: () => open("usage") },
  ];
  return {
    panel: panel?.owner === workspaceId && input.visible ? panel : undefined,
    open,
    close,
    actions,
    own,
    workspaceId,
    serverId,
    messages,
    blocked,
    sources,
    commands,
    branch,
    save,
    favorites,
    remove: (id: string) => update(favorites.filter((f) => f.id !== id)),
    insert: (text: string) => {
      input.onDraft([useExtremeStore.getState().draft, text].filter(Boolean).join("\n"));
      close();
    },
    schedule,
    jobs: jobs.filter((job) => job.workspaceId === workspaceId && job.serverId === serverId),
    cancel: (id: string) => {
      claimed.current.add(id);
      setJobs((rows) => rows.filter((j) => j.id !== id));
    },
    draft: input.draft,
  };
}
export type TaskTools = ReturnType<typeof useTaskTools>;
