import { useEffect, useLayoutEffect, useRef, type ComponentProps } from "react";
import { useTranslation } from "react-i18next";
import { pushToast } from "@/components/ui/toast";
import { readText } from "@/lib/clipboard";
import { isMacOS } from "@/lib/platform";

type TextAreaProps = ComponentProps<"textarea">;

function fitHeight(field: HTMLTextAreaElement) {
  const scrollTop = field.scrollTop;
  field.style.height = "0px";
  field.style.height = `${Math.min(120, Math.max(24, field.scrollHeight))}px`;
  field.scrollTop = scrollTop;
}

export function TerminalCommandField({ value, onChange, onSubmit, placeholder, buttonText, ariaLabel,
  disabled, autoFocus, onBeforeInput, onCaretChange, onCaretPosition, onComposingChange, caretRequest, ghost,
}: {
  value: string;
  onChange: (text: string) => void;
  onSubmit: () => void;
  placeholder: string;
  buttonText: string;
  ariaLabel: string;
  disabled: boolean;
  autoFocus: boolean;
  onBeforeInput: (event: InputEvent) => void;
  onCaretChange: (index: number) => void;
  onCaretPosition: (position: { x: number; y: number } | null) => void;
  onComposingChange: (composing: boolean) => void;
  caretRequest: { index: number; nonce: number } | null;
  ghost: string;
}) {
  const { t } = useTranslation();
  const input = useRef<HTMLTextAreaElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const suggestion = useRef<HTMLSpanElement>(null);
  const nextCaret = useRef<number | null>(null);

  const sync = () => {
    const field = input.current;
    const copy = mirror.current;
    const caret = marker.current;
    if (!field || !copy || !caret) return;
    const index = field.selectionStart;
    onCaretChange(index);
    copy.style.width = `${field.clientWidth}px`;
    copy.firstChild!.textContent = field.value.slice(0, index);
    const rect = field.getBoundingClientRect();
    const point = caret.getBoundingClientRect();
    const x = Math.max(rect.left, Math.min(point.left, rect.right));
    const y = Math.max(rect.top, Math.min(point.bottom - field.scrollTop, rect.bottom));
    onCaretPosition({ x, y });
    if (suggestion.current) {
      suggestion.current.style.left = `${x - rect.left}px`;
      suggestion.current.style.top = `${y - rect.top - 20}px`;
      suggestion.current.hidden = document.activeElement !== field || index !== field.value.length
        || index !== field.selectionEnd;
    }
  };
  const syncRef = useRef(sync);
  syncRef.current = sync;
  const beforeInputRef = useRef(onBeforeInput);
  beforeInputRef.current = onBeforeInput;

  useLayoutEffect(() => {
    if (!caretRequest || !input.current || disabled) return;
    input.current.focus();
    input.current.setSelectionRange(caretRequest.index, caretRequest.index);
  }, [caretRequest, disabled]);

  useLayoutEffect(() => {
    const field = input.current;
    if (!field) return;
    fitHeight(field);
    if (nextCaret.current !== null) {
      field.setSelectionRange(nextCaret.current, nextCaret.current);
      nextCaret.current = null;
    }
    syncRef.current();
  }, [value, caretRequest, ghost]);

  useEffect(() => {
    const field = input.current;
    if (!field) return;
    const beforeInput = (event: InputEvent) => beforeInputRef.current(event);
    const selectionChange = () => {
      if (document.activeElement === field) syncRef.current();
    };
    field.addEventListener("beforeinput", beforeInput);
    document.addEventListener("selectionchange", selectionChange);
    window.addEventListener("resize", selectionChange);
    let width = field.offsetWidth;
    const observer = new ResizeObserver(() => {
      if (width === field.offsetWidth) return;
      width = field.offsetWidth;
      fitHeight(field);
      selectionChange();
    });
    observer.observe(field);
    return () => {
      observer.disconnect();
      field.removeEventListener("beforeinput", beforeInput);
      document.removeEventListener("selectionchange", selectionChange);
      window.removeEventListener("resize", selectionChange);
    };
  }, []);

  const handlePasteShortcut: TextAreaProps["onKeyDown"] = async (event) => {
    const primary = isMacOS() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (!primary || event.shiftKey || event.altKey || (event.code !== "KeyV" && event.key.toLowerCase() !== "v") || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    const field = event.currentTarget;
    const { value: before, selectionStart: start, selectionEnd: end } = field;
    const clipboard = await readText();
    if (!field.isConnected || field.disabled || document.activeElement !== field || field.value !== before
      || field.selectionStart !== start || field.selectionEnd !== end) return;
    if (clipboard === null) {
      pushToast(t("Paste failed — the clipboard could not be read"), "error", { persist: false });
      return;
    }
    if (!clipboard) return;
    const insertion = clipboard.replace(/\r\n?/g, "\n");
    const next = before.slice(0, start) + insertion + before.slice(end);
    const caret = start + insertion.length;
    if (next === before) field.setSelectionRange(caret, caret);
    else {
      nextCaret.current = caret;
      onChange(next);
    }
  };

  const textStyle = "p-0 font-mono text-13 leading-5 whitespace-pre-wrap [overflow-wrap:anywhere]";
  return (
    <form className="flex min-w-0 items-end gap-2 rounded-2xl border border-hairline-strong bg-surface-1 px-3 py-2 focus-within:border-line-strong"
      onSubmit={(event) => { event.preventDefault(); if (!disabled) onSubmit(); }}>
      <div className="relative min-w-0 flex-1 self-center overflow-hidden">
        <textarea ref={input} rows={1} value={value} placeholder={placeholder} aria-label={ariaLabel}
          disabled={disabled} autoFocus={autoFocus} autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          className={`block min-h-6 w-full resize-none border-0 bg-transparent text-fg outline-none placeholder:text-fg-subtle ${textStyle}`}
          onChange={(event) => onChange(event.target.value)} onSelect={sync} onScroll={sync}
          onFocus={sync} onBlur={() => { if (suggestion.current) suggestion.current.hidden = true; }} onKeyDown={handlePasteShortcut}
          onCompositionStart={() => onComposingChange(true)} onCompositionEnd={() => onComposingChange(false)} />
        <div ref={mirror} aria-hidden="true" className={`pointer-events-none invisible absolute left-0 top-0 ${textStyle}`}>
          <span />
          <span ref={marker}>{"\u200b"}</span>
        </div>
        {ghost && <span ref={suggestion} aria-hidden="true" className="pointer-events-none absolute whitespace-nowrap font-mono text-13 leading-5 text-fg-subtle">{ghost}</span>}
      </div>
      <button type="submit" disabled={disabled || !value.trim()} className="h-8 shrink-0 rounded-lg bg-accent px-3 text-12 font-medium text-surface-1 disabled:opacity-40">
        {buttonText}
      </button>
    </form>
  );
}
