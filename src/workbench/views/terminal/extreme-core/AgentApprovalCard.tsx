import { focusComposerEnd } from "./view/helpers";
import { commandPresentation } from "./command-presentation";
import { useEffect, useId, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronRight, Copy, FileDiff, ShieldAlert } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ExtremeIconButton } from "./ExtremeIconButton";
import { cn } from "@/lib/cn";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import type { AgentApproval } from "@/api/types/agent";

/**
 * 确认条的阶段。**只有 pending / failed 还需要用户表态**：
 * * `sending` —— 请求在路上，按钮先禁住，避免点两下；
 * * `allowed` —— 已允许，后续状态来自执行器（`stepState`）；
 * * `denied` —— 已拒绝，这一步不会执行。
 */
export type ApprovalPhase = "pending" | "sending" | "allowed" | "denied" | "failed";

/** 首屏摘要：后端给的一句话；老快照没带就退回命令首行。 */
function summaryOf(
  approval: AgentApproval,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  const first = approval.command.split("\n").map((line) => line.trim()).find(Boolean) ?? "";
  if (first) return first.length > 80 ? `${first.slice(0, 80)}…` : first;
  return approval.path
    ? t("修改 {{path}}", { path: approval.path })
    : t("需要你确认的写入操作");
}

/**
 * 等待确认的剩余秒数。
 *
 * **以后端 deadline 为准**：重进恢复的确认卡可能只剩几秒，本地起算
 * 5 分钟会骗用户。旧后端 / 旧快照没有这个字段时，按"收到时刻 + 5min"
 * 兜底 —— 绝不显示 NaN。换了一条确认（callId 变了）兜底时刻跟着重置。
 */
function useRemainingSeconds(
  deadline: number | undefined,
  callId: string,
  active: boolean,
): number {
  const [fallback, setFallback] = useState(() => ({ callId, at: Date.now() }));
  if (fallback.callId !== callId) {
    setFallback({ callId, at: Date.now() });
  }
  const target =
    typeof deadline === "number" && Number.isFinite(deadline) && deadline > 0
      ? deadline
      : (fallback.callId === callId ? fallback.at : Date.now()) + 5 * 60 * 1000;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [active]);
  return Math.max(0, Math.ceil((target - now) / 1000));
}

/** 按操作类型给一条**可执行的验证建议**（计划预审的一部分）。 */
function verificationHint(approval: AgentApproval, t: (key: string) => string): string {
  if (approval.tool === "database") return t("请核对数据库、语句和影响范围");
  const command = approval.command.toLowerCase();
  if (/nginx/.test(command) && /(conf|nginx\.conf|\/etc\/nginx)/.test(command)) {
    return t("建议：先 nginx -t 通过，再 reload 并确认站点返回 200");
  }
  if (/systemctl\s+(restart|start|stop)/.test(command)) {
    return t("建议：用 systemctl status 与端口 / 健康检查核对服务");
  }
  if (/docker\s+(compose|restart)/.test(command)) {
    return t("建议：用 docker ps 与容器健康状态核对");
  }
  if (approval.tool === "write_file") {
    return t("建议：重新读取文件核对内容，并检查引用它的服务");
  }
  return t("建议：执行后用只读命令核对结果（状态 / 端口 / 文件内容）");
}

