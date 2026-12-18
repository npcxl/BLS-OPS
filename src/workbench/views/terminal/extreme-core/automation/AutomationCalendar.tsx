import { useRef, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { ChevronLeft, ChevronRight } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/cn";

// Calendar arithmetic stays in local time, including on 23- and 25-hour days.
export function localDay(date: Date, day = date.getDate(), monthOffset = 0) {
  return new Date(date.getFullYear(), date.getMonth() + monthOffset, day, 12);
}

export function AutomationCalendar({ month, selected, today, onMonth, onSelect }: {
  month: Date;
  selected: Date;
  today: Date;
  onMonth: (month: Date) => void;
  onSelect: (day: Date) => void;
}) {
  const { t, i18n } = useTranslation();
  const grid = useRef<HTMLDivElement>(null);
  const monthFormat = new Intl.DateTimeFormat(i18n.language, { year: "numeric", month: "long" });
  const dayFormat = new Intl.DateTimeFormat(i18n.language, { dateStyle: "full" });
  const weekday = new Intl.DateTimeFormat(i18n.language, {
    weekday: i18n.language.startsWith("zh") ? "narrow" : "short",
  });
  const offset = (month.getDay() + 6) % 7;
  const last = localDay(month, 0, 1).getDate();
  const firstEnabled = Math.max(month.getTime(), today.getTime());
  const tabDay = localDay(selected, 1).getTime() === month.getTime() && selected >= today
    ? selected.getTime() : firstEnabled;

  function move(event: KeyboardEvent<HTMLButtonElement>, day: Date) {
    const step: Record<string, number> = { ArrowUp: -7, ArrowDown: 7, ArrowLeft: -1, ArrowRight: 1 };
    const amount = step[event.key];
    if (!amount) return;
    event.preventDefault();
    const next = localDay(day, day.getDate() + amount);
    if (next < today) return;
    onSelect(next);
    requestAnimationFrame(() => grid.current?.querySelector<HTMLButtonElement>('[tabindex="0"]')?.focus());
  }

  return (
    <div className="min-w-0">
      <div className="mb-1 flex h-7 items-center gap-0.5">
        <span aria-live="polite" className="mr-auto pl-1.5 text-13 font-semibold">{monthFormat.format(month)}</span>
        <Button size="xs" className="w-6 p-0" aria-label={t("上个月")} disabled={month <= today}
          onClick={() => onMonth(localDay(month, 1, -1))}><ChevronLeft size={14} /></Button>
        <Button size="xs" className="w-6 p-0" aria-label={t("下个月")}
          onClick={() => onMonth(localDay(month, 1, 1))}><ChevronRight size={14} /></Button>
      </div>
      <div ref={grid} className="grid grid-cols-7 auto-rows-[30px] place-items-center">
        {Array.from({ length: 7 }, (_, i) => (
          <span key={i} className="text-11 text-fg-muted">{weekday.format(localDay(month, 1 - offset + i))}</span>
        ))}
        {Array.from({ length: 42 }, (_, i) => {
          const n = i - offset + 1;
          if (n < 1 || n > last) return <span key={i} />;
          const day = localDay(month, n);
          const active = day.getTime() === selected.getTime();
          const current = day.getTime() === today.getTime();
          return (
            <button key={i} type="button" aria-label={dayFormat.format(day)} aria-pressed={active}
              aria-current={current ? "date" : undefined} disabled={day < today}
              tabIndex={day.getTime() === tabDay ? 0 : -1}
              className={cn("relative h-7 w-full max-w-7 cursor-pointer rounded-lg transition-colors disabled:cursor-default disabled:opacity-25",
                active ? "bg-fg font-medium text-surface-1" : "enabled:hover:bg-fg/[0.07]")}
              onKeyDown={(event) => move(event, day)} onClick={() => onSelect(day)}>
              {n}
              {current && <span className="absolute inset-x-0 bottom-0.5 mx-auto size-[3px] rounded-full bg-current" />}
            </button>
          );
        })}
      </div>
    </div>
  );
}
