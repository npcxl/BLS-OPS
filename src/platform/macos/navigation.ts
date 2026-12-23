import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { hasOpenOverlay, topOverlayLayer } from "@/components/ui/overlay";
import { pushToast } from "@/components/ui/toast";
import { useDatabaseStore } from "@/stores/database-store";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { useShortcutBindings } from "@/stores/shortcut-store";
import type { WorkbenchPane } from "@/workbench/types";
import { listenForFeedback } from "@/workbench/views/terminal/extreme-core/operation-feedback";
import { goWork, native, nativeReady, onMac, request } from "./bridge";
import { i18n } from "@/i18n";

const zh = () => i18n.language.startsWith("zh");
function focused(root: WorkbenchPane, id: string | null): WorkbenchPane | undefined {
  if (root.id === id) return root;
  for (const child of root.children ?? []) {
    const match = focused(child, id);
    if (match) return match;
  }
}
function currentTab() {
  const ops = useWorkbenchStore.getState();
  const pane = focused(ops.rootPane, ops.focusedPaneId);
  return pane?.tabs.find(t => t.id === pane.activeTabId);
}
function currentLocation() {
  const work = useExtremeStore.getState();
  return work.active ? (work.workspaceId && "work:" + work.workspaceId) : (currentTab()?.id && "ops:" + currentTab()?.id);
}
function locate(root: WorkbenchPane, tab: string): WorkbenchPane | undefined {
  if (root.tabs.some(t => t.id === tab)) return root;
  for (const child of root.children ?? []) {
    const match = locate(child, tab);
    if (match) return match;
  }
}
const history: string[] = [];
let cursor = -1;
function move(step: number) {
  const work = useExtremeStore.getState(), ops = useWorkbenchStore.getState();
  for (let i = cursor + step; i >= 0 && i < history.length; i += step) {
    const entry = history[i];
    if (entry.startsWith("work:") !== work.active) continue;
    const id = entry.slice(entry.indexOf(":") + 1);
    if (work.active) {
      if (!work.workspaces.some(w => w.id === id)) continue;
      cursor = i;
      goWork("chat", id);
    } else {
      const pane = locate(ops.rootPane, id);
      if (!pane) continue;
      cursor = i;
      ops.focusPane(pane.id);
      ops.setActiveTab(pane.id, id);
    }
    return;
  }
}

export function useMacKeys() {
  const bindings = useShortcutBindings();
  return [",", "n", "w", "[", "]", "p"].filter(key =>
    key === "w" ? bindings.close_tab === "ctrl+w" : !Object.values(bindings).includes("ctrl+" + key),
  ).join("");
}

export function useMacNavigation(ready: boolean) {
  const active = useExtremeStore(s => s.active);
  const workspace = useExtremeStore(s => s.workspaceId);
  const server = useExtremeStore(s => s.server);
  const profile = useExtremeStore(s => s.workspaces.find(w => w.id === s.workspaceId)?.databaseProfileId);
  const tab = useWorkbenchStore(s => {
    const pane = focused(s.rootPane, s.focusedPaneId);
    return pane?.tabs.find(t => t.id === pane.activeTabId);
  });
  const db = useDatabaseStore(s => s.profiles.find(p => p.id === (active ? profile : tab?.profileId)));
  const saved = useDomainStore(s => s.servers.find(r => r.id === tab?.serverId));
  const remoteHost = useExtremeStore(s => s.workspaces.find(w => w.id === s.workspaceId)?.host);
  const subtitle = active ? remoteHost : tab?.subtitle;
  const title = db?.name || (active ? server : saved?.name || tab?.title);
  useEffect(() => {
    if (ready) void native("caption", { title: title?.slice(0, 60) || "", subtitle: subtitle?.slice(0,80) || "" });
  }, [ready, title, subtitle]);
  useEffect(() => {
    if (!ready) return;
    const key = currentLocation();
    if (!key || history[cursor] === key) return;
    history.splice(cursor + 1, Infinity, key);
    if (history.length > 80) history.shift();
    cursor = history.length - 1;
  }, [ready, active, workspace, tab?.id]);
  useEffect(() => {
    if (!ready) return;
    void drainLinks();
    let last = -Infinity;
    return listenForFeedback(status => {
      if (!["accepted", "done", "failed"].includes(status) || performance.now() - last < 350) return;
      last = performance.now();
      void native("haptic");
    });
  }, [ready]);
}

export function useMacCloseTab(close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!onMac()) return;
    const handler = () => latest.current();
    window.addEventListener("ops-close-work-tab", handler);
    return () => window.removeEventListener("ops-close-work-tab", handler);
  }, []);
}

export function prepareNavigation(key: string) {
  // Preserve modal forms, approvals and any confirmation nested inside history.
  if (document.querySelector('[aria-modal="true"]:not([data-toolbar-transient])')) return false;
  const chat = useExtremeStore.getState();
  const ops = useWorkbenchStore.getState();
  if (chat.chatSearchOpen && (key !== "search" || !chat.active)) chat.setChatSearchOpen(false);
  if (ops.commandPaletteOpen && (key !== "search" || chat.active)) ops.setCommandPaletteOpen(false);
  if (chat.historyOpen && key !== "history") chat.setHistoryOpen(false);
  const overlay = topOverlayLayer();
  if (overlay && /^(select|engine-select|menu|open-tabs|workspace-open-tabs)-/.test(overlay)) {
    // AppKit toolbar clicks never reach the WebView's outside-click handlers.
    document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  }
  return true;
}

