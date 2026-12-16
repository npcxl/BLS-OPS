import { useTranslation } from "react-i18next";
import { useExtremeStore } from "@/stores/extreme-store";

export interface PendingAttachmentSend {
  id: string;
  name: string;
  position: number;
  total: number;
}

export function AttachmentSendStatus({
  pending,
  onOpenAttachments,
}: {
  pending: PendingAttachmentSend;
  onOpenAttachments: () => void;
}) {
  const { t } = useTranslation();
  const progress = useExtremeStore((state) => {
    const item = state.attachments.find((attachment) => attachment.id === pending.id);
    return item?.uploadState === "uploading" ? item.remoteProgress : undefined;
  });
  const title = t("等待附件上传");

  return (
    <div className="mb-2 rounded-xl border border-line bg-surface-2/70 px-3 py-2">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0" role="status">
          <div className="text-12 font-medium">{title}</div>
          <div className="text-11 text-fg-muted">{t("上传完成后将自动发送消息并开始任务。")}</div>
        </div>
        <button
          type="button"
          className="shrink-0 rounded-md px-2 py-1 text-11 text-accent hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-accent"
          onClick={onOpenAttachments}
        >
          {t("查看附件")}
        </button>
      </div>
      <div className="mt-2 flex min-w-0 items-center justify-between gap-2 text-11 text-fg-muted">
        <span className="truncate" title={pending.name}>{pending.name}</span>
        <span className="shrink-0 tabular-nums">
          {pending.total > 1 && <span>{pending.position}/{pending.total} · </span>}
          {progress === 100 ? t("正在完成上传…") : progress != null ? `${progress}%` : t("准备上传…")}
        </span>
      </div>
      <progress
        aria-label={`${title} · ${pending.name}`}
        className="extreme-attachment-send-progress"
        max={100}
        value={progress}
      />
    </div>
  );
}
