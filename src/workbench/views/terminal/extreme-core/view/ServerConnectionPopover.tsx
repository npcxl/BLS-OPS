import { usesMacPresentation } from "@/platform/macos/presentation";
/**
 * 右侧断连悬浮弹窗：统一承接「服务器未连接 / 连接中 / 重连失败 / 重连成功」反馈。
 *
 * 替代过去分散在聊天顶部、输入框上方与右栏顶部的三条重复横幅：
 * - 新任务欢迎页居中显示，已有对话保持右侧紧凑浮卡；
 * - 点击「重新连接」后就地呈现旋转加载、失败原因重试或连接成功短暂回执；
 * - 断开期间始终保留重新连接或选择服务器的入口。
 */
import { useEffect, useRef } from "react";
import { authenticationProblem } from "./use-work-reconnect";
import { useTranslation } from "react-i18next";
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  RefreshCw,
  Server,
  Unplug,
} from "@/components/icons";
import { NotificationSurface } from "@/components/ui/notification-surface";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/cn";
import { native } from "@/platform/macos/bridge";

export interface ServerConnectionPopoverProps {
  /** 是否未连接且当前对话绑定了服务器。 */
  disconnected: boolean;
  /** 刚刚重连成功后的短暂展示（带服务器名），结束后自动隐去。 */
  reconnectedName?: string | null;
  /** 新任务欢迎页中将展开的提示放在内容区域中央。 */
  centered?: boolean;
  /** 当前绑定服务器是否仍在服务器列表中。 */
  serverExists: boolean;
  serverName?: string | null;
  reconnecting: boolean;
  reconnectError?: string | null;
  onReconnect: () => void;
  onEdit?: () => void;
  onCredential?: () => void;
  cancelled?: boolean;
  onSelectServer?: () => void;
}

export function ServerConnectionPopover({
  disconnected,
  reconnectedName = null,
  centered = false,
  serverExists,
  serverName,
  reconnecting,
  reconnectError = null,
  onReconnect,
  onEdit, onCredential, cancelled,
  onSelectServer,
}: ServerConnectionPopoverProps) {
  const { t } = useTranslation();
  const notifiedReconnectRef = useRef<string | null>(null);
  const macNativeToast = !disconnected && Boolean(reconnectedName) && usesMacPresentation();

  useEffect(() => {
    if (!macNativeToast || !reconnectedName) {
      notifiedReconnectRef.current = null;
      return;
    }
    if (notifiedReconnectRef.current === reconnectedName) return;
    notifiedReconnectRef.current = reconnectedName;
    void native("toast", {
      title: t("已重新连接到 {{name}}", { name: reconnectedName }),
      body: t("已连接，可以继续发送与执行"),
      tone: "success",
    });
  }, [macNativeToast, reconnectedName, t]);

  if (!disconnected && !reconnectedName) return null;
  if (macNativeToast) return null;

  // 重连成功短暂回执：由上层定时器自动收起。
  if (!disconnected && reconnectedName) {
    return (
      <div
        role="status"
        aria-live="polite"
        data-testid="server-connection-popover"
        data-state="reconnected"
        className={cn("pointer-events-auto absolute z-30 w-[280px] max-w-[calc(100%-24px)]", centered ? "left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2" : "right-3 top-3")}
      >
        <NotificationSurface><div className="flex items-start gap-2.5">
        <CheckCircle2 size={15} className="mt-0.5 shrink-0 text-success" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <p className="truncate text-12 font-medium text-fg">
            {t("已重新连接到 {{name}}", { name: reconnectedName })}
          </p>
          <p className="mt-0.5 text-11 text-fg-muted">{t("已连接，可以继续发送与执行")}</p>
        </div></div></NotificationSurface>
      </div>
    );
  }

  const state = reconnecting
    ? "reconnecting"
    : reconnectError
      ? "error"
      : !serverExists
        ? "missing"
        : "disconnected";

  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="server-connection-popover"
      data-state={state}
      className={cn(
        "pointer-events-auto absolute z-30 w-[292px] max-w-[calc(100%-24px)]",
        centered ? "left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2" : "right-3 top-3",
      )}
    >
      <NotificationSurface className={usesMacPresentation()
        ? "rounded-panel border border-line bg-[Canvas] p-3 shadow-sm"
        : undefined}>
      <div className="flex items-start gap-2.5">
        <span
          className={cn(
            "mt-0.5 grid size-6 shrink-0 place-items-center rounded-lg",
            reconnecting
              ? "bg-accent/12 text-accent"
              : reconnectError || !serverExists
                ? "bg-danger/12 text-danger"
                : "bg-warning/14 text-warning",
          )}
          aria-hidden="true"
        >
          {reconnecting ? (
            <Loader2 size={13} className="animate-spin" />
          ) : reconnectError ? (
            <AlertTriangle size={13} />
          ) : !serverExists ? (
            <Server size={13} />
          ) : (
            <Unplug size={13} />
          )}
        </span>

        <div className="min-w-0 flex-1">
          <p className="truncate text-12 font-medium text-fg">
            {reconnecting
              ? serverName
                ? t("正在重新连接 {{name}}…", { name: serverName })
                : t("正在重新连接服务器…")
              : cancelled ? t("已取消重连")
              : reconnectError
                ? authenticationProblem(reconnectError) ? t("身份验证失败") : t("重新连接失败")
                : !serverExists
                  ? t("原服务器不可用")
                  : serverName
                    ? t("{{name}} 未连接", { name: serverName })
                    : t("服务器未连接")}
          </p>
          <p
            className={cn(
              "mt-0.5 break-words text-11 leading-relaxed",
              reconnectError ? "line-clamp-2 text-danger" : "text-fg-muted",
            )}
            title={reconnectError ?? undefined}
          >
            {reconnecting
              ? t("正在建立 SSH 会话，请稍候…")
              : reconnectError
                ? authenticationProblem(reconnectError)
                  ? t("请检查账号、密码或私钥，更新凭据后再重连。")
                  : reconnectError
                : !serverExists
                  ? t("原服务器已删除，请选择其他服务器")
                  : t("可查看历史，重连后继续执行")}
          </p>
        </div>

      </div>

      <div className="mt-2.5 flex flex-wrap items-center justify-end gap-1.5">
        {serverExists && !reconnecting && onEdit && (
          <Button size="xs" variant="ghost" onClick={onEdit}>{t("编辑服务器")}</Button>
        )}
        {serverExists && !reconnecting && onCredential && (
          <Button size="xs" variant="ghost" onClick={onCredential}>{t("编辑凭据")}</Button>
        )}
        {serverExists ? (
          <Button
            size="xs"
            variant="primary"
            disabled={reconnecting}
            aria-busy={reconnecting || undefined}
            onClick={onReconnect}
          >
            {reconnecting ? (
              <Loader2 size={11} className="animate-spin" aria-hidden="true" />
            ) : (
              <RefreshCw size={11} aria-hidden="true" />
            )}
            {reconnecting ? t("连接中…") : reconnectError ? t("重试连接") : t("重新连接")}
          </Button>
        ) : (
          onSelectServer && (
            <Button size="xs" variant="primary" onClick={onSelectServer}>
              {t("选择服务器")}
            </Button>
          )
        )}
      </div>
      </NotificationSurface>
    </div>
  );
}
