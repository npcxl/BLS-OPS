import { create } from "zustand";

export type ServiceFilter = "all" | "running" | "issue" | "enabled" | "restarting" | "unknown";
export type ServiceListView = {
  searchQuery: string;
  statusFilter: ServiceFilter;
  scrollTop: number;
  focusId?: string;
};
type Selection = { listId: string; mode: "list" | "detail"; view?: ServiceListView };

/** 只在内存保留列表位置与筛选。服务和可用操作始终来自所属对话的实时消息。 */
export const useServiceListPanel = create<{
  selections: Record<string, Selection>;
  showList: (workspaceId: string, listId: string, view?: ServiceListView) => void;
  showDetail: (workspaceId: string, listId: string, view: ServiceListView) => void;
}>((set) => ({
  selections: {},
  showList: (workspaceId, listId, view) =>
    set((state) => {
      const previous = state.selections[workspaceId];
      const restore = view ?? (previous?.mode === "detail" && previous.listId === listId ? previous.view : undefined);
      return { selections: { ...state.selections, [workspaceId]: { listId, mode: "list", view: restore } } };
    }),
  showDetail: (workspaceId, listId, view) =>
    set((state) => ({
      selections: { ...state.selections, [workspaceId]: { listId, mode: "detail", view } },
    })),
}));
