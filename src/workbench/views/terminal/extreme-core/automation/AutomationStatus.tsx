import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Automation } from "@/api/work-automation";
import {
  Activity, Ban, Check, CircleHelp, Clock, History, LoaderCircle, Pause, Pencil, Upload, XCircle,
} from "@/components/icons";
import { cn } from "@/lib/cn";
import { statusLabel } from "./use-automations";

export function isHistory({ status }: Automation) {
  return !["running", "scheduled", "draft", "paused"].includes(status);
}

export function scheduleTime(time: number, locale: string) {
  return new Date(time).toLocaleString(locale, {
    year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
  });
}

export function AutomationKindIcon({ kind, size = 18 }: { kind: Automation["spec"]["kind"]; size?: number }) {
  const Icon = kind === "deploy" ? Upload : Activity;
  return <span aria-hidden="true" className="inline-flex shrink-0 items-center" data-automation-kind={kind}>
    <Icon size={size} />
  </span>;
}

const statusIcons = {
  draft: Pencil, scheduled: Clock, running: LoaderCircle, paused: Pause, blocked: Ban,
  missed: History, unknown: CircleHelp, success: Check, failed: XCircle,
};

export function AutomationStatus({ job, now }: { job: Automation; now: number }) {
  const { t } = useTranslation();
  const { status, dueAt } = job;
  const waiting = status === "scheduled" && dueAt <= now;
  const Icon = statusIcons[status] ?? CircleHelp;
  const caution = waiting || ["draft", "missed", "unknown"].includes(status);
  return (
    <span className={cn("inline-flex min-w-0 max-w-full items-center gap-1.5 text-12 font-medium leading-5 text-fg-muted",
      status === "success" && "text-success", caution && "text-warning",
      (status === "blocked" || status === "failed") && "text-danger")}>
      <span aria-hidden="true" className="inline-flex size-3.5 shrink-0 items-center justify-center">
        <Icon size={14} className={status === "running" ? "motion-safe:animate-spin" : undefined} />
      </span>
      {waiting ? t("等待连接或执行") : statusLabel(status)}
    </span>
  );
}

// Only the active detail view ticks each second. Status always comes from the scheduler.
export function ScheduleCountdown({ dueAt }: { dueAt: number }) {
  const { t } = useTranslation();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (dueAt <= Date.now()) return;
    const timer = window.setInterval(() => {
      const current = Date.now();
      setNow(current);
      if (current >= dueAt) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [dueAt]);
  const seconds = Math.ceil((dueAt - now) / 1000);
  if (seconds <= 0) return null;
  const days = Math.floor(seconds / 86400);
  const clock = [Math.floor(seconds / 3600) % 24, Math.floor(seconds / 60) % 60, seconds % 60]
    .map((n) => String(n).padStart(2, "0")).join(":");
  return (
    <div role="timer" className="min-w-0">
      <div className="mb-1 text-12 text-fg-muted">{t("距执行还有")}</div>
      <div className="text-[22px] font-medium leading-8 tabular-nums">
        {days > 0 && <span className="mr-2 text-14">{t("{{days}} 天", { days })}</span>}{clock}
      </div>
    </div>
  );
}
