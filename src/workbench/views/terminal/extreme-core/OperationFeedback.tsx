import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertCircle, ArrowUp, Check, Clock, Square, X } from "@/components/icons";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { listenForFeedback, type OperationStatus } from "./operation-feedback";
import { prepareOperationAudio } from "./operation-sound";

const labels = {
  sent: "已发送", queued: "已排队", added: "已补充", accepted: "已允许", rejected: "已拒绝",
  question: "等待回答", approval: "等待确认", done: "已完成", replied: "已回复",
  incomplete: "部分完成", unverified: "待核实", failed: "任务失败", sendFailed: "发送失败", stopped: "已停止",
} satisfies Record<OperationStatus, string>;

function appearance(status: OperationStatus) {
  switch (status) {
    case "sent": case "added": return [ArrowUp, "text-accent"] as const;
    case "queued": return [Clock, "text-accent"] as const;
    case "question": case "approval": case "incomplete": case "unverified":
      return [AlertCircle, "text-warning"] as const;
    case "failed": case "sendFailed": return [AlertCircle, "text-danger"] as const;
    case "stopped": return [Square, "text-fg-muted"] as const;
    case "rejected": return [X, "text-fg-muted"] as const;
    default: return [Check, "text-success"] as const;
  }
}

export function OperationFeedback() {
  const { t } = useTranslation();
  const workspaceId = useExtremeStore((state) => state.workspaceId);
  const [current, setCurrent] = useState<{ status: OperationStatus; owner: string; seq: number } | null>(null);
  useEffect(() => {
    let timer: number | undefined;
    let seq = 0;
    const unsubscribe = listenForFeedback((status, owner) => {
      window.clearTimeout(timer);
      setCurrent({ status, owner, seq: ++seq });
      timer = window.setTimeout(() => setCurrent(null), 2200);
    });
    const unlock = (event: Event) => {
      if (!event.isTrusted || (event instanceof KeyboardEvent && event.key !== "Enter")) return;
      const { soundMode, soundVolume } = useExtremeSettingsStore.getState();
      if (soundMode !== "off" && soundVolume > 0) prepareOperationAudio();
    };
    window.addEventListener("pointerdown", unlock, true);
    window.addEventListener("keydown", unlock, true);
    return () => {
      window.clearTimeout(timer);
      unsubscribe();
      window.removeEventListener("pointerdown", unlock, true);
      window.removeEventListener("keydown", unlock, true);
    };
  }, []);
  useEffect(() => {
    if (current && current.owner !== workspaceId) setCurrent(null);
  }, [workspaceId, current]);
  const status = current?.owner === workspaceId ? current.status : null;
  const [Icon, color] = appearance(status ?? "sent");
  return (
    <span role="status" aria-live="polite" aria-atomic="true" data-testid="operation-feedback"
      className="pointer-events-none absolute inset-0 flex items-center justify-end overflow-hidden">
      {status && (
        <span key={current?.seq} className={`extreme-operation-feedback inline-flex min-w-0 items-center gap-1 whitespace-nowrap text-11 font-medium ${color}`}>
          <Icon size={13} aria-hidden="true" className="shrink-0" />
          <span className="truncate">{t(labels[status])}</span>
        </span>
      )}
    </span>
  );
}
