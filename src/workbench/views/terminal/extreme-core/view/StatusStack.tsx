/**
 * 输入区上方的**运行状态堆栈**：错误、确认条、连接/通知、停止与队列。
 *
 * 全部由真实任务状态派生（`statusLine` / `currentApprovals` / `currentQueue`），
 * 这里只负责呈现与把动作转发回对应入口。
 */
import { ApprovalJump } from "./ApprovalJump";
import { commandPresentation } from "../command-presentation";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { NoticePill } from "@/components/ui/copy-notice-surface";
import { StatusNotice } from "@/components/ui/status";
import type { TerminalPane, WorkspacePane } from "@/stores/extreme-store";
import { AgentApprovalCard } from "../AgentApprovalCard";
import type { TaskCardModel } from "../task-view";
import { approvalKeyOf, type ApprovalEntry } from "./types";

export interface StatusStackProps {
  askError: string | null;
  retrying: boolean;
  onRetry?: () => void;
  currentApprovals: ApprovalEntry[];
  inlineApprovalKeys: ReadonlySet<string>;
  onLocateApproval: (entry: ApprovalEntry) => void;
  tasks: Record<string, TaskCardModel>;
  decideApprovalById: (allow: boolean, callId: string, taskId: string) => Promise<void>;
  openPaneTab: (tab: WorkspacePane, terminal?: TerminalPane) => void;
  /** 审批卡上的「查看变更」：定位到这条审批对应的文件。 */
  openChanges: (taskId: string, changeId?: string) => void;
  notice: string | null;
  setNotice: (text: string | null) => void;
  stopOverdueId: string | null;
  activeTask: TaskCardModel | undefined;
  forceStop: () => Promise<void>;
  staleTask: string | null;
  previousSession?: boolean;
  stopPending: boolean;
  statusLine: string;
  recheckTask: (taskId: string) => Promise<void>;
  /** 部署计划正在执行：没有 Agent 操作链可看，进度行仍由这里承担。 */
  executing: boolean;
}

