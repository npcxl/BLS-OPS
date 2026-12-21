import type { Dispatch, RefObject, SetStateAction } from "react";
import { useTranslation } from "react-i18next";
import { useExtremeStore, type ChatPrefs, type ExtremeMessage } from "@/stores/extreme-store";
import type { ComposerPanelProps } from "../ComposerPanel";
import type { DraftTextCard } from "../chat-context";
import type { useDatabaseConversations } from "../database-conversation";
import type { useWorkActions } from "../local-actions/WorkActions";
import type { useAutomations } from "../automation/use-automations";
import type { useGitGrantRequest } from "../use-git-grant-request";
import type { useAsk } from "./use-ask";
import type { useAttachments } from "./use-attachments";
import { automationRequest, scriptRoute } from "../automation/request";
import { wantsWatch, type useSecurityCenter } from "../security/use-security";
import { retryServerCoverage, wantsCoverageRetry } from "../security/WatchRetry";

type Inputs = Pick<ReturnType<typeof useAttachments>, "composerAttachments" | "clearSelectedAttachmentsFor"> & {
  workspaceId: string | null;
  databaseOpen: boolean;
  database: ReturnType<typeof useDatabaseConversations>["task"];
  chatRunning: boolean;
  decisionPending: boolean;
  chatPrefs: ChatPrefs;
  sendWhileRunning: "steer" | "queue";
  setForegroundEnqueueNonce: Dispatch<SetStateAction<number>>;
  messages: ExtremeMessage[];
  draft: string;
  getDraftVersion: (owner: string) => number;
  setDraft: (text: string) => void;
  textCardsByWorkspace: Record<string, DraftTextCard[]>;
  setTextCardsByWorkspace: Dispatch<SetStateAction<Record<string, DraftTextCard[]>>>;
  pastedDrafts: RefObject<Set<string>>;
  sendingByWorkspaceRef: RefObject<Map<string, number>>;
  stagingWorkspacesRef: RefObject<Set<string>>;
  sendSeqRef: RefObject<number>;
  updateAttachmentSendState: (owner: string, state: null) => void;
  workActions: Pick<ReturnType<typeof useWorkActions>, "capture" | "dismissReview">;
  captureGitGrant: ReturnType<typeof useGitGrantRequest>["capture"];
  securityCenter: Pick<ReturnType<typeof useSecurityCenter>, "refresh" | "show">;
  openContentPage: (page: "security") => void;
  automations: Pick<ReturnType<typeof useAutomations>, "capture">;
  ask: ReturnType<typeof useAsk>["ask"];
};

