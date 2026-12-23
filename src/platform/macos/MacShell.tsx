import { assistantDecision } from "./approvals";
import { terminalPanelEvent } from "./terminal";
import { printSnapshot } from "./desktop";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { applyToolChoice } from "./work";
import { watchFind, findEvent } from "./find";
import { useActivityStore } from "@/stores/activity-store";
import { selectSegment, sizeSegment } from "./segments";
import { watchTransfers } from "./transfers";
import { selectionAction } from "./selection-bubble";
import { accentText } from "./appearance";
import { drainLinks, navigateMac, prepareNavigation, useMacKeys, useMacNavigation } from "./navigation";
import { noticeAction } from "./notices";
import { receiveDrop } from "./finder";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { useThemeMode } from "@/hooks/use-theme";
import { useLocale } from "@/i18n/use-locale";
import { useWindowTransparency } from "@/lib/window-material";
import { connectedSessionFor } from "@/workbench/views/terminal/extreme-core/enter-extreme";
import { hasContextSidebar } from "@/workbench/module-server-sidebar";
import { pushToast } from "@/components/ui/toast";
import { native, deliver, goWork, menuEvent } from "./bridge";
import { updateMonitor } from "./monitor";
import { watchLayout } from "./layout";
import { externalSearch, monitorSearch, registerActions, searchEvent } from "./search";
import type { PaletteAction } from "@/workbench/command-palette";
import type { NavModule } from "@/workbench/types";
import "./mac.css";

const GO_MODULES = new Set<NavModule>(["ssh", "services", "logs", "database", "projects"]);

