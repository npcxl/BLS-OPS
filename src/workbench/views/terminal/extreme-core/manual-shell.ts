/**
 * 右栏「手动终端」的会话管理。
 *
 * 生命周期**不放在标签组件里**：xterm 实例、PTY 通道和输出订阅都缓存在
 * 这里，按 workspace 索引。切到「实时日志」「执行输出」再切回来时，组件
 * 只是把同一个 DOM 容器重新挂上去，输入、回显、`cd` 状态都还在。
 *
 * SSH 通道是**独立的一条**（`ssh_shell_open`），与主终端、AI 执行都分开。
 */
import { onMac } from "@/platform/macos/bridge";
import { terminalCommand } from "@/platform/macos/keys";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import { listen } from "@tauri-apps/api/event";
import "@xterm/xterm/css/xterm.css";

import { opsApi } from "@/api/ops-api";
import { sshShellClosedEvent, sshShellOutputEvent } from "@/lib/events";
import { subscribeTerminalFont } from "@/workbench/views/terminal/terminal-font";
import { terminalTheme as baseTerminalTheme } from "@/workbench/views/terminal/theme";

interface ManualShell {
  shellId: string;
  sessionId: string;
  opening?: Promise<boolean>;
  term: Terminal;
  fit: FitAddon;
  host: HTMLDivElement;
  disposers: Array<() => void>;
  resizeObserver?: ResizeObserver;
}

const shells = new Map<string, ManualShell>();

const FALLBACK_TERMINAL_FONT =
  '"Cascadia Mono", "Sarasa Mono SC", ui-monospace, "SF Mono", Menlo, Monaco, Consolas, "PingFang SC", "Microsoft YaHei UI", monospace';

function resolveTerminalFont(): string {
  return (
    getComputedStyle(document.documentElement).getPropertyValue("--font-terminal").trim() ||
    FALLBACK_TERMINAL_FONT
  );
}

function manualTerminalTheme(host?: HTMLElement) {
  const isDark = document.documentElement.dataset.theme === "dark";
  const theme = baseTerminalTheme(isDark);
  const surface = host?.isConnected
    ? getComputedStyle(host).getPropertyValue("--surface-1").trim()
    : "";
  if (/^\d+\s+\d+\s+\d+$/.test(surface)) {
    // Readline can draw pasted text with inverse video, which swaps these colors.
    theme.background = `#${surface.split(/\s+/).map((value) => Number(value).toString(16).padStart(2, "0")).join("")}`;
  }
  return theme;
}

