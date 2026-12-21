/**
 * 中间那一列：消息、部署过程、时间轴。
 *
 * 只负责排版与把回调接上 —— 滚动意图、任务卡与审批都在各自的模块里。
 */
import { useCallback, useRef, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { ArrowDown } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import { ReplyTerminalContext } from "../ReplyCodeBlock";
import { DeployPlanPanel } from "../DeployPlanPanel";
import { MessageTimeline } from "../MessageTimeline";
import type { MessageWindowController, MessageWindowStats } from "../use-message-window";
import type { DeployStep } from "../deploy-plan";
import type { TaskArtifact, TaskCardModel } from "../task-view";
import type { WorkspaceTarget } from "../RemoteWorkspacePanel";
import type { AgentPlan, ServiceListItem } from "@/api/types/agent";
import type { ApprovalEntry } from "./types";

export interface ChatColumnProps {
  welcome: boolean;
  scrollRef: RefObject<HTMLDivElement | null>;
  stickToBottom: RefObject<boolean>;
  atBottom: boolean;
  scrollToBottom: (options?: { smooth?: boolean }) => void;
  messages: ExtremeMessage[];
  asking: boolean;
  activeTaskId?: string;
  suppressWait?: boolean;
  uncertainTaskId?: string;
  taskRunning?: boolean;
  attachments: ExtremeAttachment[];
  sessionTasks: Record<string, TaskCardModel>;
  openArtifact: (artifact: TaskArtifact, sessionId: string) => void;
  sessionId: string | null;
  openWorkspaceTarget: (target: WorkspaceTarget) => Promise<boolean>;
  resumeTask: (task: TaskCardModel) => Promise<void>;
  quoteMessage: (message: ExtremeMessage) => void;
  editMessage: (message: ExtremeMessage) => void;
  retryInterrupted: (message: ExtremeMessage) => void;
  resendMessage: (message: ExtremeMessage) => void;
  restoreMessageToDraft?: (message: ExtremeMessage) => void;
  /** 任务结果里的「查看变更」：按 taskId 打开右栏对应的那一轮。 */
  openChanges: (taskId: string, changeId?: string) => void;
  onOpenOutput: (taskId: string, stepId?: string) => void;
  onOpenTerminal?: () => void;
  /** 计划步骤定位：滚到聊天里对应的那条命令。 */
  locateStep?: (stepId: string) => void;
  plan: DeployStep[] | null | undefined;
  onConfirmDeployment?: () => void;
  panelOpen: boolean;
  setPanelOpen: (open: boolean) => void;
  executing: boolean;
  doneCount: number;
  currentStep: DeployStep | null | undefined;
  failedStep: DeployStep | null | undefined;
  setNotice: (text: string | null) => void;
  workspaceId: string | null;
  /** 原生计划由托盘展示，旧部署面板只用于兼容。 */
  planCard?: { taskId: string; plan: AgentPlan } | null;
  /** 审批条目：画在对应步骤上（同一件事不再占输入框上方一条）。 */
  approvals?: Record<string, ApprovalEntry>;
  /** 审批表态（与 MessageList 的公开签名一致）。 */
  onDecideApproval?: (allow: boolean, callId: string, taskId: string) => void;
  /** 点击服务列表里的「详情」：在右栏打开对应服务详情。 */
  onOpenServiceDetail?: (item: ServiceListItem) => void;
  /** 点击未适配服务的 AI 操作按钮：将意图交给 AI 走通用工具与权限流程。 */
  onAskServiceIntent?: (prompt: string) => unknown;
  /** 可选外部窗口控制器：供上层页面（历史任务定位 / 压测 Demo）按需确保消息挂载。 */
  windowControllerRef?: RefObject<MessageWindowController | null>;
  /** 可选窗口统计回调（压测 Demo / 诊断用）。 */
  onWindowStats?: (stats: MessageWindowStats) => void;
}

export function ChatColumn({
  welcome,
  scrollRef,
  stickToBottom,
  atBottom,
  scrollToBottom,
  messages,
  asking,
  activeTaskId,
  suppressWait,
  uncertainTaskId,
  taskRunning = false,
  attachments,
  sessionTasks,
  openArtifact,
  sessionId,
  openWorkspaceTarget,
  resumeTask,
  quoteMessage,
  editMessage,
  retryInterrupted,
  resendMessage,
  restoreMessageToDraft,
  openChanges,
  onOpenOutput,
  onOpenTerminal,
  locateStep,
  plan,
  planCard,
  onConfirmDeployment,
  panelOpen,
  setPanelOpen,
  executing,
  doneCount,
  currentStep,
  failedStep,
  setNotice,
  workspaceId,
  approvals,
  onDecideApproval,
  onOpenServiceDetail,
  onAskServiceIntent,
  windowControllerRef: externalWindowControllerRef,
  onWindowStats,
}: ChatColumnProps) {
  const { t } = useTranslation();
  const internalWindowControllerRef = useRef<MessageWindowController | null>(null);
  const windowControllerRef = externalWindowControllerRef ?? internalWindowControllerRef;
  const ensureMessageMounted = useCallback(
    (messageId: string) => windowControllerRef.current?.ensureMessageMounted(messageId) ?? false,
    [],
  );
  const jumpWindowToBottom = useCallback(() => {
    windowControllerRef.current?.jumpToBottom();
  }, []);
  // 贴底判定不在这里做：真实输入（滚轮 / 触摸 / 按键）在 `useChatScroll` 里监听。
  return (
          <div className="extreme-core-chat-layout relative flex min-h-0 flex-1" data-scrolled-top="false">
          <div
            ref={scrollRef}
            tabIndex={0}
            className={cn(
              "extreme-core-chat min-h-0 min-w-0 flex-1 overflow-y-auto py-5 [overflow-anchor:none]",
              welcome && "hidden",
            )}
          >
            <div className="extreme-core-column mx-auto w-full">

              <ReplyTerminalContext.Provider value={onOpenTerminal}>
              <MessageList
              messages={messages}
              asking={asking}
              activeTaskId={activeTaskId}
              suppressWait={suppressWait}
              uncertainTaskId={uncertainTaskId}
              workspaceId={workspaceId}
              scrollRef={scrollRef}
              stickRef={stickToBottom}
              windowControllerRef={windowControllerRef}
              onWindowStats={onWindowStats}
              attachments={attachments}
              tasks={sessionTasks}
              approvals={approvals}
              onDecideApproval={onDecideApproval}
              onPreview={openArtifact}
              sessionId={sessionId ?? undefined}
              onOpenWorkspaceTarget={openWorkspaceTarget}
              onResumeTask={(task) => void resumeTask(task)}
              onOpenChanges={(task, changeId) => openChanges(task.id, changeId)}
              onOpenOutput={onOpenOutput}
              onQuote={quoteMessage}
              onEdit={editMessage}
              onRetryMessage={retryInterrupted}
              onResendMessage={resendMessage}
              onRestoreMessageToDraft={restoreMessageToDraft}
              onOpenServiceDetail={onOpenServiceDetail}
              onAskServiceIntent={onAskServiceIntent}
            />
              </ReplyTerminalContext.Provider>

              {/* 部署过程：面板只读步骤与状态，执行循环与取消标记留在页面。 */}
              {(!planCard || executing) && <DeployPlanPanel
                onConfirm={onConfirmDeployment}
                plan={plan ?? []}
                open={panelOpen}
                onToggle={() => setPanelOpen(!panelOpen)}
                executing={executing}
                doneCount={doneCount}
                currentStep={currentStep ?? undefined}
                failedStep={failedStep ?? undefined}
                onRollbackCopied={() => setNotice(t("回滚命令已复制。"))}
                onLocateStep={locateStep}
              />}
            </div>
          </div>
          {/* 消息时间轴贴在聊天区域左缘，不受居中正文宽度影响。 */}
          {!welcome && (
            <MessageTimeline
              messages={messages}
              asking={asking}
              workspaceId={workspaceId}
              scrollRef={scrollRef}
              stick={stickToBottom}
              onEnsureMessage={ensureMessageMounted}
              onJumpToBottom={jumpWindowToBottom}
            />
          )}
          {/* 顶部渐隐层：放在滚动内容之外，同时覆盖正文与时间轴，不拦截指针与文本拖选。 */}
          {!welcome && <div aria-hidden="true" className="extreme-core-chat-top-fade" />}
          {!welcome && (
            <div
              className={cn(
                "extreme-core-scroll-control absolute bottom-4 left-1/2 z-20 -translate-x-1/2 transition-all duration-150 ease-out",
                taskRunning && "extreme-core-scroll-running",
                atBottom
                  ? "pointer-events-none translate-y-2 scale-95 opacity-0"
                  : "pointer-events-auto translate-y-0 scale-100 opacity-100",
              )}
              aria-hidden={atBottom}
            >
              <Tooltip
                side="top"
                delay={260}
                label={atBottom ? "" : t("回到底部")}
              >
                <button
                  type="button"
                  data-testid="scroll-to-bottom-btn"
                  tabIndex={atBottom ? -1 : 0}
                  aria-label={taskRunning ? t("回到最新") : t("Scroll to bottom")}
                  onClick={() => {
                    jumpWindowToBottom();
                    scrollToBottom({ smooth: true });
                  }}
                  className={cn(
                    "extreme-core-scroll-btn inline-flex h-9 cursor-pointer items-center justify-center rounded-full border border-line/75 bg-surface-2/95 text-fg-muted shadow-[0_4px_14px_-4px_rgba(0,0,0,0.16),0_1px_2px_rgba(0,0,0,0.06)] backdrop-blur-md transition-all duration-150 ease-out hover:-translate-y-0.5 hover:border-line-strong/80 hover:bg-surface-hover hover:text-fg active:translate-y-0 active:scale-95 focus-visible:outline-2 focus-visible:outline-accent",
                    taskRunning ? "gap-1.5 whitespace-nowrap pl-2.5 pr-3.5 text-12 font-medium" : "w-9",
                  )}
                >
                  {taskRunning ? (
                    <span className="extreme-core-scroll-indicator" aria-hidden="true">
                      <span className="extreme-core-scroll-activity">
                        <span />
                        <span />
                        <span />
                      </span>
                      <span className="extreme-core-scroll-arrow">
                        <ArrowDown size={15} />
                      </span>
                    </span>
                  ) : (
                    <ArrowDown size={15} aria-hidden="true" />
                  )}
                  {taskRunning && <span>{t("回到最新")}</span>}
                </button>
              </Tooltip>
            </div>
          )}
          </div>
  );
}
