import { useDatabaseStore } from "@/stores/database-store";
import { useEffect, useRef, useState } from "react";
import type { PaletteAction } from "@/workbench/command-palette";
import { native, nativeReady, workIndex, goWork } from "./bridge";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { useSettingsNavigation } from "@/workbench/settings-navigation";
import { connectedSessionFor } from "@/workbench/views/terminal/extreme-core/enter-extreme";
import { i18n } from "@/i18n";

let actions: PaletteAction[] = [];
let monitorOnly = false;
let external: {global:boolean; query:string} | undefined;
export function externalSearch(global: boolean, query = "") {
  if (session || useWorkbenchStore.getState().commandPaletteOpen) return;
  external = {global,query};
  const chat = useExtremeStore.getState();
  if (chat.active) chat.setChatSearchOpen(true);
  else useWorkbenchStore.getState().setCommandPaletteOpen(true);
}
export function monitorSearch() {
  const ops = useWorkbenchStore.getState();
  if (session) {
    session.monitorAfterClose();
    return;
  }
  if (!ops.commandPaletteOpen) {
    monitorOnly = true;
    ops.setCommandPaletteOpen(true);
  }
}
export function registerActions(next: PaletteAction[]) {
  actions = next;
}
export type Finder = (term: string) => PaletteAction[];
let session: {
  token: string;
  query: (value: string, revision: number) => void;
  dismiss: () => void;
  monitorAfterClose: () => void;
  pick: (key: string) => void;
} | null = null;
export function searchEvent(event: string) {
  const [kind, token, ...parts] = event.split(":");
  if (!session || token !== session.token) return;
  if (kind === "query") {
    const revision = Number(parts.shift());
    session.query(parts.join(":"), revision);
  } else if (kind === "pick") session.pick(parts.join(":"));
  else if (kind === "dismiss") session.dismiss();
}

function extras() {
  const zh = i18n.language.startsWith("zh");
  const work = useExtremeStore.getState();
  const list: PaletteAction[] = [];
  const navigate = (page: string, id?: string) => {
    if (!useExtremeStore.getState().active) work.openExtremeMode(connectedSessionFor);
    goWork(page, id);
  };
  for (const [page, title] of [
    ["security", zh ? "安全中心" : "Security Center"],
    ["automations", zh ? "自动化任务" : "Automations"],
    ["new-task", zh ? "新建任务" : "New task"],
  ]) {
    list.push({ id: "work-" + page, title, category: "Work", onSelect: () => navigate(page) });
  }
  for (const job of workIndex.jobs)
    list.push({
      id: "job-" + job.id,
      title: job.title,
      category: zh ? "自动化" : "Automation",
      onSelect: () => navigate("automations", job.id),
    });
  for (const task of Object.values(work.tasks)) {
    if (!task.workspaceId || !work.workspaces.some((w) => w.id === task.workspaceId)) continue;
    list.push({
      id: "task-" + task.id,
      title: task.title,
      category: zh ? "任务" : "Tasks",
      onSelect: () => navigate("task", task.id),
    });
  }
  if (!work.active)
    for (const w of work.workspaces) {
      list.push({
        id: "chat-" + w.id,
        title: w.title || w.server,
        category: zh ? "对话" : "Chats",
        onSelect: () => navigate("chat", w.id),
      });
    }
  const ops = useWorkbenchStore.getState();
  function walk(pane: typeof ops.rootPane) {
    for (const tab of pane.tabs)
      list.push({
        id: "tab-" + tab.id,
        title: tab.title,
        category: zh ? "标签页" : "Tabs",
        onSelect: () => {
          if (useExtremeStore.getState().active) work.exit();
          ops.focusPane(pane.id);
          ops.setActiveTab(pane.id, tab.id);
        },
      });
    pane.children?.forEach(walk);
  }
  walk(ops.rootPane);
  for (const profile of useDatabaseStore.getState().profiles) {
    list.push({
      id: "db-" + profile.id,
      title: profile.name,
      category: zh ? "数据库" : "Database",
      onSelect: () => {
        if (useExtremeStore.getState().active) work.exit();
        ops.openDatabaseTab({ id: profile.id, name: profile.name, host: profile.host, port: profile.port });
      },
    });
  }
  for (const [key, title] of [
    ["general", "通用"],
    ["terminal", "终端"],
    ["security", "安全"],
    ["data", "数据"],
    ["updates", "更新"],
    ["about", "关于"],
  ] as const) {
    list.push({
      id: "settings-" + key,
      title: zh ? title : key,
      category: zh ? "设置" : "Settings",
      onSelect: () => {
        if (useExtremeStore.getState().active) work.exit();
        useSettingsNavigation.getState().setCategory(key);
        ops.openModuleTab("settings");
      },
    });
  }
  return list;
}

// Only labels cross IPC. Queries that match chat messages still resolve through
// ChatSearch's existing workspace + message locator, never via an agent call.
export function useNativeSearch(open: boolean, close: () => void, find?: Finder) {
  const callbacks = useRef({ close, find });
  callbacks.current = { close, find };
  const [failed, setFailed] = useState(false);
  const enabled = open && nativeReady() && !failed;
  useEffect(() => {
    if (!open) setFailed(false);
    if (!enabled) return;
    const token = crypto.randomUUID();
    const focus = document.activeElement;
    let picked = false;
    let reopenMonitor = false;
    const monitoring = monitorOnly;
    monitorOnly = false;
    const base = [...actions, ...extras()];
    let hits = new Map<string, PaletteAction>();
    function rows(query: string) {
      const term = query.trim().toLowerCase();
      const chats = callbacks.current.find?.(term) ?? [];
      const records =
        monitoring && !term ? base.filter((r) => r.id.startsWith("monitor-")) : [...chats, ...base];
      const next = new Map<string, PaletteAction>();
      const result = records.map((r, n) => {
        next.set(r.id, r);
        return {
          id: r.id,
          title: r.title,
          category: r.category,
          matched: !(monitoring && !term) && n < chats.length,
          match: [r.title, r.category, r.description, ...(r.keywords ?? [])].join(" ").toLowerCase(),
        };
      });
      hits = next;
      return result;
    }
    let timer: number | undefined;
    let latest = 0;
    const owner = {
      token,
      query: (query: string, revision: number) => {
        if (revision <= latest) return;
        latest = revision;
        window.clearTimeout(timer);
        timer = window.setTimeout(() => {
          if (session === owner) void native("results", { token, revision, query, rows: rows(query) });
        }, 45);
      },
      pick: (key: string) => {
        if (picked) return;
        const hit = hits.get(key);
        if (hit) {
          picked = true;
          callbacks.current.close();
          hit.onSelect();
        }
      },
      monitorAfterClose: () => {
        reopenMonitor = true;
        callbacks.current.close();
      },
      dismiss: () => {
        if (picked) return;
        callbacks.current.close();
        if (focus instanceof HTMLElement && focus.isConnected) focus.focus({ preventScroll: true });
      },
    };
    session = owner;
    const launch = external;
    external = undefined;
    void native("search", { token, ...launch, rows: rows("") }).then((ok) => {
      if (!ok && session === owner) setFailed(true);
    });
    return () => {
      window.clearTimeout(timer);
      void native("dismiss", { token });
      if (session === owner) {
        session = null;
        if (reopenMonitor) queueMicrotask(() => {
          if (!session) monitorSearch();
        });
      }
    };
  }, [enabled, open]);
  return enabled;
}