export function StatusStack({
  askError,
  retrying,
  onRetry,
  currentApprovals,
  inlineApprovalKeys,
  onLocateApproval,
  tasks,
  decideApprovalById,
  openPaneTab,
  openChanges,
  notice,
  setNotice,
  stopOverdueId,
  activeTask,
  forceStop,
  staleTask,
  previousSession,
  stopPending,
  statusLine,
  recheckTask,
  executing,
}: StatusStackProps) {
  const { t } = useTranslation();
  /**
   * 输入框上方**一次只留最需要处理的一件事**。
   *
   * 运行进度已经在聊天里的操作链上，不再在输入框上方重复；这里按
   * 「待确认 > 待核对 > 停止超时 > 发送失败 > 普通 notice」排序，只显示第一条。
   * 连接状态例外：没连接时发送/执行都不可用，必须始终可见。
   */
  const hasApprovals = currentApprovals.length > 0;
  const showStale = !hasApprovals && Boolean(staleTask) && !stopPending;
  const showStopOverdue = !hasApprovals && !showStale && stopOverdueId === activeTask?.id;
  const showAskError = !hasApprovals && !showStale && !showStopOverdue && Boolean(askError);
  const showNotice =
    !hasApprovals && !showStale && !showStopOverdue && !showAskError && Boolean(notice);
  return (
    <>
          {showAskError && askError && (
            <div className="shrink-0 px-4 pt-2">
              <div className="mx-auto w-full max-w-[var(--extreme-chat-max-w)]">
                <StatusNotice tone="danger" icon>
                  <span className="mr-1">{askError}</span>
                  {/没有配置|还没有配置/.test(askError) && (
                    <span className="text-fg-muted">
                      {t("在左栏「设置」里配置默认模型与 API Key。")}
                    </span>
                  )}
                  {onRetry && (
                    <Button size="xs" variant="ghost" className="ml-2" disabled={retrying} onClick={onRetry}>
                      {t("重试")}
                    </Button>
                  )}
                </StatusNotice>
              </div>
            </div>
          )}
          {retrying && (
            <div role="status" className="mx-auto w-full max-w-[var(--extreme-chat-max-w)] px-4 pt-2 text-11 text-fg-muted">
              {t("正在检查服务器连接…")}
            </div>
          )}

          {/*
           * 正文已有对应步骤时，只留定位入口。旧记录或还未收到步骤事件时，
           * 在这里提供唯一可操作的审批卡，避免审批失去入口。
           */}
          <div className="max-h-[min(40vh,360px)] shrink-0 overflow-y-auto">
          {currentApprovals.map((entry) => {
            const key = approvalKeyOf(entry.approval.taskId, entry.approval.callId);
            if (inlineApprovalKeys.has(key)) {
              const { summary, impact, path } = entry.approval;
              const action = commandPresentation(summary, impact, t).title || path;
              return (
                <ApprovalJump key={key} approvalKey={key}>
                  <div className="extreme-core-column mx-auto flex w-full min-w-0 flex-wrap items-center gap-x-3 gap-y-1 rounded-xl border border-warning/20 bg-warning/[0.06] px-3 py-1 text-11">
                    <div className="flex min-w-0 flex-[1_1_14rem] items-center gap-2">
                      <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full bg-warning" />
                      <span className="shrink-0 font-medium text-fg">{t("等待你的确认")}</span>
                      {action && <span className="min-w-0 truncate text-fg-muted" title={action}>{action}</span>}
                    </div>
                    <Button
                      size="xs"
                      variant="ghost"
                      className="ml-auto max-w-full shrink-0 text-accent"
                      onClick={() => onLocateApproval(entry)}
                    >
                      {t("跳到待确认操作")}
                    </Button>
                  </div>
                </ApprovalJump>
              );
            }
            return (
              <AgentApprovalCard
                key={key}
                approval={entry.approval}
                goal={tasks[entry.approval.taskId]?.goal}
                phase={entry.phase}
                failure={entry.failure}
                stepState={
                  tasks[entry.approval.taskId]?.steps.find(
                    (step) => step.id === `agent-${entry.approval.stepIndex}`,
                  )?.state ?? null
                }
                onDecide={(allow) =>
                  void decideApprovalById(allow, entry.approval.callId, entry.approval.taskId)
                }
                onOpenChanges={
                  entry.approval.changeId
                    ? () =>
                        openChanges(
                          entry.approval.taskId,
                          entry.approval.changeId ?? undefined,
                        )
                    : undefined
                }
                onOpenOutput={() => {
                  // 「查看输出」：右栏切到终端 › 执行输出 —— 这条命令就在那一列里。
                  openPaneTab("terminal", "output");
                }}
              />
            );
          })}
          </div>

          {/* 断连与重连反馈已收拢至右侧悬浮弹窗 `ServerConnectionPopover`，这里不再重复铺横幅。 */}

          {/*
           * 操作反馈条：复用全应用统一的 `NoticePill`（图标 + 自适应紧凑宽度 + 关闭按钮），
           * 不再拉宽成空心大胶囊。
           */}
          {showNotice && notice && (
            <div className="mb-1.5 flex min-w-0 shrink-0 justify-center px-4" role="status" aria-live="polite">
              <div className="max-w-[min(32rem,100%)]">
                <NoticePill tone="info" onDismiss={() => setNotice(null)}>
                  {notice}
                </NoticePill>
              </div>
            </div>
          )}

          {/*
           * 停止迟迟没有后端确认：把「强制结束」摆出来。
           *
           * 只在同一个对话里显示；用户切走时它不该跟着出现在别人的界面上。
           */}
          {showStopOverdue && (
            <div className="shrink-0 px-4">
              <div
                role="status"
                className="mx-auto mb-1 flex w-full max-w-[var(--extreme-chat-max-w)] flex-wrap items-center gap-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-1.5 text-11 text-warning"
              >
                <span className="min-w-0 flex-1">
                  {t("停止还没有被后端确认：可以再点一次停止，或强制结束这次运行。")}
                </span>
                <Button size="xs" variant="ghost" onClick={() => void forceStop()}>
                  {t("强制结束")}
                </Button>
              </div>
            </div>
          )}

          {/*
           * 过程状态行：**由真实任务状态派生**，不是自己猜的 loading。
           *
           * 这里只说明"在做什么"，**不放停止按钮** —— 停止统一在 Prompt Bar
           * 右下角那一个键上（见 `stopRun`）。「状态待核对」多给一个
           * 「重新核对」；停止请求是否生效由按钮自己反映。
           */}
          {showStale && staleTask && (
            <div className="shrink-0 px-4">
              <div
                role="status"
                className="mx-auto mb-1 flex w-full max-w-[var(--extreme-chat-max-w)] flex-wrap items-center gap-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-1.5 text-11 text-warning"
              >
                <span className="min-w-0 flex-1">
                  {previousSession ? t("任务仍在原连接上运行，可以等待或停止任务。") :
                    t("结果待核实：尚未收到服务器的执行结果。")}
                </span>
                <Button size="xs" variant="ghost" onClick={() => void recheckTask(staleTask)}>
                  {t("重新核对")}
                </Button>
              </div>
            </div>
          )}

          {/*
           * 普通运行进度不在这里：聊天里的操作链已经显示。
           * 只有「停止请求还没落地」需要一句说明 —— 那是用户刚做的动作。
           *
           * `showStopOverdue` 时不再显示这一行：同一个停止动作已经有一条
           * 「停止还没有被后端确认」，两句话并排只会让用户不知道该信哪条。
           */}
          {!showStopOverdue && (stopPending || (executing && !hasApprovals)) && statusLine && (
            <div className="shrink-0 px-4">
              <div
                role="status"
                aria-live="polite"
                className="mx-auto mb-1 flex w-full max-w-[var(--extreme-chat-max-w)] items-center gap-2 px-1 text-11 text-fg-subtle"
              >
                <span className="min-w-0 flex-1 truncate" title={statusLine}>
                  {statusLine}
                </span>
              </div>
            </div>
          )}

    </>
  );
}