/** 确保这个会话有一条可用的手动终端（已存在就复用）。 */
export async function ensureManualShell(
  workspaceId: string,
  sessionId: string,
): Promise<boolean> {
  const existing = shells.get(workspaceId);
  if (existing?.sessionId === sessionId) return existing.opening ?? false;
  if (existing) disposeManualShell(workspaceId);

  const term = new Terminal({
    fontSize: 13,
    lineHeight: 1.3,
    fontWeight: "400",
    fontWeightBold: "600",
    fontFamily: resolveTerminalFont(),
    cursorStyle: "bar",
    cursorWidth: 2,
    cursorBlink: true,
    scrollback: 2000,
    minimumContrastRatio: 4.5,
    convertEol: true,
    rightClickSelectsWord: false,
    theme: manualTerminalTheme(),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  if (onMac()) {
    term.options.altClickMovesCursor = true;
    term.attachCustomKeyEventHandler(event => !terminalCommand(event, term, fit));
  }

  const host = document.createElement("div");
  host.className = "h-full w-full";
  term.open(host);

  const shellId = `manual-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
  const entry: ManualShell = {
    shellId,
    sessionId,
    term,
    fit,
    host,
    disposers: [],
  };
  shells.set(workspaceId, entry);

  const themeObserver = new MutationObserver(() => {
    term.options.theme = manualTerminalTheme(host);
  });
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
  const appShell = document.querySelector(".app-shell");
  if (appShell) {
    themeObserver.observe(appShell, { attributes: true, attributeFilter: ["data-extreme-appearance"] });
  }
  const offFont = subscribeTerminalFont(() => {
    term.options.fontFamily = resolveTerminalFont();
    if (entry.host.isConnected) fit.fit();
  });
  entry.disposers.push(() => themeObserver.disconnect(), offFont);

  term.onData((data) => {
    term.scrollToBottom();
    void opsApi.sshShellInput(shellId, data).catch(() => undefined);
  });

  // 面板挂载和命令请求可能同时到达，共用同一次初始化。
  entry.opening = openManualShell(workspaceId, entry);
  return entry.opening;
}

async function openManualShell(workspaceId: string, entry: ManualShell): Promise<boolean> {
  const { term, shellId, sessionId } = entry;
  const active = () => shells.get(workspaceId) === entry;
  const subscriptions: Array<() => void> = [];
  const release = () => {
    for (const off of subscriptions.splice(0)) off();
  };
  entry.disposers.push(release);
  // 每次 await 返回时，原会话都可能已经被替换或关闭。
  const register = (off: () => void) => {
    if (!active()) {
      off();
      return false;
    }
    subscriptions.push(off);
    return true;
  };
  try {
    const offOutput = await listen<string>(sshShellOutputEvent(shellId), (event) => {
      if (!active()) return;
      const { baseY, viewportY } = term.buffer.active;
      term.write(event.payload, () => {
        if (active() && viewportY === baseY && term.buffer.active.viewportY >= baseY) term.scrollToBottom();
      });
    });
    if (!register(offOutput)) return false;
    const offClosed = await listen(sshShellClosedEvent(shellId), () => {
      if (active()) term.write("\r\n[连接已关闭]\r\n");
    });
    if (!register(offClosed)) return false;

    await opsApi.sshShellOpen(sessionId, shellId, term.cols, term.rows);
    const close = () => { void opsApi.sshShellClose(shellId).catch(() => undefined); };
    // 只在通道实际创建后关闭，避免关闭请求早于后端注册。
    if (!active()) {
      close();
      return false;
    }
    entry.disposers.push(close);
    return true;
  } catch (cause) {
    release();
    if (active()) term.write("\r\n" + (cause instanceof Error ? cause.message : String(cause)) + "\r\n");
    return false;
  }
}

/** 把终端挂到面板容器上（组件卸载时只摘掉 DOM，不销毁实例）。 */
export function attachManualShell(workspaceId: string, container: HTMLElement): void {
  const entry = shells.get(workspaceId);
  if (!entry) return;
  container.appendChild(entry.host);
  entry.term.options.theme = manualTerminalTheme(entry.host);

  const isAttached = () => entry.host.parentElement === container && container.isConnected;
  const sync = () => {
    if (!isAttached()) return;
    const { baseY, viewportY } = entry.term.buffer.active;
    entry.fit.fit();
    if (viewportY === baseY) entry.term.scrollToBottom();
    void opsApi
      .sshShellResize(entry.shellId, entry.term.cols, entry.term.rows)
      .catch(() => undefined);
  };
  requestAnimationFrame(() => {
    if (!isAttached()) return;
    sync();
    entry.term.focus();
  });

  entry.resizeObserver?.disconnect();
  entry.resizeObserver = new ResizeObserver(sync);
  entry.resizeObserver.observe(container);
}

export function detachManualShell(workspaceId: string, container: HTMLElement): void {
  const entry = shells.get(workspaceId);
  if (!entry) return;
  entry.resizeObserver?.disconnect();
  entry.resizeObserver = undefined;
  if (entry.host.parentElement === container) container.removeChild(entry.host);
}

/** 关闭并销毁（换会话 / 退出超能时调用）。 */
export function disposeManualShell(workspaceId: string): void {
  const entry = shells.get(workspaceId);
  if (!entry) return;
  shells.delete(workspaceId);
  entry.resizeObserver?.disconnect();
  for (const off of entry.disposers) off();
  entry.host.remove();
  entry.term.dispose();
}

/** 退出超能时清掉所有会话。 */
export function disposeAllManualShells(): void {
  for (const workspaceId of [...shells.keys()]) disposeManualShell(workspaceId);
}

/** 当前会话的终端通道 id（没有就是 null）。 */
export function manualShellId(workspaceId: string): string | null {
  return shells.get(workspaceId)?.shellId ?? null;
}

export function manualShellTerminal(workspaceId: string | null, sessionId: string | null): Terminal | null {
  const entry = workspaceId ? shells.get(workspaceId) : undefined;
  return entry && entry.sessionId === sessionId ? entry.term : null;
}

/**
 * 读最近输出（命令回显 + 返回），作为 AI 的上下文。
 *
 * 由后端缓冲提供：即使 xterm 已经滚掉，AI 也能看到最近 2000 行。
 */
export async function manualShellTail(workspaceId: string, lines = 120): Promise<string> {
  const shellId = manualShellId(workspaceId);
  if (!shellId) return "";
  return opsApi.sshShellTail(shellId, lines).catch(() => "");
}

/**
 * 把一条命令写进真实终端（不等待返回）。
 *
 * 用于 `tail -F` / `journalctl -f` 这类要一直跑的监听：命令在 PTY 里常驻，
 * 输出持续显示在右栏，AI 之后用 `ssh_shell_tail` 读最近内容。
 */
export async function manualShellSend(
  workspaceId: string,
  command: string,
  sessionId: string,
): Promise<boolean> {
  const entry = shells.get(workspaceId);
  if (!entry || entry.sessionId !== sessionId || !(await entry.opening) || shells.get(workspaceId) !== entry) return false;
  entry.term.scrollToBottom();
  try {
    await opsApi.sshShellInput(entry.shellId, `${command}\n`);
  } catch {
    return false;
  }
  if (shells.get(workspaceId) === entry) entry.term.focus();
  return true;
}
