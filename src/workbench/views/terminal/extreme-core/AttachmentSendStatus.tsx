import { useTranslation } from "react-i18next";
import { useExtremeStore } from "@/stores/extreme-store";
import { ChatStatusMark } from "./view/ChatStatusMark";

interface PendingAttachmentSend {
  phase: "uploading";
  id: string;
  name: string;
  position: number;
  total: number;
  queueId?: string;
  cancel: () => void;
}

export type AttachmentSendState = PendingAttachmentSend
  | { phase: "failed"; reason: string; attachmentId?: string; detail?: string }
  | { phase: "cancelled" };

export function AttachmentSendStatus({
  state,
  onOpenAttachments,
  onRetry,
  onRemove,
  onDismiss,
}: {
  state: AttachmentSendState;
  onOpenAttachments: () => void;
  onRetry?: () => void;
  onRemove?: () => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const uploadId = state.phase === "uploading" ? state.id : undefined;
  const progress = useExtremeStore((store) => {
    const item = store.attachments.find((attachment) => attachment.id === uploadId);
    return item?.uploadState === "uploading" ? item.remoteProgress : undefined;
  });
  const title = t("等待附件上传");
  const actionClass = "shrink-0 rounded-md px-2 py-1 text-11 text-accent hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-accent";

  if (state.phase !== "uploading") {
    return (
      <div data-attachment-send-status={state.phase} className="mb-2 rounded-xl border border-line bg-surface-2/70 px-3 py-2">
        <div role="status">
          {state.phase === "failed" ? (
            <div className="break-words text-12 font-medium text-danger">{state.reason}</div>
          ) : (
            <>
              <div className="text-12 font-medium">{t("已取消发送")}</div>
              <div className="text-11 text-fg-muted">{t("任务未开始，附件可能仍在后台上传。")}</div>
            </>
          )}
        </div>
        {state.phase === "failed" && state.detail && (
          <details className="mt-1 break-words text-11 text-fg-muted">
            <summary className="cursor-pointer">{t("查看失败详情")}</summary>
            {state.detail}
          </details>
        )}
        <div className="mt-1 flex flex-wrap gap-1">
          {onRetry && <button type="button" className={actionClass} onClick={onRetry}>{t("重试发送")}</button>}
          {onRemove && <button type="button" className={actionClass} onClick={onRemove}>{t("移除此附件")}</button>}
          <button type="button" className={actionClass} onClick={onOpenAttachments}>{t("查看附件")}</button>
          <button type="button" className={actionClass} onClick={onDismiss}>{t("关闭提示")}</button>
        </div>
      </div>
    );
  }

  return (
    <div className="mb-2 rounded-xl border border-line bg-surface-2/70 px-3 py-2">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0" role="status">
          <div className="flex items-center gap-1.5 text-12 font-medium">
            <ChatStatusMark progress={progress != null && progress < 100 ? progress / 100 : undefined} />
            {title}
          </div>
          <div className="text-11 text-fg-muted">{t("上传完成后将自动发送消息并开始任务。")}</div>
        </div>
        <div className="flex shrink-0 flex-wrap gap-1">
          <button type="button" className={actionClass} onClick={onOpenAttachments}>{t("查看附件")}</button>
          <button type="button" className={actionClass} onClick={state.cancel}>{t("取消发送")}</button>
        </div>
      </div>
      <div className="mt-2 flex min-w-0 items-center justify-between gap-2 text-11 text-fg-muted">
        <span className="truncate" title={state.name}>{state.name}</span>
        <span className="shrink-0 tabular-nums">
          {state.total > 1 && <span>{state.position}/{state.total} · </span>}
          {progress === 100 ? t("正在完成上传…") : progress != null ? `${progress}%` : t("准备上传…")}
        </span>
      </div>
      <progress
        aria-label={`${title} · ${state.name}`}
        className="extreme-attachment-send-progress"
        max={100}
        value={progress}
      />
    </div>
  );
}
