import type { RemoteFileEntry } from "@/api/ops-api";

export type FileSortKey = "name" | "size" | "modified";
export type FileSortDir = "asc" | "desc";

export interface FileListFilterOptions {
  query: string;
  showHidden: boolean;
  sortKey: FileSortKey;
  sortDir: FileSortDir;
}

/**
 * 远程文件列表的纯过滤与排序逻辑。
 *
 * 目录（含指向目录前的常规分组）始终排在文件前面，同组内再按所选字段排序；
 * 默认 `name + asc` 与服务端排序一致且使用 `localeCompare(..., { numeric: true })`
 * 保持跨平台稳定。
 */
export function filterAndSortEntries(
  entries: readonly RemoteFileEntry[],
  options: FileListFilterOptions,
): RemoteFileEntry[] {
  const needle = options.query.trim().toLowerCase();
  const needsFilter = needle.length > 0 || !options.showHidden;

  const filtered = needsFilter
    ? entries.filter((entry) => {
        if (!options.showHidden && entry.hidden) return false;
        if (needle && !entry.name.toLowerCase().includes(needle)) return false;
        return true;
      })
    : entries.slice();

  const dirFactor = options.sortDir === "asc" ? 1 : -1;
  filtered.sort((a, b) => {
    const aDir = a.kind === "directory" ? 0 : 1;
    const bDir = b.kind === "directory" ? 0 : 1;
    if (aDir !== bDir) return aDir - bDir;

    let diff = 0;
    if (options.sortKey === "size") {
      diff = a.size - b.size;
    } else if (options.sortKey === "modified") {
      diff = (a.modified_at ?? 0) - (b.modified_at ?? 0);
    }
    if (diff === 0) {
      diff = a.name.localeCompare(b.name, "en", { numeric: true, sensitivity: "base" });
    }
    return diff * dirFactor;
  });

  return filtered;
}
