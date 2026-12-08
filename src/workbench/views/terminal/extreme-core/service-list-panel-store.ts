import { create } from "zustand";

type Selection = { listId: string; mode: "list" | "detail" };

/** 右栏选择只保存标识，服务数据始终来自所属对话的实时消息。 */
export const useServiceListPanel = create<{
  selections: Record<string, Selection>;
  showList: (workspaceId: string, listId: string) => void;
  showDetail: (workspaceId: string) => void;
}>((set) => ({
  selections: {},
  showList: (workspaceId, listId) =>
    set((state) => ({ selections: { ...state.selections, [workspaceId]: { listId, mode: "list" } } })),
  showDetail: (workspaceId) =>
    set((state) => {
      const selected = state.selections[workspaceId];
      return selected
        ? { selections: { ...state.selections, [workspaceId]: { ...selected, mode: "detail" } } }
        : state;
    }),
}));
