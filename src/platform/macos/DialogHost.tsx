import { useLayoutEffect, useRef, useState, type HTMLAttributes, type ReactElement } from "react";
import { createPortal } from "react-dom";
import { native, onMac } from "./bridge";
import { presentationFailed } from "./presentation";

type Panel = HTMLAttributes<HTMLDivElement> & { "data-toolbar-transient"?: string };
type Props = Omit<HTMLAttributes<HTMLDivElement>, "children"> & {
  children: ReactElement<Panel>;
  dismiss: () => void;
  closeOnBackdrop?: boolean;
  fitContent?: boolean;
  filePanel?: boolean;
  unwrapped?: boolean;
};

export function DialogHost({ children, dismiss, closeOnBackdrop = true, fitContent, filePanel, unwrapped, ...scrim }: Props) {
  if (!onMac()) return unwrapped ? children : <div {...scrim}>{children}</div>;
  return <AppKitSheet filePanel={filePanel} fitContent={fitContent && !filePanel} dismiss={dismiss} closeOnBackdrop={closeOnBackdrop} onContextMenu={scrim.onContextMenu}>
    {children}
  </AppKitSheet>;
}

// Mirror the app's styles and appearance only. No second entry point, copied
// form state, app scripts or new Tauri window. The opener owns the React tree.
function installStyles(doc: Document) {
  const source = document.documentElement;
  const mirror = () => {
    for (const attr of source.attributes) {
      if (attr.name.startsWith("data-") || ["style","class","lang","dir"].includes(attr.name))
        doc.documentElement.setAttribute(attr.name, attr.value);
    }
  };
  mirror();
  const base = doc.createElement("base");
  base.href = document.baseURI;
  doc.head.append(base);
  const style = doc.createElement("style");
  for (const sheet of document.styleSheets) {
    if (sheet.disabled) continue;
    try {
      style.append(Array.from(sheet.cssRules, rule => rule.cssText).join("\n"), "\n");
    } catch {
      // Do not copy an inaccessible third-party stylesheet into an app sheet.
    }
  }
  doc.head.append(style);
  doc.body.style.backgroundColor = "Canvas";
  doc.body.style.overflow = "auto";
  const observer = new MutationObserver(mirror);
  observer.observe(source, { attributes: true });
  return () => observer.disconnect();
}

