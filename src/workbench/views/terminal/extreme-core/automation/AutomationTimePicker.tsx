import { dateInputError, useDateInput } from "@/platform/macos/inputs";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { ChevronDown, Clock } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { CONTROL_HEIGHT, CONTROL_TEXT, controlBase } from "@/components/ui/input";
import { Field } from "@/components/ui/modal";
import { OVERLAY_Z, useOverlayLayer } from "@/components/ui/overlay";
import { useOverlayFocusTrap } from "@/hooks/use-overlay-focus-trap";
import { cn } from "@/lib/cn";
import { AutomationCalendar, localDay } from "./AutomationCalendar";

const minuteMs = 60_000;
const twoDigits = (n: number) => String(n).padStart(2, "0");

export function useLocalMinute(boundary?: number) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    let timer: number;
    const refresh = () => {
      window.clearTimeout(timer);
      const time = Date.now();
      setNow(time);
      const next = minuteMs - time % minuteMs;
      timer = window.setTimeout(refresh, boundary && boundary > time ? Math.min(boundary - time, next) : next);
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [boundary]);
  return now;
}

function TimeColumn({ label, count, value, onChange }: {
  label: string; count: number; value: number; onChange: (value: number) => void;
}) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const panel = list.current;
    const item = panel?.children[value] as HTMLElement | undefined;
    if (!panel || !item) return;
    const top = item.offsetTop;
    if (top < panel.scrollTop || top + item.offsetHeight > panel.scrollTop + panel.clientHeight) {
      panel.scrollTop = top - (panel.clientHeight - item.offsetHeight) / 2;
    }
  }, [value]);

  return (
    <div className="min-w-0 text-center">
      <div className="mb-1 flex h-7 items-center justify-center text-11 text-fg-muted">{label}</div>
      <div ref={list} role="listbox" aria-label={label} tabIndex={0} aria-activedescendant={id + "-" + value}
        className="relative h-[210px] overflow-y-auto overscroll-contain rounded-lg [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        onKeyDown={(event) => {
          const next: Record<string, number> = { ArrowUp: value - 1, ArrowDown: value + 1, Home: 0, End: count - 1 };
          if (!(event.key in next)) return;
          event.preventDefault();
          onChange(Math.max(0, Math.min(count - 1, next[event.key])));
        }}>
        {Array.from({ length: count }, (_, n) => (
          <div key={n} id={id + "-" + n} role="option" aria-selected={value === n}
            className={cn("flex h-[30px] cursor-pointer items-center justify-center rounded-lg transition-colors",
              value === n ? "bg-fg font-medium text-surface-1" : "hover:bg-fg/[0.07]")}
            onClick={() => { list.current?.focus({ preventScroll: true }); onChange(n); }}>
            {twoDigits(n)}
          </div>
        ))}
      </div>
    </div>
  );
}

function draftAt(time: number) {
  const date = new Date(time);
  return { day: localDay(date), hour: date.getHours(), minute: date.getMinutes(), source: time };
}

// Retain the exact original instant on edits, including repeated hours at DST fallback.
function toTimestamp({ day, hour, minute, source }: ReturnType<typeof draftAt>) {
  const date = new Date(day.getFullYear(), day.getMonth(), day.getDate(), hour, minute);
  if (date.getHours() !== hour || date.getMinutes() !== minute || date.getDate() !== day.getDate()) return NaN;
  const original = new Date(source);
  return original.toDateString() === date.toDateString() && original.getHours() === hour && original.getMinutes() === minute
    ? source : date.getTime();
}

function minutesFromNow(minutes: number) {
  return (Math.floor(Date.now() / minuteMs) + minutes) * minuteMs;
}

type TimeProps = { value: number; now: number; onChange: (time: number) => void };

