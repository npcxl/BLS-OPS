import { useFileSelection } from "@/platform/macos/selection";
import { onMac } from "@/platform/macos/bridge";
import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import type { RemoteFileEntry } from "@/api/ops-api";
import { FileRow } from "./FileRow";
import { isEditableTarget } from "./utils";

/** 超过该条目数启用虚拟窗口渲染，避免数千文件目录挂载过多 DOM。 */
export const VIRTUALIZE_THRESHOLD = 80;
/** 单行固定高度（两行文字 + 紧凑内边距，与 FileRow 匹配）。 */
export const FILE_ROW_HEIGHT = 42;
const OVERSCAN = 12;

export interface RemoteFileListProps {
  sessionId: string;
  cwd: string | null;
  entries: readonly RemoteFileEntry[];
  selected: string | null;
  renaming: { path: string; name: string } | null;
  onSelect: (entry: RemoteFileEntry) => void;
  onClearSelection: () => void;
  onOpen: (entry: RemoteFileEntry) => void;
  onContextMenu: (event: ReactMouseEvent, entry: RemoteFileEntry) => void;
  onBackgroundContextMenu: (event: ReactMouseEvent) => void;
  onRenameSubmit: (entry: RemoteFileEntry, name: string) => boolean;
  onRenameCancel: () => void;
  onKeyDown: (event: ReactKeyboardEvent) => void;
  /** 可选空状态 / 加载 / 错误占位内容（非列表态时渲染）。 */
  emptyOverlay?: ReactNode;
  showList: boolean;
}

/**
 * 远程文件滚动容器 + 大目录虚拟窗口 + 键盘列表导航。
 *
 * - 鼠标点击某行时用 `focus({ preventScroll: true })` 把焦点拉回列表容器，
 *   修复以前点击后按 Enter / F2 / Delete / Backspace 误发到终端的问题；
 * - 支持 ↑ / ↓ / Home / End / PageUp / PageDown 快速移动选中项并自动滚入视口；
 * - 切换目录时自动回到顶部。
 */