export function AgentApprovalCard({
  approval,
  goal,
  phase,
  failure,
  stepState,
  onDecide,
  allowDisabled,
  confirmationField,
  commandPreview,
  onOpenOutput,
  onOpenChanges,
}: {
  approval: AgentApproval;
  /** 这条任务的目标：预审时先看清"为什么要改这一处"。 */
  goal?: string | null;
  phase: ApprovalPhase;
  /** `phase === "failed"` 时的原因（请求没送达）。 */
  failure?: string | null;
  /** 执行器回报的这一步状态：`running` / `success` / `failed` / `skipped`。 */
  stepState?: string | null;
  onDecide: (allow: boolean) => void;
  allowDisabled?: boolean;
  confirmationField?: React.ReactNode;
  commandPreview?: React.ReactNode;
  /** 「查看输出」：跳到右侧面板里这条命令的位置。 */
  onOpenOutput?: () => void;
  /**
   * 「查看变更」：在右栏打开这条记录的真实 Diff。
   *
   * 只是**定位**到该任务 / 该批次 / 该文件，不产生第二张审批卡：
   * 允许 / 拒绝仍然只走这张卡上的按钮（taskId + callId）。
   */
  onOpenChanges?: () => void;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const [choice, setChoice] = useState<boolean | null>(null);
  const decide = (allow: boolean) => {
    setChoice(allow);
    onDecide(allow);
  };
  const detailsId = useId();
  const danger = approval.risk === "danger";
  const pending = phase === "pending" || phase === "failed" || phase === "sending";
  const busy = phase === "sending";
  const noTimeout = approval.deadline === 0;
  const remaining = useRemainingSeconds(approval.deadline, approval.callId, pending && !noTimeout);

  const previewShell = !commandPreview && !danger && !expanded &&
    (approval.tool === "run_shell" || approval.tool === "shell") && approval.command.trim();
  // No window listener. Only an explicitly focused control can make a decision.
  const onCardKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229 ||
        !event.currentTarget.contains(event.target as Node)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      focusComposerEnd();
      return;
    }
    if (busy || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
        !["ArrowLeft", "ArrowRight"].includes(event.key)) return;
    const target = event.target as HTMLElement;
    if (target !== event.currentTarget && !target.closest("[data-approval-actions]")) return;
    const buttons = event.currentTarget.querySelectorAll<HTMLButtonElement>("[data-approval-actions] button:not(:disabled)");
    if (!buttons.length) return;
    event.preventDefault();
    event.stopPropagation();
    buttons[event.key === "ArrowLeft" ? 0 : buttons.length - 1].focus();
  };

  const copy = approval.tool === "database"
    ? { title: approval.summary, detail: approval.impact, hasPurpose: true }
    : commandPresentation(approval.summary, approval.impact, t);
  const summary = copy.title || summaryOf(approval, t);
  const impact = copy.detail || t("确认前请核对命令原文和影响范围。");

  /** 允许之后的状态：执行器说什么就是什么。 */
  const runningLabel =
    stepState === "success"
      ? t("已允许 · 已完成")
      : stepState === "failed"
        ? t("已允许 · 执行失败")
        : stepState === "skipped"
          ? // 已允许但没拿到结果：可能已经发出，不能写成"已跳过"。
            t("已允许 · 结果待核实")
          : t("已允许 · 正在执行");

  /*
   * 已经表态之后**不再占一张卡**：收成一行操作记录。
   * 卡片只留给"还需要你决定"（pending / sending / failed）的状态，
   * 后续状态由执行器更新。
   */
  if (phase === "allowed" || phase === "denied") {
    const tone =
      phase === "denied"
        ? "text-fg-subtle"
        : stepState === "success"
          ? "text-success"
          : stepState === "failed"
            ? "text-danger"
            : "text-fg-muted";
    return (
      <section
        data-testid="agent-approval"
        data-approval-task={approval.taskId}
        data-approval-key={`${approval.taskId}:${approval.callId}`}
        data-phase={phase}
        className="shrink-0 px-4 pt-1.5 min-[1180px]:px-8"
      >
        <div className="extreme-core-column mx-auto flex w-full min-w-0 items-center gap-2 text-11">
          <span className={cn("shrink-0", tone)}>
            {phase === "denied" ? t("已拒绝 · 未执行") : runningLabel}
          </span>
          <span className="min-w-0 flex-1 truncate text-fg-muted" title={approval.command}>
            {summary}
          </span>
          {phase === "allowed" && onOpenOutput && (
            <button
              type="button"
              className="shrink-0 text-accent hover:underline"
              onClick={onOpenOutput}
            >
              {t("查看输出")}
            </button>
          )}
          {approval.changeId && onOpenChanges && (
            <button
              type="button"
              className="flex shrink-0 items-center gap-0.5 text-accent hover:underline"
              onClick={onOpenChanges}
            >
              <FileDiff size={12} />
              {t("查看变更")}
            </button>
          )}
        </div>
      </section>
    );
  }

  return (
    <section
      data-testid="agent-approval"
      data-approval-task={approval.taskId}
      /* 精确定位到**这一条**审批：同一任务的多条审批也要能各自滚到位。 */
      data-approval-key={`${approval.taskId}:${approval.callId}`}
      tabIndex={0}
      aria-label={summary}
      aria-keyshortcuts="ArrowLeft ArrowRight Escape"
      onKeyDown={onCardKey}
      data-phase={phase}
      className="shrink-0 px-4 pt-2 min-[1180px]:px-8"
    >
      <div
        className={cn(
          "extreme-core-column mx-auto w-full min-w-0 overflow-hidden rounded-xl border bg-surface-1/95 text-fg shadow-[0_6px_24px_-10px_rgb(0_0_0/0.18)] backdrop-blur-sm",
          danger ? "border-danger/45" : "border-line/70",
        )}
      >
        <div className="px-4 pb-3 pt-3.5">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <div className="flex min-w-0 flex-1 items-center gap-2">
              <span
                className={cn(
                  "grid size-6 shrink-0 place-items-center rounded-lg",
                  danger ? "bg-danger/12 text-danger" : "bg-warning/12 text-warning",
                )}
              >
                <ShieldAlert size={13} />
              </span>
              <span className="min-w-0 break-words text-13 font-medium leading-5 text-fg" title={summary}>
                {summary}
              </span>
            </div>
            <div className="flex shrink-0 items-center gap-1.5 text-10 text-fg-subtle">
              {danger && (
                <span className="rounded-full bg-danger/12 px-1.5 py-0.5 font-medium text-danger">
                  {t("危险")}
                </span>
              )}
              {approval.server && (
                <span className="rounded-full bg-surface-2 px-1.5 py-0.5 text-fg-muted">
                  {approval.server}
                </span>
              )}
              {pending && (
                noTimeout ? (
                  <span className="rounded-full bg-surface-2 px-1.5 py-0.5 text-fg-subtle">
                    {t("不超时")}
                  </span>
                ) : (
                  <span
                    className={cn(
                      "rounded-full bg-surface-2 px-1.5 py-0.5 tabular-nums",
                      remaining <= 60 ? "bg-danger/12 text-danger" : "text-fg-subtle",
                    )}
                    title={t("超时后任务将停止")}
                  >
                    {t("剩余 {{time}}", {
                      time: Math.floor(remaining / 60) + ":" + String(remaining % 60).padStart(2, "0"),
                    })}
                  </span>
                )
              )}
            </div>
          </div>
          {impact !== summary && impact !== approval.path && (
            <p className={cn("mt-1.5 whitespace-pre-wrap break-words pl-8 text-12 leading-5 text-fg-muted",
              !expanded && !danger && approval.tool !== "database" && "line-clamp-2")}>{impact}</p>
          )}
          {commandPreview}
          {previewShell && (
            <button type="button" className="ml-8 mt-2 flex w-[calc(100%-2rem)] min-w-0 items-center gap-2 rounded-lg bg-surface-2/60 px-2.5 py-1.5 text-left text-11 text-fg-muted hover:bg-surface-hover hover:text-fg"
              data-approval-command aria-expanded={false} aria-label={t("查看命令与影响")}
              onClick={() => setExpanded(true)}>
              <code dir="ltr" className="min-w-0 flex-1 truncate font-mono">{approval.command.trim().replace(/\r?\n/g, " ↵ ")}</code>
              <ChevronRight size={12} className="shrink-0" />
            </button>
          )}
          {!commandPreview && approval.tool !== "write_file" && danger && !expanded && (
            <pre className="ml-8 mt-2 max-h-28 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-surface-2/60 px-2.5 py-1.5 font-mono text-11 text-fg">
              {approval.command}
            </pre>
          )}
          {/* 写文件只展示目标路径与 Diff，危险操作保留完整命令。 */}
          {approval.tool === "write_file" && approval.path && (
            <div className="ml-8 mt-2 flex items-center gap-2 rounded-lg border border-line/55 bg-surface-2/60 px-2.5 py-1.5 font-mono text-11 text-fg">
              <span className="min-w-0 flex-1 truncate" title={approval.path}>
                {approval.path}
              </span>
            </div>
          )}
          {phase === "failed" && (
            <p className="mt-1.5 pl-8 break-words text-11 text-danger">
              {t("没有送达服务器：{{reason}}。可以再试一次。", {
                reason: failure?.trim() || t("连接中断"),
              })}
            </p>
          )}
        </div>

        {expanded && (
          <div id={detailsId} className="mx-4 mb-2.5 space-y-1.5 rounded-xl border border-line/50 bg-surface-2/60 px-3 py-2.5 text-11">
            {goal?.trim() && (
              <p className="break-words text-fg-muted">{t("目标")}：{goal}</p>
            )}
            {approval.path && approval.tool !== "write_file" && (
              <p className="break-all font-mono text-fg-muted">{approval.path}</p>
            )}
            {!commandPreview && <div className="flex items-start gap-1.5">
              <pre className="max-h-40 min-w-0 flex-1 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-surface-1 px-2.5 py-1.5 font-mono text-11">
                {approval.command}
              </pre>
              <ExtremeIconButton
                label={t("复制命令")}
                icon={Copy}
                iconSize={12}
                className="size-6"
                onClick={() => void copyTextWithFeedback(approval.command)}
              />
            </div>}
            <p className="break-words text-fg-subtle">{verificationHint(approval, t)}</p>
            {approval.backupPath && (
              <p className="break-all text-fg-muted">
                {t("计划备份：{{path}}", { path: approval.backupPath })}
              </p>
            )}
            {approval.rollback && (
              <p className="break-all text-fg-muted">
                {t("回滚")}：<span className="font-mono">{approval.rollback}</span>
              </p>
            )}
            {approval.cwd && (
              <p className="break-all text-fg-subtle">
                {t("工作目录")}：<span className="font-mono">{approval.cwd}</span>
              </p>
            )}
            {approval.script && (
              <details>
                <summary className="cursor-pointer text-fg-subtle">
                  {t("实际执行脚本（调试）")}
                </summary>
                <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-surface-1 px-2.5 py-1.5 font-mono text-10 text-fg-muted">
                  {approval.script}
                </pre>
              </details>
            )}
          </div>
        )}

        {confirmationField}
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-t border-line/45 bg-surface-2/40 px-4 py-2.5">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <button
              type="button"
              aria-expanded={expanded}
              aria-controls={expanded ? detailsId : undefined}
              className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-11 text-fg-muted hover:bg-surface-hover hover:text-fg"
              onClick={() => setExpanded((value) => !value)}
            >
              {expanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
              {t(approval.tool === "database" ? "核对操作影响" : "查看命令与影响")}
            </button>
            {approval.changeId && onOpenChanges && (
              <button
                type="button"
                onClick={onOpenChanges}
                className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-11 text-accent hover:bg-accent/10"
              >
                <FileDiff size={12} />
                {t("查看变更")}
              </button>
            )}
          </div>
          {pending && (
            <div data-approval-actions className="ml-auto flex items-center gap-1.5">
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                className="transition-none hover:bg-danger/10 hover:text-danger"
                onClick={() => decide(false)}
              >
                {busy && choice === false ? t("提交中…") : t("拒绝执行")}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy || allowDisabled}
                className={cn("transition-none", danger
                  ? "text-danger hover:bg-danger/12 hover:text-danger"
                  : "text-accent hover:bg-accent/12 hover:text-accent")}
                onClick={() => decide(true)}
              >
                {busy && choice !== false ? t("提交中…") : t("允许本次")}
              </Button>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