export function MacShell({ actions }: { actions: PaletteAction[] }) {
  const [listening, setListening] = useState(false);
  const edited = useActivityStore(s => Object.values(s.tickets).some(ticket => ticket.kind === "editor"));
  const [ready, setReady] = useState(false);
  const keys = useMacKeys();
  useMacNavigation(ready);
  const [pin, setPin] = useState(false);
  const permission = useExtremePermissionsStore(s => s.defaultMode);
  const memory = useExtremeSettingsStore(s => s.memoryEnabled);
  const notify = useExtremeSettingsStore((s) => s.notifications.enabled);
  const [theme, setTheme] = useThemeMode();
  const [glass, setGlass] = useWindowTransparency();
  const { locale, locales, setLocale } = useLocale();
  const work = useExtremeStore((s) => s.active);
  const hasPanel = useExtremeStore((s) => Boolean(s.workspaceId) && s.active);
  const panel = useExtremeStore((s) => s.paneView !== "hidden");
  const module = useWorkbenchStore((s) => s.activeModule);
  const opsCollapsed = useWorkbenchStore((s) => s.sidebarCollapsed);
  const workCollapsed = useExtremeStore((s) => s.railCollapsed);
  const collapsed = work ? workCollapsed : opsCollapsed;
  const hasSide = work || hasContextSidebar(module);
  const zh = locale.startsWith("zh");
  const handle = useRef<(value: string) => void>(() => {});
  useEffect(watchFind, []);
  handle.current = (value) => {
    if (value.startsWith("findQuery:") || value.startsWith("findClose:")) return findEvent(value);
    const [key, arg, motion, accent] = value.split(":");
    const ops = useWorkbenchStore.getState(),
      chat = useExtremeStore.getState();
    const enter = () => {
      if (!chat.active) chat.openExtremeMode(connectedSessionFor);
    };
    const exit = () => {
      if (chat.active) chat.exit();
    };
    if (
      [
        "search",
        "work",
        "ops",
        "chat",
        "new",
        "security",
        "automations",
        "settings",
        "history",
        "ssh",
        "go",
        "monitor",
        "sidebar",
        "panel",
      ].includes(key)
    ) {
      if (!prepareNavigation(key)) return;
    }
    switch (key) {
      case "appearance": {
        const root = document.documentElement;
        root.dataset.macGlass = arg;
        root.dataset.macMotion = motion === "1" ? "0" : "1";
        root.style.setProperty("--mac-accent", accent);
        root.style.setProperty("--mac-on-accent", accentText(accent));
        window.dispatchEvent(new Event("ops-appearance"));
        break;
      }
      case "selection":
        selectionAction(arg, motion);
        break;
      case "reply":
        deliver(value.slice(6));
        break;
      case "authFailed":
        pushToast(zh ? "身份验证未通过，设置未更改" : "Verification failed. Settings unchanged.", "info");
        break;
      case "drop":
      case "dragEnd":
        void receiveDrop(arg, key === "drop" ? value.slice(6 + arg.length) : undefined);
        break;
      case "review":
        assistantDecision(arg,motion);
        break;
      case "notice":
        noticeAction(arg, motion);
        break;
      case "links":
        void drainLinks();
        break;
      case "create":
      case "closeTab":
      case "back":
      case "forward":
      case "swipe":
        navigateMac(key, [arg, motion, accent]);
        break;
      case "work":
        enter();
        break;
      case "ops":
        exit();
        break;
      case "new":
      case "chat":
        enter();
        goWork("new-task");
        break;
      case "search":
        if (chat.active) chat.setChatSearchOpen(true);
        else ops.setCommandPaletteOpen(true);
        break;
      case "settings":
        void native("preferences");
        break;
      case "tool":
        applyToolChoice(arg, motion === "1");
        break;
      case "permission":
        if (arg === "readonly" || arg === "ask" || arg === "full")
          useExtremePermissionsStore.getState().setDefaultMode(arg);
        break;
      case "memory": {
        const store = useExtremeSettingsStore.getState();
        store.update({memoryEnabled: !store.memoryEnabled});
        break;
      }
      case "terminalFont":
      case "terminalColor":
        void native(key);
        break;
      case "color":
      case "font":
      case "resetTerminal":
        terminalPanelEvent(key, value.slice(key.length+1));
        break;
      case "print":
        if (prepareNavigation(key)) void printSnapshot(zh);
        break;
      case "inspect":
      case "globalSearch":
        if (prepareNavigation(key)) externalSearch(key === "globalSearch",key === "inspect" ? value.slice(8) : "");
        break;
      case "advanced":
        if (!prepareNavigation(key)) break;
        if (arg === "permissions" || arg === "memory" || arg === "mcp") {
          enter();
          goWork(arg);
          break;
        }
        if (chat.active) goWork("settings");
        else ops.openModuleTab("settings");
        break;
      case "security":
      case "automations":
        enter();
        goWork(key);
        break;
      case "ssh":
        exit();
        ops.openTab({ id: crypto.randomUUID(), type: "terminal", title: zh ? "新建终端" : "New Terminal" });
        break;
      case "go":
        if (GO_MODULES.has(arg as NavModule)) {
          exit();
          ops.openModuleTab(arg as NavModule);
        }
        break;
      case "monitor":
        monitorSearch();
        break;
      case "history":
        enter();
        chat.setHistoryOpen(true);
        break;
      case "pin":
        setPin(arg === "on");
        break;
      case "panel":
        if (chat.active && chat.workspaceId) chat.requestPaneToggle();
        break;
      case "sidebar":
        if (chat.active) {
          chat.setRailCollapsed(!chat.railCollapsed);
        } else if (hasContextSidebar(ops.activeModule))
          ops.setSidebarCollapsed(!ops.sidebarCollapsed);
        break;
      case "theme":
        if (arg === "light" || arg === "dark" || arg === "system") setTheme(arg);
        break;
      case "glass":
        setGlass(!glass);
        break;
      case "language": {
        const lang = locales.find((l) => l.code === arg);
        if (lang) setLocale(lang.code);
        break;
      }
      case "share": {
        const text = window.getSelection()?.toString();
        if (text) void native("share", { text });
        else pushToast(zh ? "请先选择要共享的文字" : "Select text to share first", "info");
        break;
      }
      case "notify": {
        const settings = useExtremeSettingsStore.getState();
        settings.setNotification({ enabled: !settings.notifications.enabled });
        break;
      }
      case "segmentSize":
        sizeSegment(arg, motion, accent);
        break;
      case "segment":
        selectSegment(arg, motion);
        break;
      case "context":
      case "contextEnd":
        menuEvent(value);
        break;
      case "files":
      case "alert":
        deliver(value.slice(key.length + 1));
        break;
      default:
        searchEvent(value);
    }
  };
  useEffect(() => {
    registerActions(actions);
  }, [actions]);
  useEffect(() => {
    let active = true;
    const subscription = listen<string>("ops-mac-action", (event) => handle.current(event.payload), {
      target: { kind: "Webview", label: "main" },
    });
    void subscription
      .then(() => {
        if (active) setListening(true);
      })
      .catch(() => {});
    return () => {
      active = false;
      void subscription.then((stop) => stop()).catch(() => {});
    };
  }, []);
  useEffect(() => {
    if (!listening) return;
    void native("state", {
      edited, memory, permission,
      work,
      keys: keys.split(""),
      theme,
      glass,
      pin,
      notify,
      language: locale,
      languages: locales.map((l) => [l.code, l.native]),
      panel: hasPanel && panel,
      hasPanel,
      hasSide,
      sidebar: !collapsed,
    }).then(setReady);
  }, [listening, memory, permission, edited, work, keys, theme, glass, pin, notify, locale, locales, panel, hasPanel, hasSide, collapsed]);
  useEffect(() => {
    if (!ready) return;
    document.documentElement.dataset.opsMac = "ready";
    window.dispatchEvent(new Event("ops-mac-ready"));
    const close = watchLayout();
    return () => {
      close();
      delete document.documentElement.dataset.opsMac;
    };
  }, [ready]);
  useEffect(() => {
    if (!ready) return;
    const stop = watchTransfers(zh);
    void updateMonitor(zh);
    const timer = window.setInterval(() => void updateMonitor(zh), 5000);
    return () => { stop(); clearInterval(timer); };
  }, [ready, zh]);
  return null;
}
