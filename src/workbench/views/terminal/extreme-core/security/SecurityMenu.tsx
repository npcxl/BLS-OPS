import { useTranslation } from "react-i18next";
import type { Watch } from "@/api/security-center";
import { useDomainStore } from "@/stores/domain-store";
import { label, needsReview } from "./use-security";

export function SecurityMenu({ watches, open, count, selected, onSelect }: {
  watches: Watch[]; open: boolean; count: number; selected?: string | null; onSelect: (id: string | null) => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((s) => s.servers);
  return (
    <div className="mx-2 mb-2 flex min-h-8 shrink-0 flex-col">
      <button type="button" onClick={() => onSelect(null)} aria-current={open && !selected ? "page" : undefined}
        className="flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-lg px-2 text-13 text-fg-muted hover:bg-surface-hover hover:text-fg aria-[current=page]:bg-fg/[0.075] aria-[current=page]:text-fg">
        <span className="truncate">{t("安全中心")}</span>
        {!!count && <span className="ml-auto rounded-full bg-danger/10 px-1.5 text-11 text-danger" title={t("未解决")}>{count}</span>}
      </button>
      {open && !!watches.length && <div className="mt-1 max-h-[min(23vh,190px)] overflow-y-auto overscroll-contain pl-2">
        {watches.map((w) => {
          const host = servers.find((v) => v.id === w.serverId)?.name ?? w.serverId;
          const state = !w.enabled ? t("已暂停") : needsReview(w) ? t("需检查") : t("值守中");
          return <button key={w.id} type="button" aria-pressed={w.id === selected}
            title={[host, label(w.source), w.path, state].join(" · ")}
            className="flex w-full cursor-pointer flex-col rounded-md px-2 py-1.5 text-left text-12 text-fg-muted hover:bg-surface-hover aria-pressed:bg-fg/[0.075] aria-pressed:text-fg"
            onClick={() => onSelect(w.id)}>
            <span className="w-full truncate font-medium">{label(w.source)} · {w.path.split("/").pop()}</span>
            <span className="flex w-full items-center gap-1 text-10 text-fg-subtle">
              <span className="min-w-0 flex-1 truncate">{host}</span>
              <span className={needsReview(w) ? "text-warning" : ""}>{state}</span>
            </span>
          </button>;
        })}
      </div>}
    </div>
  );
}