/** Route one explicit composer submission. Queued turns and retries bypass local actions. */
export function useComposerDispatch(input: Inputs): ComposerPanelProps["onSend"] {
  const { t } = useTranslation();
  const {
    workspaceId, databaseOpen, database, chatRunning, decisionPending, chatPrefs, sendWhileRunning,
    setForegroundEnqueueNonce, messages, draft, getDraftVersion, setDraft, composerAttachments,
    clearSelectedAttachmentsFor, textCardsByWorkspace, setTextCardsByWorkspace, pastedDrafts,
    sendingByWorkspaceRef, stagingWorkspacesRef, sendSeqRef, updateAttachmentSendState,
    workActions, captureGitGrant, securityCenter, openContentPage, automations, ask,
  } = input;

  return (text, selection, modeOverride) => {
    const initial = useExtremeStore.getState();
    if (initial.workspaceId !== workspaceId) return;
    const { setNotice } = initial;
    const ownerKey = workspaceId ?? "__welcome__";
    const currentTextCards = textCardsByWorkspace[ownerKey] ?? [];
    const routeLocally = !decisionPending && !chatRunning;
    const typed = !pastedDrafts.current.has(ownerKey) && !currentTextCards.length && !composerAttachments.length;
    const watch = routeLocally && !databaseOpen && typed && wantsWatch(text);

    if (routeLocally && captureGitGrant(text)) {
      workActions.dismissReview();
      setDraft("");
      return;
    }
    if (routeLocally && !databaseOpen && typed && wantsCoverageRetry(text)) {
      const current = useExtremeStore.getState();
      const owner = current.workspaceId ?? current.ensureWorkspace();
      const server = current.serverId;
      if (!owner || !server) { setNotice(t("请选择服务器对话")); return; }
      workActions.dismissReview();
      current.pushMessageTo(owner, { id: crypto.randomUUID(), role: "user", local: true, text });
      setDraft("");
      void retryServerCoverage(server).then(reply => {
        const latest = useExtremeStore.getState();
        if (latest.workspaces.some(w => w.id === owner && w.serverId === server)) {
          latest.pushMessageTo(owner, { id: crypto.randomUUID(), role: "assistant", local: true, text: reply });
        }
        void securityCenter.refresh();
      });
      return;
    }
    if (watch) workActions.dismissReview();
    else if (routeLocally && workActions.capture(text)) {
      setDraft("");
      return;
    }

    if (databaseOpen) {
      if (!workspaceId || database?.owner !== workspaceId) return;
      if (automationRequest(text, [], new Date())?.patch.kind === "deploy") {
        setNotice(t("请切换到目标服务器对话，在自动化任务中安排发布。"));
        return;
      }
      const context = [
        ...currentTextCards.map(card => card.text),
        ...(chatPrefs.context === "picked" ? chatPrefs.picked.map(item => item.detail) : []),
      ].join("\n");
      const queuedBefore = database.queued;
      if (database.send({
        analysisOnly: database.analysisDraft || currentTextCards.some(card => card.analysisOnly),
        text: text || context, selection, context: text ? context : "", only: chatPrefs.context !== "session",
      }, modeOverride ?? sendWhileRunning)) {
        database.analysisDraft = false;
        if (database.queued > queuedBefore) setForegroundEnqueueNonce(n => n + 1);
        setDraft("");
        setTextCardsByWorkspace(previous => ({ ...previous, [workspaceId]: [] }));
      }
      return;
    }
    if (sendingByWorkspaceRef.current.has(ownerKey)) {
      if (!stagingWorkspacesRef.current.has(ownerKey)) setNotice(t("上一条消息正在发送：请稍候。"));
      return;
    }
    // A deferred dialog must never clear a newer draft, even after a workspace switch.
    const version = getDraftVersion(ownerKey);
    const consumeDraft = (owner: string) => {
      const state = useExtremeStore.getState();
      if (workspaceId && (owner !== workspaceId || version !== getDraftVersion(owner))) return;
      if (state.workspaceId === owner && state.draft === draft) setDraft("");
      else if (state.workspaceId !== owner && state.workspaces.find(w => w.id === owner)?.draft === draft) {
        state.setDraftTextFor(owner, "");
      }
    };
    if (watch) {
      const owner = initial.workspaceId ?? initial.ensureWorkspace();
      securityCenter.show(text, () => {
        const latest = useExtremeStore.getState();
        if (!owner || !latest.workspaces.some(w => w.id === owner && w.serverId === initial.serverId)) return;
        latest.pushMessageTo(owner, { id: crypto.randomUUID(), role: "user", local: true, text });
        latest.pushMessageTo(owner, { id: crypto.randomUUID(), role: "assistant", local: true,
          text: t("值守已启动，结果会显示在安全事件中。") });
        consumeDraft(owner);
      });
      openContentPage("security");
      return;
    }

    const pasted = currentTextCards.filter(card => card.kind === "paste");
    // Pasted context may contain examples or logs with a schedule, not a new instruction.
    const isDeployRequest = pasted.length > 0 && (scriptRoute(text) === "ask" || automationRequest(text, composerAttachments)?.patch.kind === "deploy" ||
      Boolean(text.trim() && messages[messages.length - 1]?.automation));
    const page = pasted.length === 1 && /^\s*<(?:!doctype\s+html|html\b|body\b)/i.test(pasted[0].text) ? pasted[0].text : undefined;
    if (routeLocally && (!pasted.length || isDeployRequest) && automations.capture(text, composerAttachments, (owner) => {
      consumeDraft(owner);
      clearSelectedAttachmentsFor(owner, composerAttachments.map((item) => item.id));
      if (page) setTextCardsByWorkspace(prev => ({
        ...prev, [ownerKey]: (prev[ownerKey] ?? []).filter(card => card.id !== pasted[0].id),
      }));
    }, { page })) return;

    const seq = (sendSeqRef.current += 1);
    sendingByWorkspaceRef.current.set(ownerKey, seq);
    updateAttachmentSendState(ownerKey, null);
    const cardsToSend = currentTextCards;
    const release = () => {
      // 只释放自己这一代：上一次运行的收尾不能解开下一次的锁。
      if (sendingByWorkspaceRef.current.get(ownerKey) === seq) {
        sendingByWorkspaceRef.current.delete(ownerKey);
      }
    };
    void ask(text, 0, undefined, {
      fromComposer: true,
      selection,
      sendMode: modeOverride,
      textCards: cardsToSend.map(({ kind, text }) => ({ kind, text, label: t(kind === "paste" ? "粘贴文本" : "引用文本") })),
      onAccepted: () => {
        if (cardsToSend.length > 0) {
          const sent = new Set(cardsToSend.map((card) => card.id));
          setTextCardsByWorkspace((current) => {
            const remaining = (current[ownerKey] ?? []).filter((card) => !sent.has(card.id));
            return { ...current, [ownerKey]: remaining };
          });
        }
        release();
      },
    }).finally(release);
  };
}
