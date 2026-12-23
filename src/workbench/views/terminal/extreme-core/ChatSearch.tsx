import { nativeReady } from "@/platform/macos/bridge";
import { useNativeSearch } from "@/platform/macos/search";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { ArrowDown, ArrowUp, CornerDownLeft, MessageSquare, Search, X } from "@/components/icons";
import { OVERLAY_Z, useOverlayLayer } from "@/components/ui/overlay";
import { useOverlayFocusTrap } from "@/hooks/use-overlay-focus-trap";
import { cn } from "@/lib/cn";
import { chatTime } from "./format-time";
import { displayTitle, type ExtremeWorkspace } from "./workspace-history";

type Props = {
  entries: ExtremeWorkspace[];
  currentId: string | null;
  onOpen: (workspaceId: string, messageId?: string) => void;
  onClose: () => void;
};

type Result = {
  entry: ExtremeWorkspace;
  title: string;
  server: string;
  messageId?: string;
  excerpt?: string;
  rank: number;
};

// 输入已按活跃时间排序。每个对话只展示一次，不索引草稿、工具原始输出或内部上下文。
function matches(entries: ExtremeWorkspace[], term: string): Result[] {
  const results: Result[] = [];
  for (const entry of entries) {
    const title = displayTitle(entry);
    if (!title && !entry.messages.length) continue;
    const server = entry.server || entry.host || "";
    if (!term) {
      results.push({ entry, title, server, rank: 0 });
      continue;
    }
    const at = title.toLowerCase().indexOf(term);
    if (at >= 0) {
      results.push({ entry, title, server, rank: at === 0 ? 0 : 1 });
      continue;
    }
    if (server.toLowerCase().includes(term) || entry.host?.toLowerCase().includes(term)) {
      results.push({ entry, title, server: server.toLowerCase().includes(term) ? server : entry.host!, rank: 2 });
      continue;
    }
    for (let i = entry.messages.length - 1; i >= 0; i--) {
      const message = entry.messages[i];
      const text = message.text || "";
      const pos = text.toLowerCase().indexOf(term);
      if (pos < 0) continue;
      results.push({ entry, title, server, messageId: message.id, excerpt: excerpt(text, pos), rank: 3 });
      break;
    }
  }
  return results.sort((a, b) => a.rank - b.rank);
}

function excerpt(text: string, at: number) {
  const start = Math.max(0, at - 18);
  return (start ? "…" : "") + text.slice(start, start + 150);
}

function highlight(text: string, term: string) {
  const at = term ? text.toLowerCase().indexOf(term) : -1;
  if (at < 0) return text.slice(0, 150);
  const visible = excerpt(text, at);
  const pos = visible.toLowerCase().indexOf(term);
  if (pos < 0) return visible;
  return <>{visible.slice(0, pos)}<mark className="rounded-sm bg-warning/20 font-medium text-fg">
    {visible.slice(pos, pos + term.length)}
  </mark>{visible.slice(pos + term.length)}</>;
}

export function ChatSearch(props: Props) {
  const native = useNativeSearch(true, props.onClose, term =>
    matches(props.entries, term).map(row => ({
      id: "conversation-" + row.entry.id,
      title: row.title || row.server,
      description: row.excerpt,
      category: row.server || "Work",
      onSelect: () => props.onOpen(row.entry.id, row.messageId),
    })),
  );
  return native ? null : <WebChatSearch {...props} />;
}

