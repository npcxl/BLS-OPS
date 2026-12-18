import { invoke } from "@tauri-apps/api/core";

export type Frequency = "once" | "interval" | "daily" | "weekdays" | "weekly" | "monthly";
export interface Schedule { frequency: Frequency; minutes: number; until: number; anchor?: number }
export interface AutomationSpec {
  additional?: { serverId: string; workspaceId: string }[];
  schedule?: Schedule;
  channels?: string[];
  notify?: "all" | "errors" | "off";
  workspaceId: string;
  serverId: string;
  kind: "deploy" | "check";
  title: string;
  prompt: string;
  source: "git" | "file";
  repo: string;
  gitRef: string;
  attachmentId: string;
  fileName: string;
  path: string;
  sha256: string;
  target: string;
  output: string;
  health: string;
  locale: string;
}

export interface Automation {
  id: string;
  spec: AutomationSpec;
  status: "draft" | "scheduled" | "running" | "paused" | "blocked" | "missed" | "unknown" | "success" | "failed";
  dueAt: number;
  revision: number;
  result: string;
  updatedAt: number;
}
interface Policy { mode: string; protectedPaths: string[] }

export const automationApi = {
  list: () => invoke<Automation[]>("work_automation_list"),
  save: (spec: AutomationSpec, dueAt: number, schedule: boolean, policy: Policy, original?: Automation) =>
    invoke<Automation>("work_automation_save", {
      spec, dueAt, schedule, policy, id: original?.id ?? null, revision: original?.revision ?? 0,
    }),
  change: ({ id, revision }: Automation, action: "pause" | "delete") =>
    invoke<void>("work_automation_change", { id, revision, action }),
  run: ({ id, revision }: Automation, sessionId: string, policy: Policy) =>
    invoke<Automation | null>("work_automation_run", { id, revision, sessionId, policy }),
};
