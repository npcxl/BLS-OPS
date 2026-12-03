import { useTranslation } from "react-i18next";
import { ChevronRight, Loader2, RefreshCw, TriangleAlert } from "@/components/icons";
import { Button } from "@/components/ui/button";
import type { DbErrorInfo } from "@/api/types/database";
import { cn } from "@/lib/cn";

export function ConnectionErrorCard({
  name,
  title,
  error,
  retrying = false,
  onRetry,
  className,
}: {
  name: string;
  title?: string;
  error?: DbErrorInfo | null;
  retrying?: boolean;
  onRetry: () => void;
  className?: string;
}) {
  const { t } = useTranslation();

  return (
    <div className={cn("flex min-h-0 min-w-0 overflow-y-auto px-4 py-3 sm:px-6", className)}>
      <section className="mx-auto my-auto w-full min-w-0 max-w-[640px] overflow-hidden rounded-2xl border border-line/70 bg-surface-1 text-fg shadow-sm">
        <div className="flex items-start gap-3 px-4 py-4 sm:px-5" role="status" aria-live="polite">
          <span className={cn("grid size-8 shrink-0 place-items-center rounded-xl", retrying ? "bg-surface-2 text-fg-muted" : "bg-danger/10 text-danger")} aria-hidden="true">
            {retrying ? <Loader2 size={16} className="motion-safe:animate-spin" /> : <TriangleAlert size={16} />}
          </span>
          <div className="min-w-0 flex-1">
            <h2 className="text-14 font-semibold leading-5">
              {retrying ? t("正在重试…") : title ?? t("连接失败")}
            </h2>
            <p className="mt-0.5 text-12 text-fg-subtle [overflow-wrap:anywhere]">{name}</p>
            {!retrying && error && (
              <p className="mt-2 whitespace-pre-wrap text-13 leading-relaxed text-fg-muted [overflow-wrap:anywhere]" data-selectable>
                {error.message}
              </p>
            )}
          </div>
        </div>

        <div className="border-t border-line/45 bg-surface-2/40 px-4 py-2.5 sm:px-5">
          {error?.detail && !retrying && (
            <details className="group mb-1.5">
              <summary className="flex w-fit cursor-pointer list-none items-center gap-1 rounded-md px-1 py-1 text-12 text-fg-muted hover:bg-surface-hover hover:text-fg [&::-webkit-details-marker]:hidden">
                <ChevronRight size={13} className="group-open:rotate-90" aria-hidden="true" />
                {t("诊断详情")}
              </summary>
              <div className="mt-1.5 whitespace-pre-wrap rounded-lg bg-surface-1 px-3 py-2 text-12 leading-relaxed text-fg-muted [overflow-wrap:anywhere]" data-selectable>
                {error.detail}
              </div>
            </details>
          )}
          <div className="flex flex-wrap items-center justify-end gap-x-3 gap-y-1">
            {error?.stage && !retrying && (
              <span className="mr-auto rounded-full bg-surface-2 px-2 py-0.5 font-mono text-11 text-fg-subtle">
                {error.stage}
              </span>
            )}
            <Button variant="secondary" size="sm" disabled={retrying} onClick={onRetry}>
              <RefreshCw size={13} aria-hidden="true" />
              {t("重试")}
            </Button>
          </div>
        </div>
      </section>
    </div>
  );
}
