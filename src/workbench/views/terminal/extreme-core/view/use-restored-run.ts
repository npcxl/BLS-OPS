import { useCallback, useEffect, useRef } from "react";
import { opsApi } from "@/api/ops-api";
import type { AgentSnapshot } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import type { AgentStreamDeps } from "./use-agent-stream";

// A recovered run has no outstanding ask() promise. Events are still the
// primary channel, but a missed terminal event must not leave Stop stuck.
export function useRestoredRun(
  active: boolean,
  workspaceId: string | null,
  sessionId: string | null,
  applyTerminal: (snapshot: AgentSnapshot) => boolean,
  setStaleTask: AgentStreamDeps["setStaleTask"],
) {
  const cancel = useRef<() => void>(() => {});
  useEffect(() => () => cancel.current(), [active, workspaceId, sessionId]);

  return useCallback((initial: AgentSnapshot, refresh: (snapshot: AgentSnapshot) => void) => {
    cancel.current();
    const { taskId } = initial;
    const { workspaceId: owner, sessionId: connection } = useExtremeStore.getState();
    let disposed = false;
    let misses = 0;
    let timer: ReturnType<typeof setTimeout>;
    const current = () => {
      const state = useExtremeStore.getState();
      const task = state.tasks[taskId];
      return !disposed && state.workspaceId === owner && state.sessionId === connection &&
        task?.workspaceId === owner && (task.status === "running" || task.status === "confirming");
    };
    const poll = async () => {
      if (!current()) return;
      const before = useExtremeStore.getState().tasks[taskId];
      const snapshot = await opsApi.aiAgentSnapshot(taskId).catch(() => null);
      if (!current()) return;
      if (!snapshot || snapshot.taskId !== taskId) {
        if (++misses === 3) setStaleTask(taskId);
      } else {
        if (applyTerminal(snapshot)) return;
        if (before === useExtremeStore.getState().tasks[taskId] &&
            (misses >= 3 || snapshot.updatedAt > initial.updatedAt)) {
          refresh(snapshot);
          if (disposed) return;
        }
        misses = 0;
      }
      timer = setTimeout(poll, 5000);
    };
    timer = setTimeout(poll, 5000);
    const unsubscribe = useExtremeStore.subscribe(() => {
      if (!current()) stop();
    });
    function stop() {
      disposed = true;
      clearTimeout(timer);
      unsubscribe();
    }
    cancel.current = stop;
  }, [applyTerminal, setStaleTask]);
}