// A parent and child can mount in one React commit. Serialize creation, not the
// lifetime of the sheets. Newly presented alerts then belong to the top sheet.
let opening = Promise.resolve();
function AppKitSheet({ children, dismiss, closeOnBackdrop, fitContent, filePanel, onContextMenu }: Props) {
  const [root] = useState(() => document.createElement("div"));
  const close = useRef(dismiss);
  const [backdrop] = useState(closeOnBackdrop);
  useLayoutEffect(() => { close.current = dismiss; });
  useLayoutEffect(() => {
    const token = crypto.randomUUID();
    const command = (operation: string, data = {}) => native("webSheet", { token, operation, ...data });
    const previous = document.activeElement;
    let stopped = false, started = false, done = false;
    let popup: Window | undefined;
    let releaseStyles: (() => void) | undefined;
    let releaseLayout: (() => void) | undefined;
    let finish!: () => void;
    const mounted = new Promise<void>(resolve => { finish = resolve; });
    let timeout: number | undefined;
    const finishOpening = () => {
      window.clearTimeout(timeout);
      finish();
    };
    const fail = () => {
      if (stopped || done) return;
      done = true;
      finishOpening();
      if (started) void command("close");
      presentationFailed();
      close.current();
    };
    const cancel = () => { if (!stopped && !done) close.current(); };
    const keydown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape" || (e.metaKey && e.key.toLowerCase() === "w")) {
        e.preventDefault();
        cancel();
      } else if (e.key === "Tab") {
        const items = Array.from(root.querySelectorAll<HTMLElement>(
          'button:enabled,input:enabled,select:enabled,textarea:enabled,a[href],[tabindex="0"],[contenteditable="true"]',
        )).filter(item => item.tabIndex >= 0 && item.getClientRects().length && !item.closest("[inert]"));
        const i = items.indexOf(root.ownerDocument.activeElement as HTMLElement);
        if (i === -1 || (e.shiftKey ? i === 0 : i === items.length - 1)) {
          e.preventDefault();
          items[e.shiftKey ? items.length - 1 : 0]?.focus();
        }
      }
    };
    const attach = async (event: Event) => {
      if (stopped || done || popup) return;
      event.preventDefault();
      try {
        popup = (event as CustomEvent<Window>).detail;
        const doc = popup.document;
        releaseStyles = installStyles(doc);
        doc.addEventListener("keydown", keydown);
        doc.body.append(root);
        const panel = root.firstElementChild as HTMLElement;
        const titleId = panel.getAttribute("aria-labelledby");
        const title = panel.getAttribute("aria-label") || (titleId && doc.getElementById(titleId)?.textContent) || "";
        // Resolve preferred width in the original window, then lay out the
        // contents at that width before asking AppKit for the sheet height.
        // Preview and edit share one size, independent of loading state or
        // file length. Use the workspace viewport, never the child WebView.
        const preferred = filePanel ? Math.min(1100, Math.floor(window.innerWidth * 0.94))
          : panel.getBoundingClientRect().width;
        const width = Math.min(preferred, window.innerWidth - 24);
        const limit = Math.max(48, Math.floor(window.innerHeight * 0.88));
        root.style.setProperty("--sheet-limit", limit + "px");
        root.style.width = width + "px";
        panel.dataset.opsSheet = fitContent ? "form" : "fixed";
        panel.style.setProperty("width", "100%", "important");
        panel.style.maxWidth = "100%";
        panel.style.height = fitContent ? "auto" : "100vh";
        panel.style.maxHeight = fitContent ? limit + "px" : "100vh";
        const height = filePanel ? limit : Math.ceil(panel.getBoundingClientRect().height);
        if (width <= 0 || !height) throw new Error("Empty sheet");
        root.style.width = "100%";
        const ok = await command("present", { width, height, title, closeOnBackdrop: backdrop });
        if (!ok) return fail();
        if (stopped || done) return;
        if (fitContent) {
          // Forms may load asynchronously, disclose fields or change tabs.
          // Observe only this panel. Never use the sheet's own height as its cap.
          let last = height;
          let timer: number | undefined;
          const measure = () => {
            timer = undefined;
            if (stopped || done) return;
            const next = Math.ceil(panel.getBoundingClientRect().height);
            if (!next || Math.abs(next - last) < 2) return;
            last = next;
            void command("resize", { width, height: next });
          };
          const schedule = () => {
            if (timer === undefined) timer = window.setTimeout(measure, 60);
          };
          const observer = new (doc.defaultView?.ResizeObserver ?? ResizeObserver)(schedule);
          observer.observe(panel);
          // WebKit can defer layout observers when a sheet is occluded.
          const updates = new MutationObserver(() => { if (doc.hidden) schedule(); });
          updates.observe(panel, { childList: true, subtree: true });
          releaseLayout = () => {
            observer.disconnect();
            updates.disconnect();
            window.clearTimeout(timer);
          };
        }
        finishOpening();
        window.dispatchEvent(new Event("ops-appearance"));
        const field = panel.querySelector<HTMLElement>(
          '[data-autofocus], input:enabled:not([type=hidden]), textarea:enabled, select:enabled',
        );
        (field ?? panel).focus({ preventScroll: true });
      } catch { fail(); }
    };
    const pagehide = () => {
      if (started && !done) void command("close");
      stopped = true;
      finishOpening();
    };
    window.addEventListener("pagehide", pagehide);
    const openName = "ops-sheet-open-" + token;
    const cancelName = "ops-sheet-cancel-" + token;
    const closedName = "ops-sheet-closed-" + token;
    window.addEventListener(openName, attach);
    window.addEventListener(cancelName, cancel);
    window.addEventListener(closedName, fail);
    opening = opening.then(async () => {
      if (stopped) return;
      started = true;
      timeout = window.setTimeout(fail, 8000);
      void command("open").then(ok => { if (!ok) fail(); }).catch(fail);
      await mounted;
    });
    return () => {
      stopped = true;
      finishOpening();
      window.removeEventListener("pagehide", pagehide);
      window.removeEventListener(openName, attach);
      window.removeEventListener(cancelName, cancel);
      window.removeEventListener(closedName, fail);
      releaseLayout?.();
      releaseStyles?.();
      if (popup && !popup.closed) {
        popup.document.removeEventListener("keydown", keydown);
        root.remove();
      }
      if (started && !done) void command("close");
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true });
      window.dispatchEvent(new Event("ops-appearance"));
    };
  }, [root, backdrop, fitContent, filePanel]);

  // The main window's overlay/shortcut guards query aria-modal. No web scrim
  // or HTML dialog is painted in the main window.
  return <span hidden aria-hidden="true" role="dialog" aria-modal="true"
    data-toolbar-transient={children.props["data-toolbar-transient"]} onContextMenu={onContextMenu}>
    {createPortal(children, root)}
  </span>;
}
