import type { ReactNode } from "react";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "@/components/icons";
import { cn } from "@/lib/cn";
import { NotificationSurface } from "@/components/ui/notification-surface";

/** 操作结果与复制反馈共享通知卡片；复制反馈使用紧凑尺寸。 */
export type NoticeTone = "info" | "success" | "danger" | "warning";

const TONE_ICON = {
  info: Info,
  success: CheckCircle2,
  danger: XCircle,
  warning: AlertTriangle,
} as const;

const TONE_TINT = {
  info: "bg-fg/10 text-fg-muted",
  success: "bg-success/10 text-success",
  danger: "bg-danger/10 text-danger",
  warning: "bg-warning/10 text-warning",
} as const;

export function NoticePill({
  tone,
  children,
  actions,
  onDismiss,
  testId,
  title,
  compact = false,
}: {
  tone: NoticeTone;
  children: ReactNode;
  /** 行内小动作（复制没有；提交冲突的"跳过校验 / 放弃并刷新"用）。 */
  actions?: ReactNode;
  /** 传了才显示关闭按钮；临时结果（成功）不传，靠自动消失。 */
  onDismiss?: () => void;
  testId?: string;
  /** 长内容（例如校验用的 SQL）放这里，鼠标悬停可看，不撑开胶囊。 */
  title?: string;
  compact?: boolean;
}) {
  const Icon = TONE_ICON[tone];
  return (
    <NotificationSurface
      data-testid={testId}
      title={title}
      className={cn("overlay-enter", compact ? "!w-fit !max-w-[min(280px,calc(100vw-2rem))] !rounded-xl !px-3 !py-2 md:!w-fit" : "!w-fit !max-w-full !rounded-xl !p-3 md:!w-fit")}
    >
      <div className="flex flex-wrap items-center gap-2 text-12 font-medium">
      <span className={cn("grid size-5 shrink-0 place-items-center rounded-full", TONE_TINT[tone])}>
        <Icon size={13} />
      </span>
      <span className="min-w-0 flex-1 break-words leading-snug">{children}</span>
      {actions ? <span className="flex flex-wrap items-center gap-1">{actions}</span> : null}
      {onDismiss ? (
        <button
          type="button"
          aria-label="关闭"
          className="shrink-0 rounded-full p-0.5 text-fg-subtle hover:bg-surface-2 hover:text-fg"
          onClick={onDismiss}
        >
          <X size={11} />
        </button>
      ) : null}
      </div>
    </NotificationSurface>
  );
}

/** 复制反馈：`ok` 决定成功/失败色调，其余外观与其它结果提示完全一致。 */
export function CopyNoticeSurface({ ok, children }: { ok: boolean; children: ReactNode }) {
  return (
    <NoticePill tone={ok ? "success" : "danger"} testId="copy-notice" compact>
      {children}
    </NoticePill>
  );
}