export const RemoteFileList = memo(function RemoteFileList({
  sessionId,
  cwd,
  entries,
  selected,
  renaming,
  onSelect,
  onClearSelection,
  onOpen,
  onContextMenu,
  onBackgroundContextMenu,
  onRenameSubmit,
  onRenameCancel,
  onKeyDown,
  emptyOverlay,
  showList,
}: RemoteFileListProps) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(480);

  const virtualized = showList && entries.length > VIRTUALIZE_THRESHOLD;

  // 切换目录时重置滚动位置。
  useEffect(() => {
    const el = scrollerRef.current;
    if (el) el.scrollTop = 0;
    setScrollTop(0);
  }, [cwd]);

  // 追踪可视区高度，仅在虚拟化启用时监听 ResizeObserver。
  useEffect(() => {
    const el = scrollerRef.current;
    if (!el || !virtualized) return;
    const update = () => {
      const next = el.clientHeight;
      if (next > 0) setViewportHeight((prev) => (prev === next ? prev : next));
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [virtualized]);

  const scrollIndexIntoView = useCallback(
    (index: number) => {
      const el = scrollerRef.current;
      if (!el || index < 0) return;
      if (virtualized) {
        const top = index * FILE_ROW_HEIGHT;
        const bottom = top + FILE_ROW_HEIGHT;
        if (top < el.scrollTop) {
          el.scrollTop = top;
        } else if (bottom > el.scrollTop + el.clientHeight) {
          el.scrollTop = Math.max(0, bottom - el.clientHeight);
        }
        return;
      }
      const row = el.querySelector<HTMLElement>(`[data-row-index="${index}"]`);
      row?.scrollIntoView({ block: "nearest" });
    },
    [virtualized],
  );

  const selection = useFileSelection(entries, selected, onSelect, onClearSelection);
  const handleRowSelect = useCallback(
    (entry: RemoteFileEntry, event?: ReactMouseEvent) => {
      selection.click(entry, event);
      // FileRow 阻止了 mousedown 默认聚焦（避免双击跳行），这里手动把焦点
      // 交回滚动容器且不触发自动滚动，使键盘快捷键立即可用。
      scrollerRef.current?.focus({ preventScroll: true });
    },
    [selection.click],
  );

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent) => {
      if (isEditableTarget(event.target)) return;
      if (selection.key(event)) return;
      if (showList && entries.length > 0 && !event.ctrlKey && !event.metaKey && !event.altKey) {
        const currentIndex = selected ? entries.findIndex((item) => item.path === selected) : -1;
        let nextIndex: number | null = null;
        if (event.key === "ArrowDown") {
          nextIndex = currentIndex < 0 ? 0 : Math.min(entries.length - 1, currentIndex + 1);
        } else if (event.key === "ArrowUp") {
          nextIndex =
            currentIndex < 0 ? entries.length - 1 : Math.max(0, currentIndex - 1);
        } else if (event.key === "Home") {
          nextIndex = 0;
        } else if (event.key === "End") {
          nextIndex = entries.length - 1;
        } else if (event.key === "PageDown") {
          const step = Math.max(1, Math.floor(viewportHeight / FILE_ROW_HEIGHT) - 1);
          nextIndex =
            currentIndex < 0 ? 0 : Math.min(entries.length - 1, currentIndex + step);
        } else if (event.key === "PageUp") {
          const step = Math.max(1, Math.floor(viewportHeight / FILE_ROW_HEIGHT) - 1);
          nextIndex = currentIndex < 0 ? 0 : Math.max(0, currentIndex - step);
        }
        if (nextIndex !== null) {
          event.preventDefault();
          const target = entries[nextIndex];
          if (target) {
            selection.click(target);
            scrollIndexIntoView(nextIndex);
          }
          return;
        }
      }
      onKeyDown(event);
    },
    [entries, onKeyDown, selection, scrollIndexIntoView, selected, showList, viewportHeight],
  );

  const totalHeight = entries.length * FILE_ROW_HEIGHT;
  const startIndex = virtualized
    ? Math.max(0, Math.floor(scrollTop / FILE_ROW_HEIGHT) - OVERSCAN)
    : 0;
  const endIndex = virtualized
    ? Math.min(
        entries.length,
        Math.ceil((scrollTop + viewportHeight) / FILE_ROW_HEIGHT) + OVERSCAN,
      )
    : entries.length;
  const slice = virtualized ? entries.slice(startIndex, endIndex) : entries;

  return (
    <div
      ref={scrollerRef}
      tabIndex={0}
      role="listbox"
      aria-multiselectable={onMac() ? true : undefined}
      onContextMenuCapture={onMac() ? selection.reset : undefined}
      aria-label="Files"
      className="page-scroll ops-scroll min-h-0 flex-1 outline-none"
      onScroll={virtualized ? (event) => setScrollTop(event.currentTarget.scrollTop) : undefined}
      onKeyDown={handleKeyDown}
      onContextMenu={onBackgroundContextMenu}
      onClick={(event) => {
        if (event.target === event.currentTarget) { selection.reset(); onClearSelection(); }
      }}
    >
      {emptyOverlay}

      {showList && entries.length > 0 && (
        virtualized ? (
          <div className="relative px-1.5 py-1" style={{ height: totalHeight + 8 }}>
            <div
              className="absolute inset-x-1.5 top-1"
              style={{ transform: `translateY(${startIndex * FILE_ROW_HEIGHT}px)` }}
            >
              {slice.map((entry, offset) => (
                <div
                  key={entry.path}
                  data-row-index={startIndex + offset}
                  style={{ height: FILE_ROW_HEIGHT }}
                  className="flex items-center"
                >
                  <FileRow
                    sessionId={sessionId}
                    entry={entry}
                    selected={selection.paths?.has(entry.path) ?? (entry.path === selected)}
                    renaming={renaming?.path === entry.path}
                    renameInitial={renaming?.path === entry.path ? renaming.name : ""}
                    onRenameSubmit={onRenameSubmit}
                    onRenameCancel={onRenameCancel}
                    onSelect={handleRowSelect}
                    onOpen={onOpen}
                    onContextMenu={onContextMenu}
                  />
                </div>
              ))}
            </div>
          </div>
        ) : (
          <div className="px-1.5 py-1">
            {slice.map((entry, index) => (
              <div key={entry.path} data-row-index={index}>
                <FileRow
                  sessionId={sessionId}
                  entry={entry}
                  selected={selection.paths?.has(entry.path) ?? (entry.path === selected)}
                  renaming={renaming?.path === entry.path}
                  renameInitial={renaming?.path === entry.path ? renaming.name : ""}
                  onRenameSubmit={onRenameSubmit}
                  onRenameCancel={onRenameCancel}
                  onSelect={handleRowSelect}
                  onOpen={onOpen}
                  onContextMenu={onContextMenu}
                />
              </div>
            ))}
          </div>
        )
      )}
    </div>
  );
});
