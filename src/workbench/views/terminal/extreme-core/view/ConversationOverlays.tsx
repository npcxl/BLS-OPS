import { useRef, type ComponentProps } from "react";
import { useExtremeStore } from "@/stores/extreme-store";
import FilePreviewModal, { type PreviewSource } from "@/workbench/views/preview/FilePreviewModal";
import { ChatSearch } from "../ChatSearch";
import { TaskHistoryPanel } from "../TaskHistoryPanel";
import type { HistoryLocateTarget } from "./use-task-locate";

type History = ComponentProps<typeof TaskHistoryPanel>;

interface Props {
  entries: ComponentProps<typeof ChatSearch>["entries"];
  workspaceId: string | null;
  filePreview: PreviewSource | null;
  closePreview: () => void;
  onPreview: NonNullable<History["onPreview"]>;
  onResume: NonNullable<History["onResumeTask"]>;
  onFollowUp: NonNullable<History["onFollowUpTask"]>;
  onReturn: () => void;
  onSearchJump: () => void;
  onLocate: (target: HistoryLocateTarget | null) => void;
}

/** Search, history and preview outlive tab changes. Only explicit jumps change conversation. */
export function ConversationOverlays({
  entries, workspaceId, filePreview, closePreview, onPreview, onResume, onFollowUp,
  onReturn, onSearchJump, onLocate,
}: Props) {
  const nonce = useRef(0);
  const searchOpen = useExtremeStore(state => state.chatSearchOpen);
  const historyOpen = useExtremeStore(state => state.historyOpen);
  const closeSearch = () => useExtremeStore.getState().setChatSearchOpen(false);
  const closeHistory = () => useExtremeStore.getState().setHistoryOpen(false);
  const returnToChat = () => {
    closeHistory();
    onReturn();
  };
  const open = (id: string) => {
    returnToChat();
    useExtremeStore.getState().openWorkspace(id);
  };

  return (
    <>
      {searchOpen && (
        <ChatSearch entries={entries} currentId={workspaceId} onClose={closeSearch}
          onOpen={(id, messageId) => {
            closeSearch();
            open(id);
            onSearchJump();
            onLocate(messageId ? { workspaceId: id, messageId, nonce: ++nonce.current } : null);
          }}
        />
      )}
      <TaskHistoryPanel open={historyOpen} onClose={closeHistory} onPreview={onPreview}
        onOpenWorkspace={open}
        onOpenTask={(id, taskId) => {
          open(id);
          onLocate({ workspaceId: id, taskId, nonce: ++nonce.current });
        }}
        onResumeTask={(task, instruction) => {
          returnToChat();
          return onResume(task, instruction);
        }}
        onFollowUpTask={(task, instruction) => {
          returnToChat();
          return onFollowUp(task, instruction);
        }}
      />
      {filePreview && <FilePreviewModal source={filePreview} onClose={closePreview} />}
    </>
  );
}
