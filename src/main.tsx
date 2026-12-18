import { lazy, Suspense } from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ShortcutsWindow } from "@/workbench/ShortcutsWindow";
const DesktopMenuRoot = lazy(() => import("@/desktop-menu/menu-window").then(m => ({ default: m.DesktopMenuRoot })));
const DesktopNotificationWindow = lazy(() => import("@/desktop-notification/window").then(m => ({ default: m.DesktopNotificationWindow })));
const Chat10kDemo = lazy(() => import("@/workbench/views/terminal/extreme-core/demo/Chat10kDemo"));
import { isTauri } from "@tauri-apps/api/core";
import { useFreeModels } from "@/stores/free-models";
import { initTheme } from "@/hooks/use-theme";
import { initDensity } from "@/hooks/use-density";
import { initTerminalFont } from "@/workbench/views/terminal/terminal-font";
import { isMacOS } from "@/lib/platform";
import { hydrateExtremeStore, useExtremeStore } from "@/stores/extreme-store";
import { isDetachedSqlWindow } from "@/workbench/views/database/detached-sql";
import "./styles/globals.css";
// i18n 必须在任何组件渲染前初始化（副作用导入，同步 init，见 src/i18n/index.ts）。
import "@/i18n";

/**
 * Disable the WebView's built-in context menu (Reload / Inspect / Save as…).
 *
 * This is a desktop app, not a browser: a native browser menu leaking through
 * on empty areas is wrong, and its "Reload" silently blows away in-memory UI
 * state (open sessions, panels). Our own menus (terminal, file tree, tabs…)
 * call `preventDefault` themselves and are **not** affected — this only kills
 * the ones nobody claimed.
 *
 * The dev build keeps it so the WebView inspector stays reachable; use F12
 * instead if you need DevTools.
 */
const isDevRuntime = import.meta.env.DEV;
window.addEventListener("contextmenu", (event) => {
  if (isDevRuntime) return;
  event.preventDefault();
});

/**
 * No StrictMode: in development it double-invokes effects, which would open a
 * real SSH connection, immediately tear it down (`ssh_disconnect`), then open a
 * second one. That makes connect/disconnect/reconnect unreliable and is not a
 * bug worth debugging twice.
 */
/**
 * 独立窗口（快捷键一览）由 Rust 的 `open_shortcuts_window` 创建，视图标识通过
 * 初始化脚本写成 `window.__BLS_VIEW__`。
 *
 * 为什么不用查询参数：`WebviewUrl::App("index.html?view=…")` 在部分平台上
 * 会被当成路径的一部分，前端读到 `null` 就渲染出一个空窗口。初始化脚本在页面
 * 脚本之前执行，变量一定存在；查询参数只作为手动打开时的兜底。
 */
declare global {
  interface Window {
    __BLS_VIEW__?: string;
  }
}

const view =
  window.__BLS_VIEW__ ?? new URLSearchParams(window.location.search).get("view") ?? undefined;

/**
 * 浮窗（菜单 / 通知）只渲染自己那块内容。
 *
 * 不能在这里跑 `initTheme`：它会按用户选择把**这个窗口**的原生主题设成
 * light/dark，而菜单窗口的主题来自当次菜单的 payload（右键发生时的主题）。
 * 二者同属一个进程，窗口主题会互相影响，菜单就会在深色菜单上套浅色材质。
 * 通知窗口是纯透明自绘窗口，不需要原生材质，主题由它自己按存储的模式落。
 */
document.documentElement.dataset.platform = isMacOS() ? "mac" : "win";

if (view !== "context-menu" && view !== "desktop-notification") {
  initTheme();
  initDensity();
  // 终端字体同样是 CSS 变量：启动就应用，终端还没打开时结果面板也不跑偏。
  initTerminalFont();
}

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);
const content =
  view === "shortcuts" ? (
    <ShortcutsWindow />
  ) : view === "context-menu" ? (
    <Suspense fallback={null}><DesktopMenuRoot /></Suspense>
  ) : view === "desktop-notification" ? (
    <Suspense fallback={null}><DesktopNotificationWindow /></Suspense>
  ) : view === "chat-10k-demo" ? (
    <Suspense fallback={null}>
      <Chat10kDemo />
    </Suspense>
  ) : (
    <App />
  );

if (view === undefined && !isDetachedSqlWindow()) {
  // Only the main desktop window refreshes public prices. Never block startup.
  if (isTauri()) void useFreeModels.getState().refresh();
  // 主窗口先在数据库恢复对话，再默认进入超能模式并挂载：避免先闪普通工作台或旧缓存。
  let mounted = false;
  const mount = () => {
    if (mounted) return;
    mounted = true;
    useExtremeStore.getState().openExtremeMode();
    root.render(content);
  };
  /*
   * 兜底：数据库恢复卡住（锁等待、迁移慢、IPC 无响应）时 #root 会一直空着，
   * 表现就是纯白屏。最多等 3 秒，先把界面挂出来；恢复完成后再合并进 store。
   */
  const fallback = window.setTimeout(mount, 3000);
  void hydrateExtremeStore().finally(() => {
    clearTimeout(fallback);
    mount();
  });
} else {
  root.render(content);
}
