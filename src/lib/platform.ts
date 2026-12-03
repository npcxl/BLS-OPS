/**
 * Window-chrome platform probe.
 *
 * The top bar needs to decide between macOS native traffic lights and our own
 * Windows caption buttons, and that is the only thing it is allowed to branch
 * on. Tauri's os plugin is not a dependency of this app, and the webview always
 * reports its host in the user agent (WKWebView → "Mac OS X"), which is enough
 * for a one-shot chrome decision.
 */
export function isMacOS(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Mac OS X|Macintosh/.test(navigator.userAgent);
}

export function isWindows(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Windows|Win32|Win64|WOW64/i.test(navigator.userAgent);
}

/** 展示用主修饰键标签：macOS 为 ⌘，其余平台保持 Ctrl。 */
export function modKeyLabel(): "⌘" | "Ctrl" {
  return isMacOS() ? "⌘" : "Ctrl";
}

/** 展示用辅助修饰键标签：macOS 为 ⌥，其余平台保持 Alt。 */
export function altKeyLabel(): "⌥" | "Alt" {
  return isMacOS() ? "⌥" : "Alt";
}
