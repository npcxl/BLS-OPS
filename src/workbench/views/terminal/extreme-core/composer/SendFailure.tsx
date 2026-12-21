import { useTranslation } from "react-i18next";

/** Keep retries beside the original item. A failed steer must never become an automatic queued send. */
export function SendFailure({ reason, onRetry, onRestore, inQueue = false }: {
  reason: string;
  onRetry?: () => void;
  onRestore?: () => void;
  inQueue?: boolean;
}) {
  const { t } = useTranslation();
  const action = "shrink-0 rounded px-1.5 py-0.5 font-medium text-fg-muted hover:bg-surface-hover hover:text-fg";
  return (
    <span
      data-testid={inQueue ? "queue-send-failed" : "extreme-message-undelivered"}
      className={inQueue
        ? "mt-0.5 flex min-w-0 flex-wrap items-center gap-1 text-11"
        : "flex min-w-0 max-w-[90%] flex-wrap items-center justify-end gap-1 text-11"}
      onDoubleClick={event => event.stopPropagation()}
    >
      <span role="status" className="shrink-0 text-danger">{t("没有送达")}</span>
      <span className="min-w-0 max-w-[40ch] truncate text-fg-muted" title={reason}>{reason}</span>
      {onRetry && <button type="button" data-testid={inQueue ? undefined : "extreme-message-retry-send"}
        className={action} onClick={onRetry}>{t("重试")}</button>}
      {onRestore && <button type="button" data-testid="extreme-message-restore-draft"
        className={action} onClick={onRestore}>{t("恢复到输入框")}</button>}
    </span>
  );
}