function WebChatSearch({ entries, currentId, onOpen, onClose }: Props) {
  const { t } = useTranslation();
  const layer = useOverlayLayer(true, "chat-search");
  const panelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const selectedRef = useRef<HTMLDivElement>(null);
  useOverlayFocusTrap({ open: true, panelRef, layerId: layer.id, onRequestClose: onClose });
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string>();
  const term = query.trim().toLowerCase();
  const results = useMemo(() => matches(entries, term), [entries, term]);
  const index = Math.max(0, results.findIndex((row) => row.entry.id === selectedId));
  const active = results[index];
  const listId = useId();
  const pick = (row: Result) => onOpen(row.entry.id, row.messageId);
  useEffect(() => {
    selectedRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [index, term]);

  return createPortal(
    <div className="overlay-scrim fixed inset-0 flex items-start justify-center bg-black/20 px-4 pt-[13vh] backdrop-blur-[2px]"
      style={{ zIndex: OVERLAY_Z.commandPalette }}
      onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={panelRef} role="dialog" aria-modal="true" data-toolbar-transient={nativeReady() ? "" : undefined} aria-label={t("搜索对话")}
        className="overlay-enter flex max-h-[78vh] w-full max-w-[640px] flex-col overflow-hidden rounded-[18px] border border-line/70 bg-surface-1 text-fg shadow-[0_20px_80px_-14px_rgb(0_0_0/0.28)]"
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) {
            e.stopPropagation();
            return;
          }
          if (e.target !== inputRef.current) return;
          if (e.key === "Enter" && active) {
            e.preventDefault();
            if (!e.repeat) pick(active);
          } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && results.length) {
            e.preventDefault();
            const next = index + (e.key === "ArrowDown" ? 1 : -1);
            setSelectedId(results[(next + results.length) % results.length].entry.id);
          }
        }}>
        <div className="flex h-14 shrink-0 items-center gap-3 border-b border-line/60 px-4">
          <Search size={18} className="shrink-0 text-fg-muted" />
          <input ref={inputRef} type="text" role="combobox" aria-expanded="true" aria-autocomplete="list"
            aria-label={t("搜索对话")} aria-controls={listId} aria-activedescendant={active ? listId + index : undefined}
            className="h-full min-w-0 flex-1 bg-transparent text-[15px] text-fg outline-none placeholder:text-fg-subtle"
            placeholder={t("搜索对话、消息或服务器…")} value={query} autoComplete="off" spellCheck={false}
            onChange={(e) => { setQuery(e.target.value); setSelectedId(undefined); }} />
          {query && <button type="button" aria-label={t("清空")} className="rounded-full p-1 text-fg-muted hover:bg-fg/10"
            onClick={() => { setQuery(""); setSelectedId(undefined); inputRef.current?.focus(); }}><X size={14} /></button>}
          <button type="button" aria-label={t("Close")} onClick={onClose}
            className="rounded-md border border-line bg-fg/[.025] px-1.5 py-0.5 text-11 text-fg-muted hover:bg-fg/10">Esc</button>
        </div>
        <div className="shrink-0 px-5 pb-1 pt-3 text-11 font-medium text-fg-muted" role="status">
          {term ? t("找到 {{count}} 条对话", { count: results.length }) : t("最近的对话")}
        </div>
        <div role="listbox" id={listId} aria-label={t("搜索对话")}
          className="min-h-0 overflow-y-auto overscroll-contain px-2 pb-2">
          {results.map((row, i) => (
            <div key={row.entry.id} ref={i === index ? selectedRef : undefined} role="option"
              id={listId + i} aria-selected={i === index}
              className={cn("flex min-h-12 cursor-pointer items-center gap-3 rounded-[10px] px-3 py-2.5",
                i === index && "bg-fg/[.065]")}
              onMouseMove={() => { if (i !== index) setSelectedId(row.entry.id); }}
              onMouseDown={(e) => e.preventDefault()} onClick={() => pick(row)}>
              <MessageSquare size={15} strokeWidth={1.7} className="shrink-0 text-fg-muted" />
              <div className="min-w-0 flex-1">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="truncate text-13 font-medium">{highlight(row.title || t("未命名对话"), term)}</span>
                  {row.entry.id === currentId && <span aria-label={t("当前对话")} title={t("当前对话")}
                    className="size-1.5 shrink-0 rounded-full bg-accent" />}
                </div>
                {row.excerpt && <div className="mt-0.5 truncate text-12 text-fg-muted">{highlight(row.excerpt, term)}</div>}
              </div>
              <span className="max-w-[24%] truncate text-12 text-fg-muted">{highlight(row.server, term)}</span>
              <span className="shrink-0 text-11 tabular-nums text-fg-subtle max-[500px]:hidden">
                {chatTime(row.entry.updatedAt, t)}
              </span>
            </div>
          ))}
          {!active && <div className="flex flex-col items-center gap-1 px-3 py-10 text-13">
            <span>{term ? t("没有找到匹配的对话") : t("还没有对话")}</span>
            {term && <span className="text-12 text-fg-muted">{t("试试其他关键词或服务器名称")}</span>}
          </div>}
        </div>
        {active && <div className="flex shrink-0 items-center justify-end gap-1 border-t border-line/60 px-4 py-2.5 text-11 text-fg-muted">
          <ArrowUp size={12} /><ArrowDown size={12} />{t("切换结果")}
          <CornerDownLeft size={12} className="ml-3" />{t("打开对话")}
        </div>}
      </div>
    </div>, document.body,
  );
}
