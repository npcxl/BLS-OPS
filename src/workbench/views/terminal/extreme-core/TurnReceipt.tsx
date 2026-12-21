import { memo, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight } from "@/components/icons";
import { FileKindIcon } from "./FileKindIcon";
import { Button } from "@/components/ui/button";
import { StatusBadge } from "@/components/ui/status";
import type { ExecutionReport, ReportStatus } from "./execution-report";
import { reportStatusLabel } from "./execution-report";
import { useExtremeStore } from "@/stores/extreme-store";
import { RemotePathLink, type OpenTarget } from "./RemotePathLink";
import { TaskSteps } from "./TaskSteps";
import { canResumeFromCheckpoint, type TaskArtifact, type TaskCardModel } from "./task-view";
import { deployStepOutcome, distributionLabels, tallyOutcomes } from "./step-state";

export function isAgentActivity(task: TaskCardModel) {
  return task.source === "agent" || task.steps.some((step) => step.kind === "tool");
}

/** 状态 → 徽标语气。 */
const REPORT_TONE: Record<ReportStatus, "neutral" | "info" | "success" | "warning" | "danger"> = {
  requested: "info",
  success: "success",
  partial: "warning",
  failed: "danger",
};

/**
 * 「执行结果」：平台替用户做的事（上传 / 生成计划 / 执行）的结果。
 *
 * 以前这些结果是一条 assistant 气泡，看着像模型说的话；现在固定挂在**发起它
 * 的那条任务**下面，一个动作一行。目录可点开右栏，失败原因直接写在这一行里。
 */
function ExecutionResults({
  reports,
  sessionId,
  serverId,
  onOpenTarget,
}: {
  reports: ExecutionReport[];
  sessionId: string;
  serverId?: string | null;
  onOpenTarget?: OpenTarget;
}) {
  const { t } = useTranslation();
  return (
    <section className="extreme-core-reports" aria-label={t("执行结果")}>
      <p className="extreme-core-reports-title">{t("执行结果")}</p>
      <ul className="space-y-1">
        {reports.map((report) => (
          <li key={report.id} className="extreme-core-report" data-status={report.status}>
            <div className="min-w-0 flex-1">
              <p className="break-words text-11 text-fg">{report.title}</p>
              {report.path && (
                <p className="extreme-core-report-path">
                  {report.status === "success" || report.status === "partial" ? (
                    <RemotePathLink path={report.path} sessionId={sessionId} serverId={serverId} onOpen={onOpenTarget}>
                      {report.path}
                    </RemotePathLink>
                  ) : report.path}
                </p>
              )}
              {report.detail && (
                <pre className="extreme-core-report-detail">{report.detail}</pre>
              )}
            </div>
            <StatusBadge tone={REPORT_TONE[report.status]}>
              {reportStatusLabel(report.status, t)}
            </StatusBadge>
          </li>
        ))}
      </ul>
    </section>
  );
}

function TaskFiles({ task, onPreview }: {
  task: TaskCardModel;
  onPreview: (artifact: TaskArtifact, sessionId: string) => void;
}) {
  const { t } = useTranslation();
  if (!task.artifacts.length) return null;
  const writes = new Set(task.steps
    .filter((step) => step.sourceTool === "write_file" && step.state === "success" && !step.stale)
    .map((step) => step.remotePath));
  return (
    <ul className="space-y-1 px-1 text-11 text-fg-muted">
      {task.artifacts.map((artifact) => (
        <li key={artifact.path} className="flex min-w-0 items-center gap-2">
          <span className="shrink-0">{t(writes.has(artifact.path) ? "本次写入" : "相关文件")}</span>
          <Button
            variant="ghost"
            size="xs"
            className="min-w-0 gap-1.5"
            title={artifact.path}
            aria-label={t("预览文件 {{path}}", { path: artifact.path })}
            onClick={() => onPreview(artifact, task.sessionId)}
          >
            <FileKindIcon name={artifact.name} size={13} />
            <span className="truncate">{artifact.name}</span>
            <span className="shrink-0 text-accent">{t("预览")}</span>
          </Button>
        </li>
      ))}
    </ul>
  );
}

/** 历史消息没有内联步骤时才补上记录。文件变更与实时状态由托盘和时间线负责。 */
export const TurnReceipt = memo(function TurnReceipt({
  task, onPreview, onOpenTarget, onResume, hideSteps = false, inDock = false,
}: {
  task: TaskCardModel;
  onPreview?: (artifact: TaskArtifact, sessionId: string) => void;
  onOpenTarget?: OpenTarget;
  onResume?: (task: TaskCardModel) => void;
  hideSteps?: boolean;
  inDock?: boolean;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const detailsId = useId();
  const reports = useExtremeStore(state => state.reports[task.id]);
  const changes = useExtremeStore(state => task.artifacts.length ? state.fileChanges : undefined);
  const changedPaths = new Set(changes ? Object.values(changes)
    .filter(change => change.workspaceId === task.workspaceId && change.taskId === task.id)
    .map(change => change.path) : []);
  const files = onPreview ? task.artifacts.filter(file => !changedPaths.has(file.path)) : [];
  const results = inDock ? reports?.filter(report => report.id !== "plan") : reports;
  const showSteps = !inDock && !hideSteps && task.steps.some(step => step.category !== "internal");
  const showResult = !inDock && !hideSteps && !isAgentActivity(task) && !results?.length && task.result &&
    (task.status === "failed" || task.status === "done");
  const canResume = !inDock && onResume && canResumeFromCheckpoint(task);
  const hasDetails = Boolean(showSteps || showResult || files.length || results?.length);
  if (!hasDetails && !canResume) return null;

  let count = "";
  if (showSteps) {
    const children = new Set(task.steps.filter(s => s.sourceTool === "child_agent").map(s => s.groupId));
    const ended = ["done", "failed", "cancelled", "interrupted"].includes(task.status);
    const tally = tallyOutcomes(task.steps
      .filter(s => s.category !== "internal" && (s.sourceTool !== "parallel_readonly_agents" || !children.has(s.groupId)))
      .map(step => deployStepOutcome(step, { ended })));
    count = expanded ? distributionLabels(tally, t).join(" · ") : t("{{n}} 个操作", { n: tally.total });
  }
  return (
    <div className="min-w-0 text-11 text-fg-muted" data-turn-receipt={task.id}>
      <div className="flex flex-wrap items-center gap-2">
        {hasDetails && (
          <button type="button" aria-expanded={expanded} aria-controls={detailsId}
            className="inline-flex min-h-6 items-center gap-1 hover:text-fg" onClick={() => setExpanded(!expanded)}>
            <ChevronRight size={12} className={expanded ? "rotate-90" : ""} />
            {showSteps ? t("处理过程") : results?.length || showResult ? t("执行结果") : t("相关文件")}
            {count && <span className="text-fg-subtle">{count}</span>}
          </button>
        )}
        {canResume && <Button variant="ghost" size="xs" onClick={() => onResume(task)}>{t("继续执行")}</Button>}
      </div>
      {hasDetails && (
        <div id={detailsId} hidden={!expanded} className="space-y-2">
          {expanded && <>
            {showResult && <p className="break-words">{task.result}</p>}
            {showSteps && <TaskSteps steps={task.steps} />}
            {onPreview && files.length > 0 && <TaskFiles task={{ ...task, artifacts: files }} onPreview={onPreview} />}
            {!!results?.length && <ExecutionResults reports={results} sessionId={task.sessionId}
              serverId={task.serverId} onOpenTarget={onOpenTarget} />}
          </>}
        </div>
      )}
    </div>
  );
});