export function navigateMac(key: string, args: string[]) {
  const work = useExtremeStore.getState(), ops = useWorkbenchStore.getState();
  if (hasOpenOverlay() || work.chatSearchOpen || ops.commandPaletteOpen) return;
  if (key === "create") {
    if (work.active) goWork("new-task");
    else ops.openTab({ id: crypto.randomUUID(), type: "terminal", title: zh() ? "新建终端" : "New Terminal" });
  } else if (key === "closeTab") {
    if (work.active) {
      if (work.paneView !== "hidden") window.dispatchEvent(new Event("ops-close-work-tab"));
    } else {
      const tab = currentTab();
      if (tab && ops.focusedPaneId) ops.closeTab(ops.focusedPaneId, tab.id);
    }
  } else {
    const swipe = key === "swipe";
    const step = swipe ? Number(args[0]) : key === "back" ? -1 : 1;
    if (step !== 1 && step !== -1) return;
    const node = swipe ? document.elementFromPoint(Number(args[1]), Number(args[2])) : document.activeElement;
    if (node?.closest(".xterm, .cm-editor, .monaco-editor, input, textarea, [contenteditable=true]")) return;
    if (swipe) {
      for (let el = node; el && el !== document.body; el = el.parentElement) {
        if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)) return;
      }
    }
    const file = node?.closest("[data-mac-files]");
    if (file) {
      file.dispatchEvent(new CustomEvent("ops-file-history", { detail: step }));
      return;
    }
    const tools = node?.closest("[data-extreme-right-pane]");
    if (tools) {
      if (step < 0) tools.querySelector<HTMLButtonElement>("[data-mac-service-back]")?.click();
      return;
    }
    if (work.active && document.querySelector('.extreme-core-row[data-managing="true"]')) {
      if (step < 0) goWork("home");
      return;
    }
    if (!swipe) move(step);
  }
}

export async function verifySensitive() {
  if (!onMac()) return true;
  const ok = (await request("verify")) === "ok";
  if (!ok) pushToast(zh() ? "身份验证未通过，操作已取消" : "Verification failed. Action cancelled.", "info");
  return ok;
}

export function parseLink(raw: string) {
  const match = /^blsops:\/\/(server|db)\/([^/?#]+)$/i.exec(raw);
  if (!match || raw.length > 1024) return;
  try {
    const name = decodeURIComponent(match[2]);
    if (!name.trim() || /[\\/\x00-\x1f\x7f]/.test(name) || name === "." || name === "..") return;
    return { kind: match[1].toLowerCase(), name };
  } catch { return; }
}
let processing = false;
export async function drainLinks() {
  if (processing || !nativeReady()) return;
  processing = true;
  try {
    for (;;) {
      const raw = await invoke<string | null>("mac_next_link");
      if (!raw) break;
      const link = parseLink(raw);
      if (!link) continue;
      const db = useDatabaseStore.getState();
      if (link.kind === "db" && !db.profiles.length && !db.loadingProfiles) await db.refreshProfiles();
      const matches = () => (link.kind === "db" ? useDatabaseStore.getState().profiles : useDomainStore.getState().servers)
        .filter(p => p.name === link.name);
      for (let wait = 0; !matches().length && wait < 20; wait++) await new Promise(r => setTimeout(r, 250));
      const targets = matches();
      if (targets.length !== 1 || hasOpenOverlay()) {
        pushToast(zh() ? "请关闭弹窗并检查连接名称是否存在且唯一" : "Close dialogs and check that the connection name is unique.", "info");
        continue;
      }
      const item = targets[0];
      const { confirm } = await import("@tauri-apps/plugin-dialog");
      const destination = item.name + "\n" + item.host + ":" + item.port;
      if (!(await confirm((zh() ? "打开已保存的连接？" : "Open saved connection?") + "\n" + destination,
        { title: link.kind === "db" ? "Database" : "SSH" }))) continue;
      const fresh = matches();
      if (fresh.length !== 1 || fresh[0] !== item || hasOpenOverlay()) continue;
      const ops = useWorkbenchStore.getState();
      if (useExtremeStore.getState().active) useExtremeStore.getState().exit();
      if (link.kind === "db") ops.openDatabaseTab(item);
      else ops.openOrFocusServerTab({ id: crypto.randomUUID(), type: "terminal", title: item.name,
        subtitle: item.host + ":" + item.port, serverId: item.id, sessionId: crypto.randomUUID() });
    }
  } catch {
    pushToast(zh() ? "外部连接入口不可用" : "External links are unavailable", "info");
  } finally { processing = false; }
}

// Give feedback only when crossing the existing minimum or aligning the two panes.
export function alignSplit(width: number, pane: HTMLElement | null) {
  if (!nativeReady() || !pane || pane.dataset.paneView !== "split" || pane.hasAttribute("data-pane-overlay")) return width;
  if (Math.abs(width - 360) <= 5) return 360;
  const half = Math.round((pane.parentElement?.clientWidth || 0) / 2);
  return half > 300 && Math.abs(width - half) <= 4 ? half : width;
}
export function alignmentFeedback() {
  if (nativeReady()) void native("haptic", { align: true });
}
