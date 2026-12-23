import { memo, useEffect, useLayoutEffect, useRef, type ComponentProps } from "react";
import { useTranslation } from "react-i18next";
import { CornerDownLeft } from "@/components/icons";
import { pushToast } from "@/components/ui/toast";
import { readText } from "@/lib/clipboard";
import { isMacOS } from "@/lib/platform";

type TextAreaProps = ComponentProps<"textarea">;

const MIN_HEIGHT = 28;
const MAX_HEIGHT = 120;
/** 13px 等宽字每字符保守宽度上限，用于单行快速跳过 scrollHeight 布局读取。 */
const CONSERVATIVE_CHAR_PX = 9;

export const TerminalCommandField = memo(function TerminalCommandField({
  value,
  onChange,
  onSubmit,
  placeholder,
  buttonText,
  ariaLabel,
  disabled,
  autoFocus,
  onBeforeInput,
  onCaretChange,
  onCaretPosition,
  onComposingChange,
  caretRequest,
  ghost,
  measureCaret = true,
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
  /** 仅当候选栏或行内灰字需要坐标时才测量镜像光标，避免每次按键强制同步回流。 */
  measureCaret?: boolean;
}) {
  const { t } = useTranslation();
  const input = useRef<HTMLTextAreaElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const marker = useRef<HTMLSpanElement>(null);
  const suggestion = useRef<HTMLSpanElement>(null);
  const nextCaret = useRef<number | null>(null);
  const lastHeight = useRef(MIN_HEIGHT);
  const lastLen = useRef(0);
  const lastFieldWidth = useRef(0);
  const lastMirrorWidth = useRef(-1);
  const lastCaretReported = useRef(-1);
  const rafMeasureRef = useRef<number | null>(null);
  const pendingForceMeasureRef = useRef(false);
  const lastMeasured = useRef<{
    value: string;
    index: number;
    end: number;
    scrollTop: number;
    width: number;
    focused: boolean;
    ghost: string;
  } | null>(null);

  const measureCaretRef = useRef(measureCaret);
  measureCaretRef.current = measureCaret;
  const ghostRef = useRef(ghost);
  ghostRef.current = ghost;
  const onCaretChangeRef = useRef(onCaretChange);
  onCaretChangeRef.current = onCaretChange;
  const onCaretPositionRef = useRef(onCaretPosition);
  onCaretPositionRef.current = onCaretPosition;
  const beforeInputRef = useRef(onBeforeInput);
  beforeInputRef.current = onBeforeInput;

  const fitHeight = (field: HTMLTextAreaElement, forceRecalc = false) => {
    const val = field.value;
    const prevLen = lastLen.current;
    lastLen.current = val.length;
    // 最常见热路径：单行且长度明显小于当前输入框宽度时，完全跳过 scrollHeight 布局读取。
    if (
      !forceRecalc &&
      lastHeight.current === MIN_HEIGHT &&
      !val.includes("\n") &&
      lastFieldWidth.current > 32 &&
      val.length * CONSERVATIVE_CHAR_PX < lastFieldWidth.current - 16
    ) {
      return;
    }
    // 次级快速路径：单行尚未超出单行高度时跳过 height="0px" 回流。
    if (!forceRecalc && !val.includes("\n") && lastHeight.current === MIN_HEIGHT && field.scrollHeight <= MIN_HEIGHT) {
      return;
    }
    const scrollTop = field.scrollTop;
    let nextH: number;
    if (!forceRecalc && val.length >= prevLen && field.scrollHeight > lastHeight.current) {
      nextH = Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, field.scrollHeight));
    } else if (forceRecalc || val.length < prevLen || lastHeight.current > MIN_HEIGHT) {
      field.style.height = "0px";
      nextH = Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, field.scrollHeight));
    } else {
      nextH = lastHeight.current;
    }
    if (nextH !== lastHeight.current || field.style.height === "0px") {
      lastHeight.current = nextH;
      field.style.height = `${nextH}px`;
    }
    if (field.scrollTop !== scrollTop) field.scrollTop = scrollTop;
  };

  /** 仅同步上报光标字符下标（纯属性读取，零布局成本）。 */
  const reportCaretIndex = () => {
    const field = input.current;
    if (!field) return;
    const index = field.selectionStart;
    if (index !== lastCaretReported.current) {
      lastCaretReported.current = index;
      onCaretChangeRef.current(index);
    }
  };

  /** 真正测量镜像光标坐标（放到 rAF 中合批，单帧最多一次测量）。 */
  const measureNow = (force = false) => {
    const field = input.current;
    const copy = mirror.current;
    const caret = marker.current;
    if (!field || !copy || !caret) return;

    const index = field.selectionStart;
    const end = field.selectionEnd;
    if (index !== lastCaretReported.current) {
      lastCaretReported.current = index;
      onCaretChangeRef.current(index);
    }

    const activeGhost = ghostRef.current;
    const needPosition = measureCaretRef.current || activeGhost !== "";
    const focused = document.activeElement === field;

    if (!needPosition || (!focused && !field.value)) {
      if (suggestion.current) suggestion.current.hidden = true;
      return;
    }

    const width = lastFieldWidth.current > 0 && !force ? lastFieldWidth.current : field.clientWidth;
    if (width > 0) lastFieldWidth.current = width;
    const scrollTop = field.scrollTop;
    const prev = lastMeasured.current;
    if (
      !force &&
      prev &&
      prev.value === field.value &&
      prev.index === index &&
      prev.end === end &&
      prev.scrollTop === scrollTop &&
      prev.width === width &&
      prev.focused === focused &&
      prev.ghost === activeGhost
    ) {
      return;
    }
    lastMeasured.current = {
      value: field.value,
      index,
      end,
      scrollTop,
      width,
      focused,
      ghost: activeGhost,
    };

    if (width !== lastMirrorWidth.current) {
      lastMirrorWidth.current = width;
      copy.style.width = `${width}px`;
    }
    const prefix = field.value.slice(0, index);
    if (copy.firstChild && copy.firstChild.textContent !== prefix) {
      copy.firstChild.textContent = prefix;
    }
    const rect = field.getBoundingClientRect();
    const point = caret.getBoundingClientRect();
    const x = Math.max(rect.left, Math.min(point.left, rect.right));
    const y = Math.max(rect.top, Math.min(point.bottom - scrollTop, rect.bottom));
    onCaretPositionRef.current({ x, y });
    if (suggestion.current) {
      suggestion.current.style.left = `${x - rect.left}px`;
      suggestion.current.style.top = `${y - rect.top - 20}px`;
      suggestion.current.hidden = !focused || index !== field.value.length || index !== end;
    }
  };

  /**
   * 合并同一帧内来自 layoutEffect / onSelect / selectionchange 的多次光标同步：
   * 字符下标立即同步，DOM 坐标测量延后到单次 rAF，消除逐键同步布局抖动。
   */
  const scheduleSync = (force = false) => {
    reportCaretIndex();
    if (!measureCaretRef.current && ghostRef.current === "") {
      if (suggestion.current) suggestion.current.hidden = true;
      return;
    }
    if (force) pendingForceMeasureRef.current = true;
    if (rafMeasureRef.current !== null) return;
    rafMeasureRef.current = window.requestAnimationFrame(() => {
      rafMeasureRef.current = null;
      const forceFlag = pendingForceMeasureRef.current;
      pendingForceMeasureRef.current = false;
      measureNow(forceFlag);
    });
  };

  const scheduleSyncRef = useRef(scheduleSync);
  scheduleSyncRef.current = scheduleSync;
  const fitHeightRef = useRef(fitHeight);
  fitHeightRef.current = fitHeight;

  useLayoutEffect(() => {
    if (!caretRequest || !input.current || disabled) return;
    input.current.focus();
    input.current.setSelectionRange(caretRequest.index, caretRequest.index);
  }, [caretRequest, disabled]);

  useLayoutEffect(() => {
    const field = input.current;
    if (!field) return;
    fitHeightRef.current(field);
    if (nextCaret.current !== null) {
      field.setSelectionRange(nextCaret.current, nextCaret.current);
      nextCaret.current = null;
    }
    scheduleSyncRef.current();
  }, [value, caretRequest, ghost, measureCaret]);

  useEffect(() => {
    const field = input.current;
    if (!field) return;
    lastFieldWidth.current = field.clientWidth;
    const beforeInput = (event: InputEvent) => beforeInputRef.current(event);
    const selectionChange = () => {
      if (document.activeElement === field) scheduleSyncRef.current();
    };
    const onResize = () => {
      lastFieldWidth.current = field.clientWidth;
      if (document.activeElement === field) scheduleSyncRef.current(true);
    };
    field.addEventListener("beforeinput", beforeInput);
    document.addEventListener("selectionchange", selectionChange);
    window.addEventListener("resize", onResize);
    let width = field.offsetWidth;
    const observer = new ResizeObserver(() => {
      if (width === field.offsetWidth) return;
      width = field.offsetWidth;
      lastFieldWidth.current = field.clientWidth;
      fitHeightRef.current(field, true);
      scheduleSyncRef.current(true);
    });
    observer.observe(field);
    return () => {
      if (rafMeasureRef.current !== null) {
        window.cancelAnimationFrame(rafMeasureRef.current);
        rafMeasureRef.current = null;
      }
      observer.disconnect();
      field.removeEventListener("beforeinput", beforeInput);
      document.removeEventListener("selectionchange", selectionChange);
      window.removeEventListener("resize", onResize);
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

  // 使用与终端相同的 --font-terminal 与真实 13px（而非 --text-13 映射后的 14px），
  // 镜像层、输入框与补全灰字共用同一字号、行高与上下内边距，确保与 $ 及发送按钮居中对齐且光标不偏移。
  const textStyle = "px-0 py-1 [font-family:var(--font-terminal)] text-[13px] leading-5 whitespace-pre-wrap [overflow-wrap:anywhere]";
  return (
    <form
      className="flex min-w-0 items-end gap-2 rounded-panel border border-line bg-surface-2/75 px-3 py-2 shadow-[var(--field-shadow)] transition-[border-color,background-color,box-shadow] focus-within:border-accent/45 focus-within:bg-surface-1 focus-within:ring-2 focus-within:ring-accent/12"
      onSubmit={(event) => { event.preventDefault(); if (!disabled) onSubmit(); }}
    >
      <span
        aria-hidden="true"
        className="inline-flex h-7 shrink-0 items-center select-none [font-family:var(--font-terminal)] text-[13px] font-semibold leading-none text-accent/75"
      >
        $
      </span>
      <div className="relative min-w-0 flex-1 overflow-hidden">
        <textarea
          ref={input}
          data-terminal-composer=""
          rows={1}
          value={value}
          placeholder={placeholder}
          aria-label={ariaLabel}
          disabled={disabled}
          autoFocus={autoFocus}
          autoComplete="off"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          className={`block min-h-7 w-full resize-none border-0 bg-transparent text-fg outline-none placeholder:[font-family:var(--font-ui)] placeholder:text-[12.5px] placeholder:leading-5 placeholder:text-fg-subtle ${textStyle}`}
          onChange={(event) => {
            // 先上报最新 caret 再交 onChange，单次事件里 text 与 caret 同步合批。
            const index = event.target.selectionStart;
            if (index !== lastCaretReported.current) {
              lastCaretReported.current = index;
              onCaretChangeRef.current(index);
            }
            onChange(event.target.value);
          }}
          onSelect={() => scheduleSync()}
          onScroll={() => scheduleSync()}
          onFocus={() => scheduleSync(true)}
          onBlur={() => { if (suggestion.current) suggestion.current.hidden = true; }}
          onKeyDown={handlePasteShortcut}
          onCompositionStart={() => onComposingChange(true)}
          onCompositionEnd={() => onComposingChange(false)}
        />
        <div ref={mirror} aria-hidden="true" className={`pointer-events-none invisible absolute left-0 top-0 ${textStyle}`}>
          <span />
          <span ref={marker}>{"\u200b"}</span>
        </div>
        {ghost && (
          <span
            ref={suggestion}
            aria-hidden="true"
            className="pointer-events-none absolute whitespace-nowrap [font-family:var(--font-terminal)] text-[13px] leading-5 text-fg-subtle/80"
          >
            {ghost}
          </span>
        )}
      </div>
      <button
        type="submit"
        disabled={disabled || !value.trim()}
        className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-control bg-accent px-2.5 text-11 font-medium text-surface-1 transition-all hover:opacity-90 active:scale-[0.98] disabled:pointer-events-none disabled:opacity-40"
      >
        <CornerDownLeft size={12} strokeWidth={2} />
        <span>{buttonText}</span>
      </button>
    </form>
  );
});
