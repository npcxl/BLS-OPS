import { useTranslation } from "react-i18next";
import type { Automation } from "@/api/work-automation";
import { useExtremeStore } from "@/stores/extreme-store";
import { statusLabel } from "./use-automations";
import { isHistory } from "./AutomationStatus";

export function AutomationMenu({ jobs, open, selected, onSelect }: {
  jobs: Automation[];
  open: boolean;
  selected?: string | null;
  onSelect: (id: string | null) => void;
}) {
  const { t, i18n } = useTranslation();
  const workspaces = useExtremeStore((state) => state.workspaces);
  const active = jobs.filter((job) => !isHistory(job));
  const hasActiveSelection = active.some((job) => job.id === selected);
  return (
    <div className="mx-2 mb-2 flex min-h-8 shrink-0 flex-col">
      <button type="button" onClick={() => onSelect(null)} aria-current={open && !hasActiveSelection ? "page" : undefined}
        className="flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-lg px-2 text-13 text-fg-muted hover:bg-surface-hover hover:text-fg aria-[current=page]:bg-fg/[0.075] aria-[current=page]:text-fg">
        <span className="truncate">{t("自动化任务")}</span>
        {!!active.length && <span className="ml-auto rounded-full bg-fg/[0.06] px-1.5 text-11 tabular-nums">{active.length}</span>}
      </button>
      {open && active.length > 0 && (
        <div className="mt-1 max-h-[min(23vh,190px)] overflow-y-auto overscroll-contain pl-2">
          {active.map(({ id, spec, dueAt, status }) => {
            const server = workspaces.find((w) => w.id === spec.workspaceId && w.serverId === spec.serverId)?.server;
            const time = dueAt && status === "scheduled" ? new Date(dueAt).toLocaleString(i18n.language, {
              month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
            }) : statusLabel(status);
            return (
              <button key={id} type="button" aria-pressed={id === selected} title={[spec.title,
                dueAt ? new Date(dueAt).toLocaleString() : "", statusLabel(status)].join(" ")}
                className="flex w-full cursor-pointer flex-col rounded-md px-2 py-1.5 text-left text-12 text-fg-muted hover:bg-surface-hover aria-pressed:bg-fg/[0.075] aria-pressed:text-fg"
                onClick={() => onSelect(id)}>
                <span className="w-full truncate font-medium">{spec.title || t("未命名任务")}</span>
                <span className="flex w-full items-center gap-1 text-10 text-fg-subtle">
                  <span className="min-w-0 flex-1 truncate">{server ?? t("原对话不可用")}</span>
                  <span className="shrink-0 tabular-nums">{time}</span>
                </span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
