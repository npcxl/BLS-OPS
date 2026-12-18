/**
 * 任务历史与桌面通知的统一消息定位（含虚拟列表挂载、右栏执行同步与过期取消）。
 *
 * 定位请求携带对话、任务、消息和递增 `nonce`，仅在 DOM 真正滚到目标或确认目标缺失
 * 后才消费；切换到无关对话或收到更新请求时立即作废旧定位，避免迟到跳转覆盖阅读位置。
 */
import { useEffect, useRef, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { useExtremeStore, type ExtremeMessage, type TaskLocateRequest } from "@/stores/extreme-store";
import type { MessageWindowController } from "../use-message-window";
import type { CommandOutputTarget } from "./CommandOutput";
import type { TFn } from "./helpers";

export type HistoryLocateTarget = {
  workspaceId: string;
  nonce: number;
} & ({ taskId: string; messageId?: string } | { taskId?: never; messageId: string });

export interface UseTaskLocateDeps {
  active: boolean;
  workspaceId: string | null;
  messages: ExtremeMessage[];
  historyFocus: HistoryLocateTarget | null;
  setHistoryFocus: Dispatch<SetStateAction<HistoryLocateTarget | null>>;
  focusTaskId: string | null;
  focusTaskRequest: TaskLocateRequest | null;
  clearFocusTask: (nonce?: number) => void;
  scrollRef: MutableRefObject<HTMLDivElement | null>;
  stickToBottom: MutableRefObject<boolean>;
  windowControllerRef: MutableRefObject<MessageWindowController | null>;
  outputSelectionNonceRef: MutableRefObject<number>;
  setOutputSelection: Dispatch<SetStateAction<CommandOutputTarget | null>>;
  openPaneTab: (tab: "terminal", pane?: "output") => void;
  setNotice: (value: string | null) => void;
  t: TFn;
}

export function useTaskLocate(deps: UseTaskLocateDeps): void {
  const {
    active,
    workspaceId,
    messages,
    historyFocus,
    setHistoryFocus,
    focusTaskId,
    focusTaskRequest,
    clearFocusTask,
    scrollRef,
    stickToBottom,
    windowControllerRef,
    outputSelectionNonceRef,
    setOutputSelection,
    openPaneTab,
    setNotice,
    t,
  } = deps;

  const originWorkspaceRef = useRef<Map<string, string | null>>(new Map());
  const matchedWorkspaceRef = useRef<Set<string>>(new Set());
  const outputSyncedRef = useRef<string | null>(null);
  const missingTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (missingTimerRef.current !== null) {
      window.clearTimeout(missingTimerRef.current);
      missingTimerRef.current = null;
    }

    const req = historyFocus
      ? {
          key: `history:${historyFocus.nonce}`,
          source: "history" as const,
          workspaceId: historyFocus.workspaceId,
          taskId: historyFocus.taskId,
          messageId: historyFocus.messageId ?? null,
          openOutput: Boolean(historyFocus.taskId),
          nonce: historyFocus.nonce,
        }
      : focusTaskRequest
        ? {
            key: `notify:${focusTaskRequest.nonce}`,
            source: "notification" as const,
            workspaceId: focusTaskRequest.workspaceId ?? null,
            taskId: focusTaskRequest.taskId,
            messageId: focusTaskRequest.messageId ?? null,
            openOutput: Boolean(focusTaskRequest.openOutput),
            nonce: focusTaskRequest.nonce,
          }
        : focusTaskId
          ? {
              key: `legacy:${focusTaskId}`,
              source: "notification" as const,
              workspaceId: null as string | null,
              taskId: focusTaskId,
              messageId: null as string | null,
              openOutput: false,
              nonce: -1,
            }
          : null;

    if (!req || !active) return undefined;

    const consume = () => {
      originWorkspaceRef.current.delete(req.key);
      matchedWorkspaceRef.current.delete(req.key);
      if (req.source === "history") {
        setHistoryFocus((current) => (current?.nonce === req.nonce ? null : current));
      } else if (req.nonce >= 0) {
        clearFocusTask(req.nonce);
      } else {
        clearFocusTask();
      }
    };

    if (!originWorkspaceRef.current.has(req.key)) {
      originWorkspaceRef.current.set(req.key, workspaceId);
    }

    const targetWorkspace = req.workspaceId;
    if (targetWorkspace && workspaceId !== targetWorkspace) {
      const originWorkspace = originWorkspaceRef.current.get(req.key);
      // 已进入过目标对话后又切走，或主动切到第三个无关对话：立即作废过期定位，切回不再误跳。
      if (
        matchedWorkspaceRef.current.has(req.key) ||
        (originWorkspace !== undefined && workspaceId !== originWorkspace)
      ) {
        consume();
      }
      return undefined;
    }

    matchedWorkspaceRef.current.add(req.key);
    // 定位开始即暂停自动贴底，确保滚动落点不被消息更新或布局恢复拉回底部。
    stickToBottom.current = false;

    const state = useExtremeStore.getState();
    const targetMessage =
      (req.messageId
        ? messages.find((item) => item.id === req.messageId)
        : undefined) ??
      (req.taskId ? messages.find((item) => item.taskId === req.taskId) ??
        messages.find((item) =>
          item.parts?.some((part) => "taskId" in part && part.taskId === req.taskId),
        ) : undefined);

    const missingText = req.taskId ? t("未找到该次执行对应的对话消息。") : t("未找到这条对话消息。");

    // 同步右侧执行输出到本次历史/通知指向的执行（绝不回退最新执行或沿用其他对话选择）。
    if (req.taskId && workspaceId && outputSyncedRef.current !== req.key) {
      const taskBelongsHere =
        Boolean(targetMessage) ||
        state.tasks[req.taskId]?.workspaceId === workspaceId;
      if (taskBelongsHere) {
        outputSyncedRef.current = req.key;
        outputSelectionNonceRef.current += 1;
        setOutputSelection({
          workspaceId,
          taskId: req.taskId,
          nonce: outputSelectionNonceRef.current,
        });
        if (req.openOutput) {
          openPaneTab("terminal", "output");
        }
      }
    }

    if (!targetMessage) {
      // 给历史消息水合留一小段窗口；确认目标仍缺失后消费请求并给出简短提示。
      missingTimerRef.current = window.setTimeout(() => {
        missingTimerRef.current = null;
        if (useExtremeStore.getState().workspaceId !== workspaceId) {
          consume();
          return;
        }
        consume();
        setNotice(missingText);
      }, 180);
      return () => {
        if (missingTimerRef.current !== null) {
          window.clearTimeout(missingTimerRef.current);
          missingTimerRef.current = null;
        }
      };
    }

    windowControllerRef.current?.ensureMessageMounted(targetMessage.id);

    let cancelled = false;
    let tries = 0;
    let pollTimer: number | null = null;

    const findMessageNode = (): HTMLElement | null => {
      const id = `extreme-message-${targetMessage.id}`;
      const container = scrollRef.current;
      const node = document.getElementById(id);
      if (!node) return null;
      if (container && !container.contains(node)) return null;
      return node;
    };

    const tick = () => {
      if (cancelled) return;
      if (useExtremeStore.getState().workspaceId !== workspaceId) {
        consume();
        return;
      }
      const node = findMessageNode();
      if (node) {
        stickToBottom.current = false;
        node.scrollIntoView({ block: "center", behavior: "smooth" });
        node.classList.add("extreme-core-locate-flash");
        // consume 会立即清理本轮定位 effect，高亮仍需独立结束。
        window.setTimeout(() => {
          node.classList.remove("extreme-core-locate-flash");
        }, 1400);
        consume();
        return;
      }
      tries += 1;
      if (tries > 20) {
        consume();
        setNotice(missingText);
        return;
      }
      pollTimer = window.setTimeout(tick, 30);
    };

    pollTimer = window.setTimeout(tick, 0);
    return () => {
      cancelled = true;
      if (pollTimer !== null) window.clearTimeout(pollTimer);
    };
  }, [
    active,
    clearFocusTask,
    focusTaskId,
    focusTaskRequest,
    historyFocus,
    messages,
    openPaneTab,
    outputSelectionNonceRef,
    scrollRef,
    setHistoryFocus,
    setNotice,
    setOutputSelection,
    stickToBottom,
    t,
    windowControllerRef,
    workspaceId,
  ]);
}