function PickerPanel({ value, now, onChange, anchor, onClose }: TimeProps & {
  anchor: HTMLButtonElement; onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [draft, setDraft] = useState(() => draftAt(value > now ? value : minutesFromNow(10)));
  const [month, setMonth] = useState(() => localDay(draft.day, 1));
  const panel = useRef<HTMLDivElement>(null);
  const layer = useOverlayLayer(true, "automation-time");
  useOverlayFocusTrap({ open: true, panelRef: panel, layerId: layer.id, onRequestClose: onClose, initialFocus: "panel" });
  const today = localDay(new Date(now));
  const time = toTimestamp(draft);
  const valid = time > now;
  const preview = draft.day.toLocaleDateString(i18n.language, { month: "short", day: "numeric", year: "numeric" })
    + "  " + twoDigits(draft.hour) + ":" + twoDigits(draft.minute);

  useLayoutEffect(() => {
    const node = panel.current!;
    const position = () => {
      const rect = anchor.getBoundingClientRect();
      const below = rect.bottom + 6;
      const above = rect.top - node.offsetHeight - 6;
      const maxTop = window.innerHeight - node.offsetHeight - 8;
      const top = below <= maxTop ? below : above >= 8 ? above : maxTop;
      node.style.top = Math.max(8, top) + "px";
      node.style.left = Math.max(8, Math.min(rect.right, window.innerWidth - 8) - node.offsetWidth) + "px";
    };
    position();
    window.addEventListener("resize", position);
    return () => window.removeEventListener("resize", position);
  }, [anchor]);

  return createPortal(
    <div className="fixed inset-0" style={{ zIndex: OVERLAY_Z.select }}
      onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={panel} role="dialog" aria-label={t("选择日期和时间")} aria-modal="true" tabIndex={-1}
        className="dialog-plain overlay-enter fixed max-h-[calc(100vh-16px)] w-[388px] max-w-[calc(100vw-16px)] select-none overflow-y-auto overscroll-contain rounded-panel p-3 text-12 tabular-nums text-fg outline outline-1 outline-fg/[0.08]">
        <div className="mb-2 flex flex-wrap items-center gap-1">
          {[10, 30, 60].map((minutes) => (
            <Button key={minutes} size="xs" variant="secondary" onClick={() => {
              const next = draftAt(minutesFromNow(minutes));
              setDraft(next);
              setMonth(localDay(next.day, 1));
            }}>{minutes === 60 ? t("1 小时后") : t("{{minutes}} 分钟后", { minutes })}</Button>
          ))}
          <Button size="xs" className="ml-auto" onClick={() => {
            setMonth(localDay(today, 1));
            setDraft({ ...draft, day: today });
          }}>{t("今天")}</Button>
        </div>
        <div className="grid grid-cols-[minmax(0,1fr)_30%] gap-2">
          <AutomationCalendar month={month} today={today} selected={draft.day} onMonth={setMonth}
            onSelect={(day) => { setDraft({ ...draft, day }); setMonth(localDay(day, 1)); }} />
          <div className="grid grid-cols-2 gap-1 border-l border-line/60 pl-2">
            <TimeColumn label={t("小时")} count={24} value={draft.hour} onChange={(hour) => setDraft({ ...draft, hour })} />
            <TimeColumn label={t("分钟")} count={60} value={draft.minute} onChange={(minute) => setDraft({ ...draft, minute })} />
          </div>
        </div>
        <div className="mt-2 flex flex-wrap items-center gap-1 border-t border-line/60 pt-2.5">
          <div className="mr-auto pl-1" aria-live="polite">
            <div className={valid ? "font-medium" : "text-danger"}>
              {valid ? preview : Number.isNaN(time) ? t("该本地时间不存在") : t("请选择将来的执行时间")}
            </div>
            <div className="mt-0.5 text-11 text-fg-muted">{t("以本地电脑时间为准")}</div>
          </div>
          {!!value && <Button size="sm" onClick={() => onChange(0)}>{t("清空")}</Button>}
          <Button size="sm" onClick={onClose}>{t("取消")}</Button>
          <Button size="sm" variant="contrast" disabled={!valid}
            onClick={() => { if (time > Date.now()) onChange(time); }}>{t("确定")}</Button>
        </div>
      </div>
    </div>, document.body,
  );
}

export function AutomationTimePicker({ value, now, onChange, trigger, recurring }: TimeProps & {
  recurring?: boolean;
  trigger?: (props: {
    "aria-haspopup": "dialog";
    "aria-expanded": boolean;
    onClick: (e: React.MouseEvent<HTMLButtonElement>) => void;
  }) => React.ReactNode;
}) {
  const { t, i18n } = useTranslation();
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const format = new Intl.DateTimeFormat(i18n.language, {
    year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
  });
  const label = recurring ? t("首次执行时间") : t("执行时间（单次）");
  const hint = [t("以本地电脑时间为准"), format.resolvedOptions().timeZone].filter(Boolean).join(" · ");
  const openDate = useDateInput();
  const triggerProps = {
    "aria-haspopup": "dialog" as const,
    "aria-expanded": !!anchor,
    onClick: (e: React.MouseEvent<HTMLButtonElement>) => {
      const button = e.currentTarget;
      const fallback = () => setAnchor(button);
      openDate(button, {
        title: label, hint, locale: i18n.language, value: value > now ? value : minutesFromNow(10),
        confirm: t("确定"), cancel: t("取消"), clear: value ? t("清空") : undefined,
        shortcuts: [10, 30].map(minutes => t("{{minutes}} 分钟后", { minutes })).concat(t("1 小时后")),
      }, selected => {
        const next = selected && toTimestamp({ ...draftAt(selected), source: value });
        if (selected && (!Number.isFinite(next) || next <= Date.now())) return dateInputError(i18n.language, true);
        if (next !== value) onChange(next);
      }, fallback);
    },
  };
  return (
    <div className="min-w-0">
      {trigger ? trigger(triggerProps) : <Field label={label} hint={hint}>
        <button type="button" {...triggerProps}
          className={cn(controlBase, CONTROL_HEIGHT.md, CONTROL_TEXT.md, "flex cursor-pointer items-center gap-2 px-2.5")}>
          <Clock size={14} className="shrink-0 text-fg-muted" />
          <span className={cn("flex-1 truncate text-left tabular-nums", !value && "text-fg-subtle")}>
            {value ? format.format(value) : t("选择日期和时间")}
          </span>
          <ChevronDown size={12} className={cn("text-fg-subtle transition-transform", anchor && "rotate-180")} />
        </button>
      </Field>}
      {!trigger && !!value && value <= now && <div role="alert" className="mt-1 text-11 text-danger">{t("请选择将来的执行时间")}</div>}
      {anchor && <PickerPanel value={value} now={now} anchor={anchor} onClose={() => setAnchor(null)}
        onChange={(next) => { setAnchor(null); if (value !== next) onChange(next); }} />}
    </div>
  );
}
