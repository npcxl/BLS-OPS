import { useEffect, useRef } from "react";
import { native, indexWork, onMac, workPages, type WorkIndex } from "./bridge";
import { useExtremeStore } from "@/stores/extreme-store";
interface Tools {
  rows: readonly {id:string; kind:string; name:string; enabled:boolean; available:boolean}[];
  toggle: (id:string,on:boolean) => void;
}
const toolActions = new Map<string,(on:boolean) => void>();
export function applyToolChoice(token:string, on:boolean) {
  toolActions.get(token)?.(on);
}
interface WorkNavigation {
  tools: Tools;
  jobs: { id: string; spec: { title: string }; status: string }[];
  label: (value: string) => string;
  incidents: WorkIndex["incidents"];
  open: (page: "settings" | "permissions" | "memory" | "mcp" | "new-task" | "security" | null) => void;
  automation: (id: string | null) => void;
}
export function useMacWork(input: WorkNavigation) {
  const latest = useRef(input);
  latest.current = input;
  const active = useExtremeStore(s => s.active);
  useEffect(() => {
    if (!onMac()) return;
    const rows = active ? input.tools.rows.filter(r => r.kind === "mcp").map(r => {
      const token = crypto.randomUUID();
      if (r.available) toolActions.set(token, on => input.tools.toggle(r.id,on));
      return {token,name:r.name,enabled:r.enabled,available:r.available};
    }) : [];
    void native("tools",{rows});
    return () => { toolActions.clear(); };
  },[active,input.tools.rows,input.tools.toggle]);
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
      } else if (page === "new-task" || page === "settings" || page === "permissions" || page === "memory" || page === "mcp" || page === "security") open(page);
    }
    workPages.addEventListener("navigate", navigate);
    return () => workPages.removeEventListener("navigate", navigate);
  }, []);
}
