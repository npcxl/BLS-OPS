import { useEffect, useRef } from "react";
import { indexWork, onMac, workPages, type WorkIndex } from "./bridge";
import { useExtremeStore } from "@/stores/extreme-store";
interface WorkNavigation {
  jobs: { id: string; spec: { title: string }; status: string }[];
  label: (value: string) => string;
  incidents: WorkIndex["incidents"];
  open: (page: "settings" | "new-task" | "security" | null) => void;
  automation: (id: string | null) => void;
}
export function useMacWork(input: WorkNavigation) {
  const latest = useRef(input);
  latest.current = input;
  useEffect(() => {
    if (!onMac()) return;
    indexWork({
      jobs: input.jobs.map((j) => ({ id: j.id, title: j.spec.title, status: input.label(j.status) })),
      incidents: input.incidents,
    });
  }, [input.jobs, input.incidents, input.label]);
  useEffect(() => {
    if (!onMac()) return;
    function navigate(event: Event) {
      const { page, id } = (event as CustomEvent).detail;
      const state = useExtremeStore.getState();
      if (!state.active) return;
      const { open, automation } = latest.current;
      if (page === "home") open(null);
      else if (page === "automations") automation(id ?? null);
      else if (page === "chat" || page === "task") {
        const target = page === "task" ? state.tasks[id]?.workspaceId : id;
        if (!target || !state.workspaces.some((w) => w.id === target)) return;
        open(null);
        state.openWorkspace(target);
        if (page === "task") state.setFocusTaskId(id);
      } else if (page === "new-task" || page === "settings" || page === "security") open(page);
    }
    workPages.addEventListener("navigate", navigate);
    return () => workPages.removeEventListener("navigate", navigate);
  }, []);
}
