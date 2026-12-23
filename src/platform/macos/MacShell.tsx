import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { useThemeMode } from "@/hooks/use-theme";
import { useLocale } from "@/i18n/use-locale";
import { useWindowTransparency } from "@/lib/window-material";
import { connectedSessionFor } from "@/workbench/views/terminal/extreme-core/enter-extreme";
import { hasContextSidebar } from "@/workbench/module-server-sidebar";
import { hasOpenOverlay } from "@/components/ui/overlay";
import { pushToast } from "@/components/ui/toast";
import { native, deliver, goWork, menuEvent, preferences } from "./bridge";
import { updateMonitor } from "./monitor";
import { watchLayout } from "./layout";
import { monitorSearch, registerActions, searchEvent } from "./search";
import type { PaletteAction } from "@/workbench/command-palette";
import "./mac.css";

export function MacShell({ actions }: { actions: PaletteAction[] }) {
  const [listening, setListening] = useState(false);
  const [ready, setReady] = useState(false);
  const [pin, setPin] = useState(false);
  const [notify, setNotify] = useState(false);
  const [theme, setTheme] = useThemeMode();
  const [glass, setGlass] = useWindowTransparency();
  const { locale, locales, setLocale } = useLocale();
  const work = useExtremeStore((s) => s.active);
  const hasPanel = useExtremeStore((s) => Boolean(s.workspaceId) && s.active);
  const panel = useExtremeStore((s) => s.paneView !== "hidden");
  const module = useWorkbenchStore((s) => s.activeModule);
  const collapsed = useWorkbenchStore((s) => s.sidebarCollapsed);
  const opsTitle = useWorkbenchStore((s) => {
    const findLeaf = (pane: typeof s.rootPane): typeof s.rootPane | null => {
      if (!pane.children?.length) return pane.id === s.focusedPaneId ? pane : null;
      for (const child of pane.children) {
        const hit = findLeaf(child);
        if (hit) return hit;
      }
      return null;
    };
    const firstLeaf = (pane: typeof s.rootPane): typeof s.rootPane =>
      pane.children?.length ? firstLeaf(pane.children[0]) : pane;
    const pane = findLeaf(s.rootPane) ?? firstLeaf(s.rootPane);
    return pane.tabs.find((tab) => tab.id === pane.activeTabId)?.title ?? "";
  });
  const zh = locale.startsWith("zh");
  const windowTitle = work
    ? zh ? "OPS · 超能模式" : "OPS · Work"
    : opsTitle ? `OPS · ${opsTitle}` : "OPS";
  const handle = useRef<(value: string) => void>(() => {});
  handle.current = (value) => {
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
        "monitor",
        "sidebar",
        "panel",
      ].includes(key) &&
      (hasOpenOverlay() || chat.chatSearchOpen || ops.commandPaletteOpen)
    )
      return;
    switch (key) {
      case "appearance": {
        const root = document.documentElement;
        root.dataset.macGlass = arg;
        root.dataset.macMotion = motion === "1" ? "0" : "1";
        root.style.setProperty("--mac-accent", accent);
        window.dispatchEvent(new Event("ops-appearance"));
        break;
      }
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
        if (!chat.active && hasContextSidebar(ops.activeModule))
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
      case "notify":
        if (arg === "enabled" || notify) {
          preferences.notify = !notify;
          setNotify(!notify);
        } else if (arg)
          pushToast(zh ? "当前应用无法使用系统通知" : "Notifications unavailable for this app", "info");
        else void native("notify");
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
    const subscription = listen<string>("ops-mac-action", (event) => handle.current(event.payload));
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
      title: windowTitle,
      work,
      theme,
      glass,
      pin,
      notify,
      language: locale,
      languages: locales.map((l) => [l.code, l.native]),
      panel: hasPanel && panel,
      hasPanel,
      hasSide: hasContextSidebar(module),
      sidebar: !collapsed,
    }).then(setReady);
  }, [listening, windowTitle, work, theme, glass, pin, notify, locale, locales, panel, hasPanel, module, collapsed]);
  useEffect(() => {
    if (!ready) return;
    document.documentElement.dataset.opsMac = "ready";
    const close = watchLayout();
    return () => {
      close();
      delete document.documentElement.dataset.opsMac;
    };
  }, [ready]);
  useEffect(() => {
    if (!ready) return;
    void updateMonitor(zh);
    const timer = window.setInterval(() => void updateMonitor(zh), 5000);
    return () => clearInterval(timer);
  }, [ready, zh]);
  return null;
}
