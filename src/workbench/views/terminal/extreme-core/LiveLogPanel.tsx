import { onMac } from "@/platform/macos/bridge";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Copy, Pause, Play, Search, Square } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { ExtremeIconButton } from "./ExtremeIconButton";
import type { LogSource } from "@/api/types/panel";
import { filterLines, visibleLines } from "./log-buffer";
import { activeLogFor, useLogStreamStore } from "./log-stream-store";
import { VscodeIcon, logSourceIconKey } from "./FileKindIcon";
import { useChatScroll } from "./use-chat-scroll";

/**
 * 实时日志面板。
 *
 * 数据来自 `log-stream-store`（应用级）：收起右栏也不会断，切走再回来还在。
 * 这里只负责展示与"暂停 / 跟随 / 过滤 / 停止"。
 */
export function LiveLogPanel({
  workspaceId,
  sessionId,
  serverId,
  source,
  onChangeSource,
}: {
  workspaceId: string;
  sessionId: string;
  serverId: string | null;
  source: LogSource;
  onChangeSource?: () => void;
}) {
  const { t } = useTranslation();
  const stream = useLogStreamStore((state) => activeLogFor(state, workspaceId));
  const start = useLogStreamStore((state) => state.start);
  const stop = useLogStreamStore((state) => state.stop);
  const pause = useLogStreamStore((state) => state.pause);
  const resume = useLogStreamStore((state) => state.resume);
  const [query, setQuery] = useState("");
  const paused = stream?.paused ?? false;
  const { ref: listRef, follow, scrollToBottom } = useChatScroll(true, !paused);

  // 这条对话还没有流 / 来源换了：开一条新的（独立于问答任务）。
  useEffect(() => {
    if (!stream || stream.sessionId !== sessionId || stream.source.kind !== source.kind ||
      JSON.stringify(stream.source) !== JSON.stringify(source)) {
      start({ workspaceId, serverId, sessionId, source });
    }
  }, [workspaceId, serverId, sessionId, source, stream, start]);

  const lines = useMemo(
    () => filterLines(visibleLines(stream?.lines ?? []), query),
    [stream?.lines, query],
  );

  useEffect(() => {
    follow();
  }, [lines, follow]);

  const copyLogs = () => {
    const el = listRef.current;
    const sel = typeof window !== "undefined" ? window.getSelection() : null;
    const selected =
      el && sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)
        ? sel.toString()
        : "";
    const payload = selected || lines.join("\n");
    if (!payload) return;
    void copyTextWithFeedback(payload);
  };

  const status = stream?.status ?? "connecting";

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1 border-b border-line/70 px-2 py-1.5">
        {/* 来源图标：Docker 容器 / systemd 单元（按服务名认品牌）/ 日志文件。 */}
        <VscodeIcon iconKey={logSourceIconKey(source)} size={13} />
        <span className="min-w-0 flex-1 truncate text-11 text-fg-muted" title={source.label}>
          {source.label}
        </span>
        {onChangeSource && (
          <Button variant="ghost" size="xs" onClick={onChangeSource}>
            {t("切换日志来源")}
          </Button>
        )}
        <ExtremeIconButton
          label={t("复制日志")}
          icon={Copy}
          iconSize={12}
          disabled={lines.length === 0}
          onClick={copyLogs}
        />
        <ExtremeIconButton
          label={paused ? t("继续跟随") : t("暂停滚动")}
          icon={paused ? Play : Pause}
          iconSize={12}
          onClick={() => {
            if (paused) {
              resume(stream!.id);
              scrollToBottom();
            } else if (stream) {
              pause(stream.id);
            }
          }}
        />
        <ExtremeIconButton
          label={t("停止监听")}
          icon={Square}
          iconSize={12}
          disabled={status === "stopped"}
          onClick={() => stream && stop(stream.id)}
        />
      </div>

      <div className="flex items-center gap-1 border-b border-line/70 px-2 py-1">
        <Search size={12} className="shrink-0 text-fg-subtle" />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={t("过滤日志…")}
          aria-label={t("过滤日志")}
          className="min-w-0 flex-1 bg-transparent text-11 text-fg outline-none placeholder:text-fg-subtle"
        />
        {paused && (stream?.unseen ?? 0) > 0 && (
          <span className="shrink-0 text-10 text-warning">
            {t("已暂停，新增 {{n}} 行", { n: stream!.unseen })}
          </span>
        )}
      </div>

      {status === "error" && (
        <div role="status" className="border-b border-danger/40 bg-danger/10 px-2 py-1 text-10 text-danger">
          {stream?.error || t("日志连接已中断")}
          <button
            type="button"
            className="ml-2 underline"
            onClick={() => stream && stop(stream.id)}
          >
            {t("关闭这条日志")}
          </button>
        </div>
      )}

      <div
        ref={listRef}
        data-mac-log={onMac() ? "" : undefined}
        role="log"
        data-selectable=""
        aria-live={paused ? "off" : "polite"}
        className="extreme-core-live-log min-h-0 flex-1 overflow-auto px-3 py-2 text-[12.5px] leading-[1.6] text-fg/92 select-text cursor-text"
      >
        {lines.length === 0 ? (
          <p className="select-none cursor-default text-fg-subtle">
            {status === "connecting" ? t("正在连接日志…") : t("还没有日志")}
          </p>
        ) : (
          lines.map((line, index) => (
            // 日志行可以重复，index 是唯一稳定的键（行会被上限裁掉）。
            <div
              key={`${index}-${line.slice(0, 12)}`}
              className="whitespace-pre-wrap break-all select-text cursor-text"
            >
              {line}
            </div>
          ))
        )}
      </div>

      {status === "stopped" && (
        <div className="flex items-center gap-1 border-t border-line/70 px-2 py-1 text-10 text-fg-subtle">
          <span className="min-w-0 flex-1 truncate">
            {t("已停止监听（服务器上的进程已释放）")}
          </span>
          <Button
            variant="ghost"
            size="xs"
            onClick={() => start({ workspaceId, serverId, sessionId, source })}
          >
            {t("重新开始监听")}
          </Button>
        </div>
      )}
    </div>
  );
}
