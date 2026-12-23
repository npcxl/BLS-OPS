import { onMac } from "@/platform/macos/bridge";
import { startFileDrag } from "@/platform/macos/finder";
import { memo, useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { CornerDownLeft } from "@/components/icons";
import { useTranslation } from "react-i18next";
import type { RemoteFileEntry } from "@/api/ops-api";
import { cn } from "@/lib/cn";
import { formatTime } from "@/lib/format";
import { useDirSizeStore } from "@/stores/dir-size-store";
import { EntryIcon } from "./EntryIcon";
import { dirSizeSummary, fileSizeLabel } from "./utils";

/**
 * 就地重命名（像资源管理器那样在行内改名，而不是弹窗）。
 *
 * 单独成组件的原因：它的 `draft` 必须在**进入编辑那一刻**用当前文件名初始化，
 * 而 `FileRow` 是一直挂着的 —— 在 `FileRow` 里 `useState(initial)` 只会拿到
 * 首次挂载时的空值。组件只在编辑态挂载，state 初始化时机自然正确。
 */
function RenameRow({
  entry,
  initial,
  onSubmit,
  onCancel,
}: {
  entry: RemoteFileEntry;
  initial: string;
  onSubmit: (entry: RemoteFileEntry, name: string) => boolean;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState(initial);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    input.focus();
    // 与资源管理器一致：文件选中主干（保留扩展名），目录全选整个名称（v1.2.0 不截断）。
    const dot = entry.kind === "directory" ? -1 : initial.lastIndexOf(".");
    input.setSelectionRange(0, dot > 0 ? dot : initial.length);
  }, [entry.kind, initial]);

  const commit = (fromBlur = false) => {
    if (!onSubmit(entry, draft)) {
      if (fromBlur) {
        // 失焦时名字非法：直接取消退出编辑，避免强行抢焦点导致死循环。
        onCancel();
        return;
      }
      // Enter 提交时名字不合法：留在编辑态，重新聚焦继续改（父层会给出原因）。
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  };

  return (
    <div className="flex w-full items-center gap-2 rounded-control bg-fg/[0.09] px-2 py-1">
      <EntryIcon entry={entry} />
      <input
        ref={inputRef}
        value={draft}
        aria-label={t("Rename")}
        className="h-6 min-w-0 flex-1 rounded-badge border border-line-strong bg-surface-1 px-1.5 text-12 text-fg outline-none focus:ring-2 focus:ring-focus/40"
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            commit(false);
          } else if (event.key === "Escape") {
            event.preventDefault();
            onCancel();
          }
        }}
        onBlur={() => commit(true)}
      />
    </div>
  );
}

/**
 * One row of the listing. Memoised because the list can hold thousands of
 * entries: hovering, selecting and right-clicking must not re-render all of
 * them. Every callback it receives is stable.
 */
export const FileRow = memo(function FileRow({
  sessionId,
  entry,
  selected,
  renaming = false,
  renameInitial = "",
  onRenameSubmit,
  onRenameCancel,
  onSelect,
  onOpen,
  onContextMenu,
}: {
  sessionId: string;
  entry: RemoteFileEntry;
  selected: boolean;
  /** 该行是否处于就地重命名状态。 */
  renaming?: boolean;
  /** 进入编辑时的文件名（只在 renaming 时读）。 */
  renameInitial?: string;
  /** 返回 false 表示名字不合法，行内保持编辑态。 */
  onRenameSubmit?: (entry: RemoteFileEntry, name: string) => boolean;
  onRenameCancel?: () => void;
  onSelect: (entry: RemoteFileEntry, event?: ReactMouseEvent) => void;
  onOpen: (entry: RemoteFileEntry) => void;
  onContextMenu: (event: ReactMouseEvent, entry: RemoteFileEntry) => void;
}) {
  // Subscribe only to this directory's size result: a size event for another
  // path must not re-render this row.
  const dirSize = useDirSizeStore((state) =>
    entry.kind === "directory" ? state.get(sessionId, entry.path) : undefined,
  );

  if (renaming && onRenameSubmit && onRenameCancel) {
    return (
      <RenameRow
        entry={entry}
        initial={renameInitial || entry.name}
        onSubmit={onRenameSubmit}
        onCancel={onRenameCancel}
      />
    );
  }

  return (
    <button
      type="button"
      role="option"
      aria-selected={selected}
      data-kind={entry.kind}
      className={cn(
        "group flex w-full cursor-pointer items-center gap-2 rounded-control px-2 py-1 text-left transition-colors duration-100",
        selected
          ? "bg-fg/[0.09] hover:bg-fg/[0.12]"
          : "hover:bg-fg/[0.05]",
      )}
      onPointerDown={onMac() ? (event) => startFileDrag(event, sessionId, entry) : undefined}
      onClick={event => onMac() ? onSelect(entry, event) : onSelect(entry)}
      onDoubleClick={() => onOpen(entry)}
      /*
       * 鼠标按下**不抢焦点**。
       *
       * `<button>` 获得焦点时浏览器会把元素滚进可视区：行只露出一半时点一下，
       * 列表会"跳"一下，第二下双击就落到位移后的另一行上。这里阻止按钮自动
       * 聚焦，点击后由 `RemoteFileList` 调用 `focus({ preventScroll: true })`
       * 将键盘焦点交回列表容器。
       */
      onMouseDown={(event) => event.preventDefault()}
      onContextMenu={(event) => onContextMenu(event, entry)}
    >
      <EntryIcon entry={entry} />
      <span className="min-w-0 flex-1">
        <span
          className={cn(
            "block truncate text-12 leading-[18px]",
            entry.kind === "directory" ? "font-medium text-fg" : "text-fg-muted",
          )}
          title={entry.path}
        >
          {entry.name}
          {entry.kind === "symlink" && <span className="ml-1 text-fg-subtle">→</span>}
        </span>
        <span className="block truncate text-10 leading-[14px] tabular-nums text-fg-subtle">
          {entry.kind === "directory"
            ? dirSizeSummary(dirSize)
            : `${fileSizeLabel(entry)} · ${formatTime(entry.modified_at)}`}
        </span>
      </span>
      {entry.kind === "directory" && (
        <CornerDownLeft
          size={11}
          className="shrink-0 text-fg-subtle opacity-0 transition-opacity group-hover:opacity-100"
        />
      )}
    </button>
  );
});
