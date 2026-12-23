import { nativeReady } from "@/platform/macos/bridge";
import { useSelectionBubble } from "@/platform/macos/selection-bubble";
import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { Copy, Globe, Quote } from "@/components/icons";
import { OVERLAY_Z } from "@/components/ui/overlay";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { selectedWebsite } from "../browser-address";

type Picked = {
  text: string;
  url: string | null;
  x: number;
  top: number;
  bottom: number;
  left: number;
  right: number;
};

function readSelection(root: HTMLElement): Picked | null {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount !== 1) return null;
  const range = selection.getRangeAt(0);
  const element = (node: Node) => (node instanceof Element ? node : node.parentElement);
  const start = element(range.startContainer);
  const end = element(range.endContainer);
  if (
    !start ||
    !end ||
    !root.contains(start) ||
    !root.contains(end) ||
    !start.closest(".extreme-core-message") ||
    !end.closest(".extreme-core-message") ||
    start.closest("input,textarea,[contenteditable=true]") ||
    end.closest("input,textarea,[contenteditable=true]")
  )
    return null;
  const text = selection.toString();
  if (!text.trim()) return null;
  const bounds = root.getBoundingClientRect();
  const rects = Array.from(range.getClientRects()).filter(
    (rect) =>
      rect.width &&
      rect.height &&
      rect.bottom > bounds.top &&
      rect.top < bounds.bottom &&
      rect.right > bounds.left &&
      rect.left < bounds.right,
  );
  const rect = rects[0];
  if (!rect) return null;
  const anchor = start.closest("a[href]");
  const href = anchor && anchor.contains(end) ? anchor.getAttribute("href") : null;
  const url = href ? selectedWebsite(href) : selectedWebsite(text);
  return {
    text,
    url,
    x: rect.left,
    top: rect.top,
    bottom: rects[rects.length - 1].bottom,
    left: Math.max(0, bounds.left),
    right: Math.min(window.innerWidth, bounds.right),
  };
}

type Props = {
  scrollRef: RefObject<HTMLDivElement | null>;
  onQuote: (text: string) => void;
  onOpen: (url: string) => void;
  locked: boolean;
};

export function ChatSelection({ scrollRef, onQuote, onOpen, locked }: Props) {
  const { t } = useTranslation();
  const [picked, setPicked] = useState<Picked | null>(null);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = scrollRef.current;
    if (!root) return;
    let dragging = false;
    let keyboardSelection = false;
    let frame = 0;
    const hide = () => {
      cancelAnimationFrame(frame);
      setPicked(null);
    };
    const refresh = () => {
      if (dragging || keyboardSelection) return;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setPicked(readSelection(root)));
    };
    const down = (event: PointerEvent) => {
      if (bar.current?.contains(event.target as Node)) return;
      keyboardSelection = false;
      dragging = event.button === 0 && root.contains(event.target as Node);
      hide();
    };
    const up = () => {
      if (dragging) {
        dragging = false;
        refresh();
      }
    };
    const key = (event: KeyboardEvent) => {
      // NSMenu tracks keystrokes while open. Leave keyboard range extension
      // and Select All in the WebView until the next pointer selection.
      if (nativeReady() && (event.shiftKey || (event.metaKey && event.key.toLowerCase() === "a"))) {
        keyboardSelection = true;
        hide();
      } else if (event.key === "Escape") hide();
    };
    const blur = () => {
      dragging = false;
      hide();
    };
    document.addEventListener("selectionchange", refresh);
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("pointerup", up, true);
    document.addEventListener("pointercancel", blur, true);
    document.addEventListener("keydown", key);
    root.addEventListener("scroll", hide, true);
    window.addEventListener("resize", hide);
    window.addEventListener("blur", blur);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("selectionchange", refresh);
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("pointerup", up, true);
      document.removeEventListener("pointercancel", blur, true);
      document.removeEventListener("keydown", key);
      root.removeEventListener("scroll", hide, true);
      window.removeEventListener("resize", hide);
      window.removeEventListener("blur", blur);
    };
  }, [scrollRef]);

  const finish = () => {
    setPicked(null);
    window.getSelection()?.removeAllRanges();
  };
  const perform = (action: "copy" | "quote" | "open") => {
    if (!picked) return;
    if (action === "copy") {
      const selected = window.getSelection();
      const range = selected?.rangeCount ? selected.getRangeAt(0) : null;
      void copyTextWithFeedback(picked.text).then((ok) => {
        if (ok && range && selected?.rangeCount && selected.getRangeAt(0) === range &&
            selected.toString() === picked.text) finish();
      });
    } else if (action === "quote" && !locked) {
      finish();
      onQuote(picked.text);
    } else if (action === "open" && picked.url) {
      finish();
      onOpen(picked.url);
    }
  };
  const nativeBubble = useSelectionBubble(picked, locked, {
    copy: t("复制"),
    quote: t("添加到对话"),
    open: picked?.url ? t("在右侧打开") : undefined,
  }, (action) => {
    if (picked && window.getSelection()?.toString() === picked.text) perform(action);
  });

  useLayoutEffect(() => {
    const node = bar.current;
    if (!picked || !node) return;
    const { width, height } = node.getBoundingClientRect();
    const left = Math.max(picked.left + 6, Math.min(picked.x, picked.right - width - 6));
    const top = picked.top > height + 14 ? picked.top - height - 7 : picked.bottom + 7;
    node.style.left = Math.round(left) + "px";
    node.style.top = Math.max(6, Math.min(top, window.innerHeight - height - 6)) + "px";
  }, [picked, nativeBubble]);
  if (!picked || nativeBubble) return null;
  const button =
    "flex w-full items-center justify-start gap-1.5 whitespace-nowrap rounded-md px-2 py-1.5 text-left text-12 hover:bg-fg/[0.07] focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40";
  return createPortal(
    <div
      ref={bar}
      role="toolbar"
      aria-label={t("选中文本操作")}
      data-testid="chat-selection"
      onMouseDown={(event) => event.preventDefault()}
      className="page-overlay-surface fixed flex w-max select-none flex-col items-stretch rounded-xl border border-line bg-surface-1 p-1 text-fg shadow-lg"
      style={{ zIndex: OVERLAY_Z.popover, maxWidth: Math.max(0, picked.right - picked.left - 12) }}
    >
      <button
        type="button"
        className={button}
        onClick={() => perform("copy")}
      >
        <Copy size={13} />
        {t("复制")}
      </button>
      <button
        type="button"
        className={button}
        disabled={locked}
        onClick={() => perform("quote")}
      >
        <Quote size={13} />
        {t("添加到对话")}
      </button>
      {picked.url && (
        <button
          type="button"
          className={button + " text-accent"}
          title={picked.url}
          onClick={() => perform("open")}
        >
          <Globe size={13} />
          {t("在右侧打开")}
        </button>
      )}
    </div>,
    document.body,
  );
}
