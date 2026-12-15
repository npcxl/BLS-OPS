import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { McpServerView } from "@/api/types/mcp";
import { CheckCircle2, Download, Loader2, TriangleAlert } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Modal } from "@/components/ui/modal";
import { clearDownloadHistory, inProgress, useMcpDownloads, type McpDownload } from "../mcp-downloads";

import { needsAuth } from "./McpAuthorization";
import "./mcp-progress.css";

export function McpProgressBar({ label }: { label: string }) {
  return (
    <div role="progressbar" aria-label={label} className="mt-1 h-1 overflow-hidden rounded-full bg-surface-active">
      <div className="mcp-progress-bar h-full w-1/3 rounded-full bg-accent/70" />
    </div>
  );
}

export function McpDownloads({ servers, onRetry, onAuthorize }: {
  servers: McpServerView[] | null;
  onRetry: (server: McpServerView) => void;
  onAuthorize: (server: McpServerView) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const items = useMcpDownloads();
  const active = items.filter(inProgress);
  const busy = active.length > 0;
  const [, tick] = useState(0);
  useEffect(() => {
    if (!busy) return;
    const timer = window.setInterval(() => tick((value) => value + 1), 1000);
    return () => window.clearInterval(timer);
  }, [busy]);

  if (!items.length) return null;
  const seconds = (item: McpDownload) => Math.max(0, Math.floor((Date.now() - item.startedAt) / 1000));
  const status = (item: McpDownload) => {
    if (item.phase === "saving") return t("正在保存连接…");
    if (item.phase === "connecting") return item.local ? t("下载并连接中…") : t("正在连接服务…");
    return t(item.result ?? "未验证");
  };
  const failed = items.filter((item) => item.phase === "attention").length;
  const first = active[0];
  return (
    <>
      <Button
        data-testid="mcp-downloads"
        variant="secondary"
        size="sm"
        className="max-w-full"
        title={t("下载与连接")}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen(true)}
      >
        {busy ? <Loader2 size={14} className="animate-spin motion-reduce:animate-none" />
          : failed ? <TriangleAlert size={14} className="text-warning" /> : <Download size={14} />}
        {first ? (
          <>
            <span className="max-w-[min(20vw,180px)] truncate">{first.name}</span>
            <span>{active.length > 1 ? t("{{count}} 项进行中", { count: active.length }) : status(first)}</span>
            {active.length === 1 && <span aria-hidden className="tabular-nums text-fg-muted">{seconds(first)}s</span>}
          </>
        ) : (
          <span>{t("下载与连接")} · {failed ? t("{{count}} 项需处理", { count: failed }) : items.length}</span>
        )}
      </Button>
      <Modal
        open={open}
        title={t("下载与连接")}
        onClose={() => setOpen(false)}
        footer={items.length > active.length && (
          <Button variant="ghost" size="sm" onClick={() => {
            if (!busy) setOpen(false);
            clearDownloadHistory();
          }}>{t("清除已结束记录")}</Button>
        )}
      >
        <div className="max-h-[55vh] overflow-y-auto divide-y divide-line/60" data-testid="mcp-download-list">
          {items.map((item) => {
            const server = servers?.find(({ id }) => id === item.serverId);
            const running = inProgress(item);
            const attention = item.phase === "attention";
            return (
              <div key={item.token} className="flex items-center gap-3 py-3">
                {running ? <Loader2 className="animate-spin motion-reduce:animate-none" size={16} />
                  : attention ? <TriangleAlert size={16} className="text-warning" /> : <CheckCircle2 size={16} className="text-success" />}
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-13 font-medium text-fg">
                    <span className="min-w-0 flex-1 break-words">{item.name}</span>
                    {running && <span className="text-11 tabular-nums text-fg-muted">{seconds(item)}s</span>}
                  </div>
                  <div role="status" className="mt-1 text-12 text-fg-muted">
                    {item.phase === "connecting" && item.local
                      ? t("正在连接本地服务，首次运行可能需要下载依赖或镜像。")
                      : status(item)}
                  </div>
                  {running && <McpProgressBar label={item.name} />}
                </div>
                {attention && server?.enabled && (needsAuth(server) ? (
                  <Button size="sm" variant="secondary" onClick={() => {
                    setOpen(false);
                    onAuthorize(server);
                  }}>{t("配置授权")}</Button>
                ) : (
                  <Button size="sm" variant="secondary" onClick={() => onRetry(server)}>{t("重试")}</Button>
                ))}
              </div>
            );
          })}
        </div>
      </Modal>
    </>
  );
}
