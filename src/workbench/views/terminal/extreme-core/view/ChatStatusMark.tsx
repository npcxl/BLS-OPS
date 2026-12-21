import type { AgentPlanStep } from "@/api/types/agent";
import { Minus } from "@/components/icons";
import StatusMark, { type StatusMarkStatus } from "@/components/reactbits/StatusMark";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";

export function ChatStatusMark({ status = "running", progress, size = 16 }: {
  status?: StatusMarkStatus;
  progress?: number;
  size?: number;
}) {
  const reduced = useExtremeSettingsStore(state => state.motion === "reduced");
  return <StatusMark status={status} progress={progress} size={size} reducedMotion={reduced} />;
}

export function PlanStepMark({ step, taskEnded }: { step: AgentPlanStep; taskEnded: boolean }) {
  switch (step.state) {
    case "done":
      return <ChatStatusMark size={15} status="done" />;
    case "failed":
      return <ChatStatusMark size={15} status="failed" />;
    case "skipped":
      return <Minus size={14} className="text-fg-subtle" aria-hidden="true" />;
    case "running":
    case "verifying":
      if (!taskEnded) return <ChatStatusMark size={15} />;
      return <span className="size-2 rounded-full bg-warning" aria-hidden="true" />;
    case "waiting":
      return <span className="size-2 rounded-full bg-warning" aria-hidden="true" />;
    default:
      return <ChatStatusMark size={15} status="pending" />;
  }
}
