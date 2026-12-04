/**
 * 右侧断连悬浮弹窗：统一承接「服务器未连接 / 连接中 / 重连失败 / 重连成功」反馈。
 *
 * 替代过去分散在聊天顶部、输入框上方与右栏顶部的三条重复横幅：
 * - 新任务欢迎页居中显示，已有对话保持右侧紧凑浮卡；
 * - 点击「重新连接」后就地呈现旋转加载、失败原因重试或连接成功短暂回执；
 * - 用户想专注读历史时可一键折成右上角极简胶囊，随时点开重连。
 */
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  RefreshCw,
  Server,
  Unplug,
  X,
} from "@/components/icons";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/cn";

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
  onSelectServer,
}: ServerConnectionPopoverProps) {
  const { t } = useTranslation();
  const [minimized, setMinimized] = useState(false);

  // 切到连接中、报错或刚连上时自动展开，确保用户立刻看到状态反馈。
  useEffect(() => {
    if (reconnecting || reconnectError || reconnectedName) {
      setMinimized(false);
    }
  }, [reconnecting, reconnectError, reconnectedName]);

  // 恢复正常连接且没有成功回执时复位折叠状态。
  useEffect(() => {
    if (!disconnected && !reconnectedName) {
      setMinimized(false);
    }
  }, [disconnected, reconnectedName]);

  if (!disconnected && !reconnectedName) return null;

  // 重连成功短暂回执：由上层定时器自动收起。
  if (!disconnected && reconnectedName) {
    return (
      <div
        role="status"
        aria-live="polite"
        data-testid="server-connection-popover"
        data-state="reconnected"
        className={cn("pointer-events-auto absolute z-30 flex w-[280px] max-w-[calc(100%-24px)] items-start gap-2.5 rounded-xl border border-success/40 bg-surface-1/95 p-3 shadow-[0_10px_30px_-8px_rgba(15,23,42,0.18)] backdrop-blur-md", centered ? "left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2" : "right-3 top-3")}
      >
        <CheckCircle2 size={15} className="mt-0.5 shrink-0 text-success" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <p className="truncate text-12 font-medium text-fg">
            {t("已重新连接到 {{name}}", { name: reconnectedName })}
          </p>
          <p className="mt-0.5 text-11 text-fg-muted">{t("已连接，可以继续发送与执行")}</p>
        </div>
      </div>
    );
  }

  // 用户手动收起：留一枚轻量右侧胶囊，随时一键重连或展开。
  if (minimized) {
    return (
      <div
        role="status"
        data-testid="server-connection-pill"
        className="pointer-events-auto absolute right-3 top-3 z-30 flex items-center gap-1.5 rounded-full border border-line/70 bg-surface-1/95 py-1 pl-2.5 pr-1.5 shadow-[0_6px_18px_-6px_rgba(15,23,42,0.16)] backdrop-blur-md"
      >
        <span className="size-1.5 shrink-0 rounded-full bg-danger" aria-hidden="true" />
        <button
          type="button"
          onClick={() => setMinimized(false)}
          className="cursor-pointer text-11 text-fg-muted transition-colors hover:text-fg"
        >
          {t("未连接")}
        </button>
        {serverExists ? (
          <Button size="xs" variant="primary" className="h-5 rounded-full px-2 text-10" onClick={onReconnect}>
            {t("重新连接")}
          </Button>
        ) : (
          onSelectServer && (
            <Button size="xs" variant="secondary" className="h-5 rounded-full px-2 text-10" onClick={onSelectServer}>
              {t("选择服务器")}
            </Button>
          )
        )}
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
        "pointer-events-auto absolute z-30 w-[292px] max-w-[calc(100%-24px)] rounded-xl border bg-surface-1/95 p-3 shadow-[0_10px_30px_-8px_rgba(15,23,42,0.18)] backdrop-blur-md transition-colors",
        centered ? "left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2" : "right-3 top-3",
        reconnecting
          ? "border-accent/40"
          : reconnectError
            ? "border-danger/45"
            : "border-line/75",
      )}
    >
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
              : reconnectError
                ? t("重新连接失败")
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
                ? reconnectError
                : !serverExists
                  ? t("原服务器已删除，请选择其他服务器")
                  : t("可查看历史，重连后继续执行")}
          </p>
        </div>

        {!reconnecting && (
          <button
            type="button"
            aria-label={t("收起提示")}
            onClick={() => setMinimized(true)}
            className="grid size-5 shrink-0 cursor-pointer place-items-center rounded-md text-fg-subtle transition-colors hover:bg-fg/[0.08] hover:text-fg"
          >
            <X size={12} aria-hidden="true" />
          </button>
        )}
      </div>

      <div className="mt-2.5 flex items-center justify-end gap-1.5">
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
    </div>
  );
}
