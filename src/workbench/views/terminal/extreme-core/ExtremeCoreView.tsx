import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ConfigProvider } from "antd";
import { useTranslation } from "react-i18next";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import type {
  AgentStep,
} from "@/api/types/agent";
import AeroShards from "@/components/backgrounds/aero-shards";
import Galaxy from "@/components/backgrounds/galaxy";
import { toAppError } from "@/lib/app-error";
import { cn } from "@/lib/cn";
import {
  effectiveModelSetting,
  mergedModelSettings,
  useExtremeStore,
  type NewWorkspaceTab,
  paneKind,
  paneScope,
  toolTab,
  type ExtremeMessage,
} from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useProviderChoices } from "./use-provider-choices";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import {
  effectivePermission,
  useExtremePermissionsStore,
} from "@/stores/extreme-permissions-store";
import {
  connectExtremeSession,
  enterExtremeForServer,
  enterExtremeWithSession,
  raiseHostKeyChallenge,
} from "./enter-extreme";
import FilePreviewModal from "@/workbench/views/preview/FilePreviewModal";
import { ReconnectFocus } from "./view/ReconnectFocus";
import { useWorkReconnect } from "./view/use-work-reconnect";
import { ChatSelection } from "./view/ChatSelection";
import { ComposerPanel } from "./ComposerPanel";
import { useTaskTools } from "./view/use-task-tools";
import { TaskToolsPanel } from "./view/TaskToolsPanel";
import type { AttachmentSendState } from "./AttachmentSendStatus";
import { WorkspacePanel } from "./WorkspacePanel";
import { WorkspaceSideChat, useSideChatMemory } from "./WorkspaceSideChat";
import { WorkspaceDocker } from "./WorkspaceDocker";
import { WorkspaceSql, useSqlLauncher } from "./WorkspaceSql";
import { WorkspaceMonitor } from "./WorkspaceMonitor";
import { ManualTerminal } from "./ManualTerminal";
import { Tooltip } from "@/components/ui/tooltip";
import { ChevronLeft } from "@/components/icons";
import {
  disposeAllManualShells,
  disposeManualShell,
} from "./manual-shell";
import {
  panelTitle,
  probeCommand as panelProbeCommand,
  probeSucceeded,
  type PanelRequest,
} from "./panel-target";
import {
  describeSource,
  discoveryCommand,
  parseCandidates,
  pickLogSource,
} from "./log-discovery";
import type { LogSource } from "@/api/types/panel";

/** 新建会话时的默认输入偏好。 */
const DEFAULT_CHAT_PREFS = {
  context: "session" as const,
  output: "auto" as const,
  picked: [],
  providerId: null,
};
import { TaskHistoryPanel } from "./TaskHistoryPanel";
import { ChatSearch } from "./ChatSearch";
import { BrowserPane } from "./BrowserPane";
import { LogsPane } from "./LogsPane";
import { activeLogFor, useLogStreamStore } from "./log-stream-store";
import { blockedWorkspaces, canResumeFromCheckpoint, type TaskCardModel } from "./task-view";
import { modelErrorLabel } from "./reply-recovery";
import {
  forgetAgentWait,
  waitForAgentRun,
} from "./agent-run";
import { ServiceCandidates } from "./ServiceCandidates";
import { WelcomeIntro } from "./WelcomeIntro";
import { ExtremeNavigationRail, type ExtremeManagementPage } from "./ExtremeNavigationRail";
import { TaskSidebar } from "./TaskSidebar";
import { AutomationEditor, AutomationPage } from "./automation/AutomationPage";
import { AutomationChatContext } from "./automation/AutomationChatCard";
import { useAutomations } from "./automation/use-automations";
import { automationRequest, scriptRoute } from "./automation/request";
import { useGitGrantRequest } from "./use-git-grant-request";
import { useWorkActions } from "./local-actions/WorkActions";
import { WorkEditor } from "./local-actions/WorkEditor";
import { SecurityPage } from "./security/SecurityPage";
import { dateText, label as securityLabel, useSecurityCenter, wantsWatch } from "./security/use-security";
import { databaseMessageView } from "./database-turn";
import { DatabaseContext } from "./database-context";
import { useDatabaseConversations } from "./database-conversation";
import { DatabaseApproval, DatabasePane, DatabasePermissions, DatabaseStatus, DatabaseTaskTools, SlowQueryDialog } from "./DatabasePane";
import { NewTaskPage } from "./NewTaskPage";
import { ServerConnectionPopover } from "./view/ServerConnectionPopover";
import { ExtremeSettingsPage } from "./view/ExtremeSettingsPage";
import { MemorySettings } from "./view/MemorySettings";
import { ExtremePermissionsPage } from "./view/ExtremePermissionsPage";
import { ExtremeMcpPage } from "./view/ExtremeMcpPage";
import { useMcpCapabilities } from "./view/use-mcp-capabilities";
import { RemoteWorkspacePanel, type WorkspaceTarget } from "./RemoteWorkspacePanel";
import { createScopeTracker, type RequestScope, type ScopeTracker } from "./request-scope";
import {
  checkScope,
  explainBlocker,
  scopeForeground,
  type ActionScope,
  type ScopeWorld,
} from "./action-scope";
import { needsDecision } from "./composer/send-policy";
import { sendsFor, type QueuedSend } from "./send-queue";
import { ComposerDockTray, type DockChangedFile } from "./ComposerDockTray";
import { useChatScroll } from "./use-chat-scroll";
import type { CheckItem } from "./checks";
import { checksFromProbe, parseProbe, probeCommand } from "./probe-runner";
import type { PermissionMode } from "./permissions";
import {
  effectiveProvider,
  effortParam,
  modelKey,
  type ModelSelection,
} from "./model-choice";
import { antdThemeFor } from "./theme";
import { runPreflight, type PreflightResult } from "./preflight";
import type { ServiceCandidate } from "./update-plan";
import { deriveRunState, runStateLabel } from "./run-state";
import {
  headlineFor,
  shouldPlan,
  stepsFromExecution,
  type RunRecord,
  type RunStatus,
} from "./run-plan";
import "./extreme-core.css";
import { focusComposerEnd } from "./view/helpers";
import { deliverSteer } from "./composer/steer-delivery";
import { latestTaskCwd, steerText, type DraftTextCard } from "./chat-context";
import { approvalKeyOf, type ApprovalEntry } from "./view/types";
import { approvalMessage, pendingQuestion, type WorkspaceAttention } from "./workspace-attention";
import { planForTask } from "./message-parts";
import { CommandOutput, type CommandOutputTarget } from "./view/CommandOutput";
import { useTaskLocate, type HistoryLocateTarget } from "./view/use-task-locate";
import { turnInProgress, turnPresentation, workspaceTask } from "./view/turn-state";
import { useApprovalEntries } from "./view/use-approval-entries";
import { useApprovalActions } from "./view/use-approval-actions";
import { usePane } from "./view/use-pane";
import {
  CONTEXT_TEXT_FILE_THRESHOLD,
  useAttachments,
} from "./view/use-attachments";
import { pickPlanGroup, pickPlanRow } from "./view/locate-plan-step";
import { hasActiveTransfers, stageWorkspaceAttachment } from "./attachments/staging";
import { dropAttachmentFile } from "./attachments/payload";
import {
  cleanupItemsOf,
  runCleanup,
  useCleanupStore,
  type CleanupRequest,
} from "./attachments/cleanup";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { useDeployActions } from "./view/use-deploy-actions";
import { useAsk } from "./view/use-ask";
import { ChatColumn } from "./view/ChatColumn";
import type { MessageWindowController } from "./use-message-window";
import { FileChangesPane } from "./FileChangesPane";
import { ServiceDetailPane } from "./ServiceDetailPane";
import { ServiceListCard } from "./ServiceListCard";
import { useServiceListPanel } from "./service-list-panel-store";
import { StatusStack } from "./view/StatusStack";
import { useAgentStream } from "./view/use-agent-stream";

/**
 * Work模式 —— **应用级工作台**（整个窗口切换）。
 *
 * 挂在 `App` 最外层（`fixed inset-0`），覆盖标题栏以下的全部区域：Work开启时
 * 底层终端仍然挂载（SSH 会话、滚动、草稿都不丢），只是被盖住。
 *
 * 布局：左侧会话 / 附件 / 任务，中间对话与部署过程，右侧按需展开预检、步骤、
 * 日志（默认收起，让对话有足够宽度）。状态在 `useExtremeStore` 里，所以退出
 * Work或切服务器时，任务与对话都还在。
 */

export function ExtremeCoreView() {
  const { t, i18n } = useTranslation();
  const active = useExtremeStore((state) => state.active);
  /** 服务器配置 id：同名服务器 / 同地址不同账号靠它区分。 */
  const serverId = useExtremeStore((state) => state.serverId);
  const server = useExtremeStore((state) => state.server);
  const servers = useDomainStore((state) => state.servers);
  const boundServerExists = Boolean(serverId && servers.some((item) => item.id === serverId));
  /** 当前绑定的 SSH 连接；`null` = 这条对话所属服务器现在没有可用连接。 */
  const sessionId = useExtremeStore((state) => state.sessionId);
  const messages = useExtremeStore((state) => state.messages);
  const workspaces = useExtremeStore((state) => state.workspaces);
  const workspaceId = useExtremeStore((state) => state.workspaceId);
  const databaseOpen = Boolean(workspaces.find(entry => entry.id === workspaceId)?.databaseProfileId);
  const { task: database, activity: databaseActivity, slowTask, revision: databaseRevision } = useDatabaseConversations(workspaces, workspaceId, active);
  const sideChatMemory = useSideChatMemory();
  const openSql = useSqlLauncher(database, workspaceId);
  const databaseProfile = database?.target?.profile;
  const visibleMessages = useMemo(() => databaseOpen
    ? messages.map(message => databaseMessageView(message, databaseProfile))
    : messages, [messages, databaseOpen, databaseProfile, i18n.language]);
  const databaseContext = useMemo(() => ({ task: database, revision: databaseRevision }), [database, databaseRevision]);
  const railCollapsed = useExtremeStore((state) => state.railCollapsed);
  const [sidebarPreview, setSidebarPreview] = useState(false);
  const sidebarPreviewTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const cancelSidebarPreviewClose = () => {
    if (sidebarPreviewTimer.current !== null) clearTimeout(sidebarPreviewTimer.current);
    sidebarPreviewTimer.current = null;
  };
  const closeSidebarPreviewSoon = () => {
    cancelSidebarPreviewClose();
    sidebarPreviewTimer.current = setTimeout(() => setSidebarPreview(false), 220);
  };
  useEffect(() => () => cancelSidebarPreviewClose(), []);
  useEffect(() => {
    if (!railCollapsed) setSidebarPreview(false);
  }, [railCollapsed]);
  useEffect(() => {
    if (!sidebarPreview) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setSidebarPreview(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [sidebarPreview]);
  const serviceListSelection = useServiceListPanel((state) =>
    workspaceId ? state.selections[workspaceId] : undefined,
  );
  const selectedServiceList = useMemo(() => {
    if (!serviceListSelection) return undefined;
    for (let index = messages.length - 1; index >= 0; index -= 1) {
      const part = messages[index].parts?.find(
        (entry) => entry.kind === "service-list" && entry.list.listId === serviceListSelection.listId,
      );
      if (part?.kind === "service-list") return part.list;
    }
    return undefined;
  }, [messages, serviceListSelection]);
  const openWorkspace = useExtremeStore((state) => state.openWorkspace);
  const serviceDetailTargetByWorkspace = useExtremeStore(
    (state) => state.serviceDetailTargetByWorkspace,
  );
  const openServiceDetail = useExtremeStore((state) => state.openServiceDetail);
  const renameWorkspace = useExtremeStore((state) => state.renameWorkspace);
  const removeWorkspace = useExtremeStore((state) => state.removeWorkspace);
  const addFolders = useExtremeStore((state) => state.addFolders);
  const [workspaceTarget, setWorkspaceTarget] = useState<WorkspaceTarget | null>(null);
  /** 任务历史「打开原对话」的落点：携带对话、任务与递增 nonce，定位完成后再消费。 */
  const historyLocateNonceRef = useRef(0);
  const [historyFocus, setHistoryFocus] = useState<HistoryLocateTarget | null>(null);
  const historyFocusRef = useRef(historyFocus);
  historyFocusRef.current = historyFocus;
  /** 仅在前台对话用户主动入队时递增，通知停靠托盘切换到队列页签（后台入队不抢占）。 */
  const [foregroundEnqueueNonce, setForegroundEnqueueNonce] = useState(0);
  /**
   * 任务执行中发送一句话时走哪条路：
   * * `steer` —— **补充给当前任务**，下一步开始前生效；
   * * `queue` —— **完成后发送**，进入这条对话的队列，等它空闲后按顺序发。
   */
  // 执行中再发一条默认进队列：用户明确要"一条一条来"，不再悄悄并进当前任务。
  const defaultSendWhileRunning = useExtremeSettingsStore((state) => state.sendWhileRunning);
  const [sendWhileRunning, setSendWhileRunning] = useState<"steer" | "queue">(
    defaultSendWhileRunning,
  );
  useEffect(() => {
    setSendWhileRunning(defaultSendWhileRunning);
  }, [defaultSendWhileRunning]);
  /**
   * 「完成后发送」的队列（store 里按对话分桶）。
   *
   * 只显示**当前这条对话**的项；派发在后台按对话各自进行，切走也照常发。
   */
  const queuedSends = useExtremeStore((state) => state.queuedSends);
  const queueSend = useExtremeStore((state) => state.queueSend);
  const dropSend = useExtremeStore((state) => state.dropSend);
  const moveSendUp = useExtremeStore((state) => state.moveSendUp);
  const failSend = useExtremeStore((state) => state.failSend);
  const retrySend = useExtremeStore((state) => state.retrySend);
  const updateSendText = useExtremeStore((state) => state.updateSendText);
  const patchWorkspaceContext = useExtremeStore((state) => state.patchWorkspaceContext);
  const connections = useExtremeStore((state) => state.connections);
  const fileChanges = useExtremeStore((state) => state.fileChanges);
  const currentQueue = useMemo(() => sendsFor(queuedSends, workspaceId), [queuedSends, workspaceId]);
  const workspaceChangedFiles = useMemo<DockChangedFile[]>(() => {
    if (!workspaceId) return [];
    const latestByPath = new Map<string, { item: DockChangedFile; at: number; step: number }>();
    for (const item of Object.values(fileChanges)) {
      if (item.workspaceId !== workspaceId || !item.path) continue;
      const existing = latestByPath.get(item.path);
      if (
        !existing ||
        item.createdAt > existing.at ||
        (item.createdAt === existing.at && item.stepIndex >= existing.step)
      ) {
        latestByPath.set(item.path, {
          item: {
            id: item.id,
            taskId: item.taskId,
            path: item.path,
            additions: item.additions,
            deletions: item.deletions,
            created: item.created,
            status: item.status,
          },
          at: item.createdAt,
          step: item.stepIndex,
        });
      }
    }
    return [...latestByPath.values()]
      .sort((a, b) => b.at - a.at || b.step - a.step)
      .map((entry) => entry.item);
  }, [fileChanges, workspaceId]);
  const workspaceChangedFilesCount = workspaceChangedFiles.length;
  /** 编辑排队项：取回队列、放回输入框与勾选，改完重新发送（会排到队尾）。 */
  const editQueuedSend = (item: QueuedSend) => {
    dropSend(item.id);
    setDraft(draft.trim() ? `${draft}\n${item.text}` : item.text);
    setSelectedAttachmentIds((ids) => [
      ...new Set([...ids, ...item.attachments.map((file) => file.id)]),
    ]);
    requestAnimationFrame(() => {
      document.querySelector<HTMLTextAreaElement>(".extreme-core textarea")?.focus();
    });
  };

  /** 防止同一队列项被快速连点重复补充。 */
  const steeringQueueIdsRef = useRef<Set<string>>(new Set());
  /** 把排队中的文本立即作为补充要求发给当前正在运行的任务（Codex Steer）。 */
  const steerQueuedSend = async (item: QueuedSend) => {
    // 带附件的队列项不支持立即补充（steer 接口只接收纯文本，避免静默丢附件）。
    if (item.attachments.length || item.picked.length || item.error) return;
    if (steeringQueueIdsRef.current.has(item.id)) return;
    const state = useExtremeStore.getState();
    const runningTask = workspaceTask(state.tasks, item.workspaceId);
    if (!runningTask || state.workspaceId !== item.workspaceId ||
        (item.serverId !== undefined && item.serverId !== state.serverId) ||
        needsDecision(runningTask, state.messages, currentApprovals.length > 0) ||
        !state.queuedSends.includes(item)) return;
    steeringQueueIdsRef.current.add(item.id);
    /*
     * 像正常发一条消息：**气泡立刻上去**，再从队列里移除；
     * 后端接受后 `steer_applied` 会另起一条回复接在下面，前面的对话原样保留。
     */
    const bubbleId = `msg-${crypto.randomUUID()}`;
    pushMessageTo(item.workspaceId, { id: bubbleId, role: "user", text: item.text, contextCards: item.contextCards });
    dropSend(item.id);
    try {
      await deliverSteer({
        owner: item.workspaceId, taskId: runningTask.id, bubbleId,
        payload: steerText(item.text, item.contextCards), declined: t("请检查当前任务状态后重发。"),
        openPendingReply, acknowledgePendingReply, removeMessageIn, patchMessageIn,
      });
    } finally {
      steeringQueueIdsRef.current.delete(item.id);
    }
  };

  /*
   * 手动终端的 PTY 通道跟着会话走：
   * - 换会话时关掉上一条 channel（远端 shell 不会留着）；
   * - 组件卸载（退出超能）时把所有通道一起释放。
   * 切右栏标签不会触发这两条 effect，输入与回显保留。
   */
  useEffect(() => {
    const id = workspaceId;
    return () => {
      if (id) {
        disposeManualShell(id);
        for (const tab of useExtremeStore.getState().paneLists[id] ?? []) {
          if (tab.startsWith("terminal:")) disposeManualShell(paneScope(id, tab));
        }
      }
    };
  }, [workspaceId]);
  useEffect(() => () => disposeAllManualShells(), []);

  const plan = useExtremeStore((state) => state.plan);
  const planSession = useExtremeStore((state) => state.planSession);
  const notice = useExtremeStore((state) => state.notice);
  const panelOpen = useExtremeStore((state) => state.panelOpen);

  const panelTarget = useExtremeStore((state) => state.panelTarget);
  const openPanel = useExtremeStore((state) => state.openPanel);
  const browserByWorkspace = useExtremeStore((state) => state.browserByWorkspace);
  const setBrowserUrl = useExtremeStore((state) => state.setBrowserUrl);
  const logSourceByWorkspace = useExtremeStore((state) => state.logSourceByWorkspace);
  const setLogSource = useExtremeStore((state) => state.setLogSource);
  const setRemotePath = useExtremeStore((state) => state.setRemotePath);
  const [askError, setAskError] = useState<string | null>(null);
  const {
    paneTab,
    paneLists,
    closePane,
    paneView,
    terminalPane,
    setPaneTab,
    setPaneView,
    setPaneWidth,
    setPaneDragging,
    setTerminalPane,
    paneShown,
    pendingChangeCount,
    openPaneTab,
    changeFocus,
    openChanges,
    openAllChanges,
    collapsePane,
    togglePane,
    rowRef,
    railRef,
    paneFit,
    paneOverlay,
    onPaneOuterDragStart,
  } = usePane({ active, workspaceId, setAskError });
  const browserDrafts = useRef(new Map<string, string>());
  const openTabs = paneLists[workspaceId ?? ""] ?? [paneTab];
  const activeTool = paneKind(paneTab);
  const scope = workspaceId ? paneScope(workspaceId, paneTab) : "";
  const scopedFiles = activeTool === "files" && paneTab !== "files";
  const initialFilePath = useMemo(() => scopedFiles && paneShown
    ? useExtremeStore.getState().remotePathByWorkspace[scope] : undefined, [scopedFiles, scope, paneShown]);
  const shellView = useExtremeStore(s => s.terminalPaneByWorkspace[scope]);
  // PTYs and tail streams outlive React tab switches, but not closing their own tab.
  useEffect(() => useExtremeStore.subscribe((next, prev) => {
    if (next.paneLists === prev.paneLists) return;
    for (const [id, tabs] of Object.entries(prev.paneLists)) {
      if (tabs === next.paneLists[id]) continue;
      for (const tab of tabs) {
        if (next.paneLists[id]?.includes(tab)) continue;
        const key = paneScope(id, tab);
        if (paneKind(tab) === "terminal") disposeManualShell(key);
        if (paneKind(tab) === "browser") browserDrafts.current.delete(key);
        if (paneKind(tab) === "logs") useLogStreamStore.getState().stopWorkspace(key);
      }
    }
  }), []);
  const openReplyTerminal = useCallback(() => openPaneTab("terminal", "manual"), [openPaneTab]);
  const paneToggleRequest = useExtremeStore((state) => state.paneToggleRequest);
  const handledPaneToggleRef = useRef(paneToggleRequest);
  useEffect(() => {
    if (paneToggleRequest === handledPaneToggleRef.current) return;
    handledPaneToggleRef.current = paneToggleRequest;
    if (useExtremeStore.getState().active && useExtremeStore.getState().workspaceId) {
      togglePane();
    }
  }, [paneToggleRequest, togglePane]);
  const windowControllerRef = useRef<MessageWindowController | null>(null);
  const focusTaskId = useExtremeStore((state) => state.focusTaskId);
  const focusTaskRequest = useExtremeStore((state) => state.focusTaskRequest);
  const clearFocusTask = useExtremeStore((state) => state.clearFocusTask);

  /** 文件变更摘要：事件与右栏查询都写进 store（正文按需加载）。 */
  const mergeFileChange = useExtremeStore((state) => state.mergeFileChange);
  const logStream = useLogStreamStore(state => activeTool === "logs" ? activeLogFor(state, scope) : undefined);
  const liveLogIds = useLogStreamStore(state => workspaceId ? openTabs.filter(tab => {
    if (paneKind(tab) !== "logs") return false;
    const status = activeLogFor(state, paneScope(workspaceId, tab))?.status;
    return status === "connecting" || status === "live";
  }).join(",") : "");
  /** 输入框底栏：上下文范围 / 输出形态 / 自选材料（按会话记忆）。 */
  const chatPrefs = useExtremeStore((state) => state.chatPrefs);
  const followLatest = useExtremeSettingsStore((state) => state.followLatest);
  const motionMode = useExtremeSettingsStore((state) => state.motion);
  const setContextMode = useExtremeStore((state) => state.setContextMode);
  const setOutputStyle = useExtremeStore((state) => state.setOutputStyle);
  const removePicked = useExtremeStore((state) => state.removePicked);
  const addPicked = useExtremeStore((state) => state.addPicked);
  const clearPicked = useExtremeStore((state) => state.clearPicked);
  const setProviderId = useExtremeStore((state) => state.setProviderId);
  /** 按模型记住的上下文预算与思考强度（模型默认 + 当前会话覆盖）。 */
  const baseModelSettings = useExtremeStore((state) => state.modelSettings);
  const modelOverrides = useExtremeStore((state) => state.modelSettingsByWorkspace);
  const modelSettings = useMemo(
    () =>
      mergedModelSettings({
        workspaceId,
        modelSettings: baseModelSettings,
        modelSettingsByWorkspace: modelOverrides,
      }),
    [workspaceId, baseModelSettings, modelOverrides],
  );
  const setModelSetting = useExtremeStore((state) => state.setModelSetting);
  /** 已配置且启用的模型（底栏「模型」菜单用）。 */
  const providers = useProviderChoices(active, chatPrefs.providerId ?? null, chatPrefs.providerModel);
  const executing = useExtremeStore((state) => state.executing);
  const setExecutingFor = useExtremeStore((state) => state.setExecutingFor);

  const pushMessage = useExtremeStore((state) => state.pushMessage);
  const setMessages = useExtremeStore((state) => state.setMessages);
  const setAttachments = useExtremeStore((state) => state.setAttachments);
  /** 按**对话**回写附件：后台动作（上传完成）不能写进当前镜像。 */
  const setAttachmentsIn = useExtremeStore((state) => state.setAttachmentsIn);
  const setPlan = useExtremeStore((state) => state.setPlan);
  const setPlanSession = useExtremeStore((state) => state.setPlanSession);
  const updatePlan = useExtremeStore((state) => state.updatePlan);
  const setNotice = useExtremeStore((state) => state.setNotice);
  const {
    attachments,
    selectedAttachmentIds,
    setSelectedAttachmentIds,
    clearSelectedAttachmentsFor,
    composerAttachments,
    preview,
    setPreview,
    filePreview,
    setFilePreview,
    focusId,
    setFocusId,
    addFiles,
    collectDropped,
    handlePreview,
    handleRemoveAttachment,
    handleAttachmentRemove,
    openArtifact,
    handleAttachmentPreview,
    handleAddToChat,
    addTerminalOutput,
    handleAddRemoteToChat,
  } = useAttachments({ workspaceId, sessionId, t, setAttachments, setNotice, addPicked, openPaneTab });
  /** 右栏「附件」只展示真实上传/添加的服务器文件，不把粘贴/引用/终端生成的会话内 `.txt` 片段混进去。 */
  const panelAttachments = useMemo(
    () => attachments.filter((item) => !item.inlineText),
    [attachments],
  );
  const panelSelectedIds = useMemo(
    () =>
      selectedAttachmentIds.filter((id) =>
        panelAttachments.some((item) => item.id === id),
      ),
    [panelAttachments, selectedAttachmentIds],
  );
  const setModel = useExtremeStore((state) => state.setModel);
  const patchMessage = useExtremeStore((state) => state.patchMessage);
  const patchMessageIn = useExtremeStore((state) => state.patchMessageIn);
  const pushMessageTo = useExtremeStore((state) => state.pushMessageTo);
  const removeMessageIn = useExtremeStore((state) => state.removeMessageIn);
  const setDraftText = useExtremeStore((state) => state.setDraftText);
  const setDraftTextFor = useExtremeStore((state) => state.setDraftTextFor);
  const setPanelOpen = useExtremeStore((state) => state.setPanelOpen);
  const upsertTask = useExtremeStore((state) => state.upsertTask);
  const upsertReport = useExtremeStore((state) => state.upsertReport);
  const tasks = useExtremeStore((state) => state.tasks);

  const [preflight, setPreflight] = useState<PreflightResult | null>(null);
  const [, setPreflightError] = useState<string | null>(null);
  /**
   * 草稿：本地态 + store 双写，并按对话记录编辑版本。
   *
   * 异步发送失败时只允许在「仍在原对话 + 提交清空后未被编辑 + 当前草稿仍为空」
   * 三个条件同时成立时自动恢复，绝不覆盖切对话或新输入的草稿。
   */
  const draftVersionByWorkspaceRef = useRef<Map<string, number>>(new Map());
  const bumpDraftVersion = useCallback((wsId: string | null | undefined) => {
    if (!wsId) return 0;
    const next = (draftVersionByWorkspaceRef.current.get(wsId) ?? 0) + 1;
    draftVersionByWorkspaceRef.current.set(wsId, next);
    return next;
  }, []);
  const getDraftVersion = useCallback(
    (wsId: string) => draftVersionByWorkspaceRef.current.get(wsId) ?? 0,
    [],
  );
  const [draft, setDraftState] = useState(() => useExtremeStore.getState().draft);
  const setDraft = useCallback(
    (value: string) => {
      bumpDraftVersion(useExtremeStore.getState().workspaceId);
      setDraftState(value);
      setDraftText(value);
    },
    [bumpDraftVersion, setDraftText],
  );
  const restoreDraftIfUntouched = useCallback(
    (
      wsId: string,
      expectedVersion: number,
      text: string,
      attachmentIds?: string[],
    ): boolean => {
      const state = useExtremeStore.getState();
      if (state.workspaceId !== wsId) return false;
      if ((draftVersionByWorkspaceRef.current.get(wsId) ?? 0) !== expectedVersion) {
        return false;
      }
      if (state.draft.trim().length > 0) return false;
      bumpDraftVersion(wsId);
      setDraftState(text);
      setDraftTextFor(wsId, text);
      if (attachmentIds?.length) {
        const availableIds = new Set(state.attachments.map((item) => item.id));
        const restorable = attachmentIds.filter((id) => availableIds.has(id));
        if (restorable.length > 0) {
          setSelectedAttachmentIds((prev) => [...new Set([...prev, ...restorable])]);
        }
      }
      return true;
    },
    [bumpDraftVersion, setDraftTextFor, setSelectedAttachmentIds],
  );
  const [asking, setAsking] = useState(false);
  /**
   * 每结束一次运行就 +1，用来唤醒「完成后发送」的派发。
   *
   * `inFlightRef` 是 ref，清掉它不会触发重渲染 —— 而 `setAsking(false)` 可能
   * 在终态事件里就已经发生了，effect 再跑时 inFlight 还在，于是那条对话的
   * 队列就永远卡住。这个计数器保证"结束之后一定会再判断一次"。
   */
  const [runEpoch, setRunEpoch] = useState(0);
  /**
   * 任务级用量：按 taskId 存在 store 里（并落盘）。
   *
   * 不从组件 state 走：切会话、退出再进都要能按当前任务取回来，任务结束后
   * 也要保留最终值。
   */
  const taskUsage = useExtremeStore((state) => state.taskUsage);
  const setTaskUsage = useExtremeStore((state) => state.setTaskUsage);
  const unread = useExtremeStore((state) => state.unread);
  const historyError = useExtremeStore((state) => state.historyError);
  const dismissHistoryError = useExtremeStore((state) => state.dismissHistoryError);
  /**
   * 两阶段停止：点了停止 → 记下 taskId（显示"正在停止"），
   * 直到后端给出终态事件才移除。**不能**在点下去的瞬间就显示"已停止"。
   *
   * 按 taskId 记而不是一个布尔：A 在停止时切到 B，B 不该跟着显示"正在停止"。
   */
  const [stoppingIds, setStoppingIds] = useState<Set<string>>(() => new Set());
  /**
   * 停止已发出、后端迟迟没有确认的 taskId。
   *
   * 只在这种时候才出现「强制结束」：正常停止的几秒里不该让用户误点，把一个
   * 其实能正常收尾的任务硬砍掉。
   */
  const [stopOverdueId, setStopOverdueId] = useState<string | null>(null);
  /**
   * 每条运行进入"正在停止"的时刻。
   *
   * 后端可能因为一条长命令迟迟不确认；超过 8 秒就把「强制结束」摆出来，用户
   * 不必无限重试。用 ref + 一个全局 interval（而不是每个任务一个 setTimeout）：
   * 切走 / 卸载时不会留下孤儿定时器。
   */
  const stoppingSinceRef = useRef<Map<string, number>>(new Map());
  useEffect(() => {
    for (const id of [...stoppingSinceRef.current.keys()]) {
      if (!stoppingIds.has(id)) stoppingSinceRef.current.delete(id);
    }
    if (stoppingIds.size === 0) return undefined;
    const now = Date.now();
    for (const id of stoppingIds) {
      if (!stoppingSinceRef.current.has(id)) stoppingSinceRef.current.set(id, now);
    }
    const timer = window.setInterval(() => {
      const at = Date.now();
      const overdue = [...stoppingIds].find(
        (id) => at - (stoppingSinceRef.current.get(id) ?? at) > 8000,
      );
      if (overdue) setStopOverdueId((current) => current ?? overdue);
    }, 2000);
    return () => window.clearInterval(timer);
  }, [stoppingIds]);
  /**
   * 部署计划已请求停止、当前步骤还没跑完。
   *
   * 与 Agent 的两阶段停止分开：计划是本地循环（`stopRef`），没有后端确认，
   * 但同样要"点了就显示正在停止"，否则用户会以为没点上而连按。
   */
  const [planStopping, setPlanStopping] = useState(false);
  /** 计划跑完 / 被中止：把"正在停止"收掉，停止键回到发送键。 */
  useEffect(() => {
    if (!executing) setPlanStopping(false);
  }, [executing]);
  // Only selecting a source explicitly opens it. Typed numbers remain chat.
  const [logOptions, setLogOptions] = useState<Record<string, { scope: RequestScope; choices: LogSource[] }>>({});
  const logChoices = workspaceId ? logOptions[workspaceId] : undefined;
  const dismissLogChoices = () => setLogOptions(all => {
    if (!workspaceId) return all;
    const next = { ...all };
    delete next[workspaceId];
    return next;
  });
  /**
   * 异步探测（日志来源 / 面板目标）的归属号：只有发起它的那条对话、那次连接
   * 还在前台时，结果才允许落界面。
   */
  const scopeTracker = useRef<ScopeTracker | null>(null);
  if (!scopeTracker.current) scopeTracker.current = createScopeTracker();
  /**
   * 后台对话的待打开面板：探测完成时它不在前台，就记下来，**切回去再开**。
   *
   * 结果归发起的对话（消息也写回它自己那条），既不丢掉、也不弹到别人脸上。
   */
  const pendingPanelRef = useRef<Map<string, PanelRequest & { scope: RequestScope }> | null>(null);
  if (!pendingPanelRef.current) pendingPanelRef.current = new Map();
  /** 事件丢失 / 快照超时：这次运行的进度不明，需要重新核对。 */
  const [staleTaskId, setStaleTask] = useState<string | null>(null);
  const staleTask = staleTaskId && tasks[staleTaskId]?.workspaceId === workspaceId ? staleTaskId : null;
  const [retryMessage, setRetryMessage] = useState<ExtremeMessage | null>(null);
  const historyOpen = useExtremeStore((state) => state.historyOpen);
  const chatSearchOpen = useExtremeStore((state) => state.chatSearchOpen);
  const setChatSearchOpen = useExtremeStore((state) => state.setChatSearchOpen);
  const setHistoryOpen = useExtremeStore((state) => state.setHistoryOpen);
  /**
   * 主内容区当前打开的页面；null = 首页对话。
   *
   * 页面在 main 里切换，但聊天组件保持挂载（用 hidden 隐藏），这样返回时
   * 草稿、滚动位置和右栏都不重置；后台任务也照常继续。
   */
  const [mainView, setMainView] = useState<ExtremeManagementPage | "new-task" | null>(null);
  const previousRailCollapsed = useRef(railCollapsed);
  useEffect(() => {
    if (previousRailCollapsed.current && !railCollapsed && mainView && mainView !== "automations" && mainView !== "security") setMainView(null);
    previousRailCollapsed.current = railCollapsed;
  }, [railCollapsed, mainView]);
  const chatContentRef = useRef<HTMLDivElement>(null);
  const composerFocusOnReturn = useRef<{ input: HTMLTextAreaElement; workspaceId: typeof workspaceId } | null>(null);

  const focusedComposer = () => {
    const input = chatContentRef.current?.querySelector<HTMLTextAreaElement>("[data-extreme-composer] textarea");
    return input && document.activeElement === input ? input : null;
  };
  const openContentPage = (page: ExtremeManagementPage | "new-task") => {
    if (!mainView) {
      const input = focusedComposer();
      composerFocusOnReturn.current = input ? { input, workspaceId } : null;
    }
    setMainView(page);
  };
  useLayoutEffect(() => {
    if (mainView) return;
    const restore = composerFocusOnReturn.current;
    composerFocusOnReturn.current = null;
    if (restore && restore.workspaceId === workspaceId && restore.input.isConnected) {
      restore.input.focus({ preventScroll: true });
    }
  }, [mainView, workspaceId]);
  /** MCP 页默认标签：从输入区「打开市场 / 管理连接」进来时直达对应页。 */
  const [mcpTab, setMcpTab] = useState<"market" | "connections">("market");
  /**
   * 正文最多占聊天区约三分之一（按行高 ~24px 折算）。
   *
   * 超过后在输入框**内部**滚动，底部四个控件始终留在原位。
   */
  const [composerMaxRows, setComposerMaxRows] = useState(8);
  useEffect(() => {
    const update = () => {
      const rows = Math.floor((window.innerHeight * 0.33) / 24);
      setComposerMaxRows(Math.max(4, Math.min(16, rows)));
    };
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, []);
  const {
    approvalEntries,
    approvalEntriesRef,
    currentApprovals,
    approval,
    decideApprovalRef,
    setApprovalEntry,
    updateApprovalEntry,
    dropApprovals,
    dropClosedApprovals,
  } = useApprovalEntries(tasks, workspaceId);
  const inlineApprovalKeys = useMemo(() => {
    const keys = new Set<string>();
    for (const entry of currentApprovals) {
      const { taskId, callId, stepIndex } = entry.approval;
      const step = tasks[taskId]?.steps.find((item) => item.id === `agent-${stepIndex}`);
      if (step?.category !== "internal" && step?.category !== "denied" && !step?.stale &&
        (step?.state == null || step.state === "waiting" || step.state === "pending") &&
        approvalMessage(messages, entry)) {
        keys.add(approvalKeyOf(taskId, callId));
      }
    }
    return keys;
  }, [currentApprovals, messages, tasks]);
  const inlineApprovals = useMemo(() => Object.fromEntries(
    Object.entries(approvalEntries).filter(([key, entry]) => entry.closed || inlineApprovalKeys.has(key)),
  ), [approvalEntries, inlineApprovalKeys]);
  /**
   * 当前是否深色主题。
   *
   * antd 的算法不读 CSS 变量，只能靠它显式切 `darkAlgorithm` /
   * `defaultAlgorithm`；用 MutationObserver 跟住 `data-theme` 的变化，
   * 用户在设置里切换主题时Work内的弹窗、输入框也会跟着变。
   */
  const [dark, setDark] = useState(
    () => document.documentElement.dataset.theme !== "light",
  );
  useEffect(() => {
    const root = document.documentElement;
    const sync = () => setDark(root.dataset.theme !== "light");
    sync();
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => observer.disconnect();
  }, []);
  /**
   * 服务器上的**临时工作目录**（空 = 还没上传）。
   *
   * 拖进来的文件默认只在本机读取：二进制读不到内容，超大项目也读不全。
   * 点「上传到服务器」后，所有附件按原目录结构落到这个目录，之后既能让我
   * 按路径读（`cat` / `head`），部署计划也能直接从它里面复制 —— 退出Work
   * 或清空上下文时整个目录会被删掉。
   */
  const [remoteRoot, setRemoteRoot] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  /** 用户点了「取消任务」：执行循环在下一步之前看到它就停下。 */
  /**
   * 哪些**部署任务**被要求停止（按 taskId）。
   *
   * 以前是一个全局布尔：A 在停止时启动 B 会把它清掉，停止 A 也可能影响 B。
   * 现在停止指令跟着任务走，跨对话互不干扰。
   */
  const stopTasksRef = useRef<Set<string>>(new Set());
  /**
   * 本次计划的稳定 id：写入本地库时作为主键。
   *
   * 重试 / 继续执行会复用同一个 id，于是历史里是一条被更新的记录，而不是
   * 每次点「继续」都多出一条。
   */
  const planTaskIdRef = useRef<string | null>(null);
  /**
   * 每个 taskId 的**原始 Agent 步骤**。
   *
   * 卡片里的 `DeployStep` 是渲染模型（`write_file` 的命令体已被替换成路径），
   * 增量事件必须合并回原始步骤再整体重算，否则 `step_output` 会把标题与
   * 备份信息冲掉。
   */
  const agentStepsRef = useRef<Map<string, AgentStep[]>>(new Map());
  /** cwd 变化 → 右侧文件面板跟随。 */
  const [followNonce, setFollowNonce] = useState(0);
  /** 下一次请求从这里开始：接着上一轮命令所在的目录。 */
  const agentCwdRef = useRef<string | null>(null);
  const [dragOver, setDragOver] = useState(false);
  /**
   * 「更新现有服务」的**只读探测结果**。
   *
   * 有值就说明用户点了入口、正在等服务选择：界面上显示成一条可点的候选栏。
   * 探测只跑 `docker ps` 与 `docker inspect`，不改任何东西。
   */
  const [candidates, setCandidates] = useState<ServiceCandidate[] | null>(null);
  const [probing, setProbing] = useState(false);
  /**
   * 权限模式。默认**只读**：查询直接执行，写 / 改 / 删确认一次、sudo 禁用。
   *
   * 打开「完全权限」后写入 / 修改 / 删除直接执行（写文件仍会自动备份），
   * 并允许 sudo；"只查询"的请求由后端执行器拦下写操作（见 `permissions.ts`）。
   */
  const permissionDefault = useExtremePermissionsStore((state) => state.defaultMode);
  const permissionByServer = useExtremePermissionsStore((state) => state.byServer);
  const permissionByWorkspace = useExtremePermissionsStore((state) => state.byWorkspace);
  const setWorkspacePermission = useExtremePermissionsStore((state) => state.setWorkspaceMode);
  const permission = effectivePermission(
    { defaultMode: permissionDefault, byServer: permissionByServer, byWorkspace: permissionByWorkspace },
    workspaceId,
    serverId,
  );
  const setPermission = useCallback(
    (mode: PermissionMode) => {
      if (workspaceId) setWorkspacePermission(workspaceId, mode);
    },
    [setWorkspacePermission, workspaceId],
  );
  /*
   * 进入一条对话时把当时的权限**钉住**：之后在权限页改「新任务默认值」
   * 只影响以后创建的对话，不会悄悄改掉正在用的这条。
   * 用户显式点「跟随默认」会移除覆盖，那之后才随默认值走。
   */
  useEffect(() => {
    if (!workspaceId) return;
    const state = useExtremePermissionsStore.getState();
    if (!state.byWorkspace[workspaceId]) {
      state.setWorkspaceMode(workspaceId, effectivePermission(state, null, serverId));
    }
  }, [workspaceId, serverId]);
  /**
   * 前置条件的实测结论（目录可写 / 磁盘 / 端口…）。
   *
   * 进极核时跑一次只读探测；结论随每次提问发给模型，也用于任务卡上的
   * "4/6 已验证 · 2 项阻塞"。因为带稳定 id，用户改完 DNS 后可以只复查那一项。
   */
  const [envChecks, setEnvChecks] = useState<CheckItem[]>([]);
  const envProbeKeyRef = useRef<string | null>(null);
  /**
   * 进极核后跑一次**只读**探测，把前置条件变成可核对的结论。
   *
   * 一次 SSH 拿齐：目录可写、磁盘余量、监听端口。失败时什么都不设 ——
   * `checks` 会因此停在"无法验证"，而不是编一个"通过"。
   */
  useEffect(() => {
    const home = preflight?.home;
    if (!active || !sessionId || !home) return undefined;
    const probeKey = `${sessionId}:${home}`;
    if (envProbeKeyRef.current === probeKey) return undefined;
    let cancelled = false;
    void (async () => {
      try {
        // 解压 + 备份大约占三倍体积，另留 200 MB 缓冲。
        const payload = attachments.reduce((sum, item) => sum + item.size, 0);
        const needBytes = payload * 3 + 200 * 1024 * 1024;
        const out = await opsApi.sshExec(sessionId, probeCommand(home), 25_000);
        if (cancelled || out.exit_code !== 0) return;
        envProbeKeyRef.current = probeKey;
        setEnvChecks(checksFromProbe({ probe: parseProbe(out.stdout), path: home, needBytes }));
      } catch {
        // 探测失败不阻塞对话：结论自然落到"无法验证"。
      }
    })();
    return () => {
      cancelled = true;
    };
    // 附件只影响 needBytes，不必因每次拖入而重跑探测。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, preflight?.home, sessionId]);
  /**
   * 每条对话各自的请求版本。
   *
   * 以前是全工作台一个计数器：B 一发请求就把 A 的版本号顶掉，A 虽然还能收
   * 正文，但上传 / 计划这类"前端接力"会以为自己过期了而被丢弃。版本号必须
   * 限定在所属对话内。
   */
  const askSeqRef = useRef<Record<string, number>>({});

  /* --------------------------------------------------------------------- *
   * 归属核对：每一步动作之前都要问一次"这条对话还在吗、连接还是那条吗"
   * --------------------------------------------------------------------- */

  /** 从 store 现读"当前世界"：不用渲染闭包，闭包可能是切走之前的。 */
  const scopeWorld = useCallback((): ScopeWorld => {
    const state = useExtremeStore.getState();
    return {
      workspaceId: state.workspaceId,
      sessionId: state.sessionId,
      workspaces: state.workspaces.map((entry) => ({
        id: entry.id,
        serverId: entry.serverId,
      })),
      connections: state.connections,
    };
  }, []);

  /** 这一步还能不能继续；不能就返回一句要写回原对话的原因。 */
  const scopeBlocked = useCallback(
    (scope: ActionScope): string | null => {
      const check = checkScope(scope, scopeWorld());
      return check.ok ? null : explainBlocker(check.reason, t);
    },
    [scopeWorld, t],
  );

  /** 快照所属对话是否就在眼前（只有这时才允许动右栏 / 焦点 / 草稿）。 */
  const scopeIsForeground = useCallback(
    (scope: ActionScope) => scopeForeground(scope, scopeWorld()),
    [scopeWorld],
  );

  /** 归属失效：暂停这一步，并在**原对话**里说明原因（绝不借用前台连接）。 */
  const pauseAction = useCallback(
    (scope: ActionScope, reason: string) => {
      pushMessageTo(scope.workspaceId, {
        id: `msg-${crypto.randomUUID()}`,
        role: "assistant",
        local: true,
        text: t("这一步没有继续：{{reason}}", { reason }),
      });
    },
    [pushMessageTo, t],
  );

  /**
   * 按钮入口的归属快照：就是"此刻界面上这条对话"。
   *
   * 与 `ask` 里的那份同构，只是数据现取；模型动作链始终用发起时的快照。
   */
  const currentScope = useCallback((): ActionScope => {
    const state = useExtremeStore.getState();
    const owner = state.workspaceId ?? "";
    return {
      workspaceId: owner,
      serverId: state.serverId,
      server: state.server ?? "",
      sessionId: state.sessionId ?? "",
      requestId: askSeqRef.current[owner] ?? 0,
      home: preflight?.home ?? null,
      permission,
      preflight,
      envChecks,
      attachments,
      prefs: { context: chatPrefs.context, output: chatPrefs.output, picked: chatPrefs.picked },
      focusId,
      selectedAttachmentIds,
      plan,
      planSession,
      planTaskId: planTaskIdRef.current ?? state.planTaskId,
      candidates,
      remoteRoot,
    };
  }, [
    attachments,
    candidates,
    chatPrefs.context,
    chatPrefs.output,
    chatPrefs.picked,
    envChecks,
    focusId,
    permission,
    plan,
    planSession,
    preflight,
    remoteRoot,
    selectedAttachmentIds,
  ]);


  /** 进行中请求的取消令牌（`ai_chat_cancel` 用它让后端断开）。 */
  const taskIdRef = useRef<string | null>(null);
  /** 每条任务启动时锁定的模型 / 强度 / 预算；续跑与后台切换都只认它。 */
  const taskSelectionsRef = useRef<Map<string, ModelSelection>>(new Map());
  /**
   * **用户明确确认过**的计划（按 taskId）。
   *
   * 模型输出 `[[start]]` 只是"它建议开始"，不是用户同意：这条链必须用过一次
   * 用户点击这版计划的确认按钮才放行，否则等于让模型自己按执行键。
   * 计划重新生成时清掉旧记录。
   */
  const userConfirmedPlansRef = useRef<Set<string>>(new Set());
  /**
   * 是否有一次运行在飞（**同步**）。
   *
   * `asking` 是 React state，连点两下时第二次读到的还是旧值；重试与重复提交
   * 都靠这个 ref 保证"只起一次"。
   */
  /**
   * 正在飞的运行，**按对话记录**。
   *
   * 全局一个布尔值会误伤：A 在跑时切到 B，B 明明空闲却发不出去。
   */
  const inFlightRef = useRef<Set<string>>(new Set());
  /** 正在等待附件上传完成后发送的对话集合（用于区分「上传中」与「任务执行中」）。 */
  const stagingWorkspacesRef = useRef<Set<string>>(new Set());
  const [attachmentSendStates, setAttachmentSendStates] = useState<Record<string, AttachmentSendState>>({});
  const attachmentSendState = workspaceId ? attachmentSendStates[workspaceId] : undefined;
  const updateAttachmentSendState = useCallback((owner: string, state: AttachmentSendState | null) => {
    setAttachmentSendStates((current) => {
      if (state) return { ...current, [owner]: state };
      if (!current[owner]) return current;
      const next = { ...current };
      delete next[owner];
      return next;
    });
  }, []);
  /**
   * 发送入口的**按对话同步锁**：连点 / 回车重复触发时只受理一次，且**绝不跨对话互锁**。
   *
   * 以前是全局布尔值：A 对话正在等待 141MB 附件上传时，切到 B 对话也会被拦住报
   * 「上一条消息正在发送：请稍候」。按 workspaceId 分桶后，A 上传不影响 B 正常发送。
   */
  const sendSeqRef = useRef(0);
  const sendingByWorkspaceRef = useRef<Map<string, number>>(new Map());
  /**
   * 这一轮发起时用的上下文 / 输出 / 模型。
   *
   * 运行中改选只对下一条生效；运行记录保留**发起那一刻**的事实。
   */
  const runMetaRef = useRef<{
    taskId: string;
    context: string;
    output: string;
    providerId: string | null;
  } | null>(null);

  const {
    streamingReplies,
    streamFilters,
    textBuffers,
    applyTerminalSnapshot,
    restoreLiveRun,
    saveAgentTask,
    openPendingReply,
    acknowledgePendingReply,
  } = useAgentStream({
    active,
    workspaceId,
    sessionId,
    t,
    agentStepsRef,
    agentCwdRef,
    taskIdRef,
    inFlightRef,
    approvalEntriesRef,
    setAsking,
    setStoppingIds,
    setStopOverdueId,
    setStaleTask,
    setFollowNonce,
    setNotice,
    setTaskUsage,
    upsertTask,
    patchMessage,
    patchMessageIn,
    pushMessageTo,
    mergeFileChange,
    dropApprovals,
    setApprovalEntry,
  });

  /**
   * 每条对话的**阅读位置**（滚动高度）。
   *
   * 切走时记下来、切回来还原：翻着历史被拉回底部，等于把"回忆"打断。
   */
  const scrollPositionsRef = useRef<Map<string, number>>(new Map());
  /**
   * 滚动容器与"贴着底部"的**用户意图**。
   *
   * 自动跟随只在用户本来就想看最新内容时生效：判断依据是真实输入
   * （滚轮 / 触摸 / 按键），不是"当前距底多少" —— 后者会被程序化滚动后的
   * 补发事件误判成"用户往上翻了"。细节见 `use-chat-scroll.ts`。
   */
  const {
    ref: scrollRef,
    stick: stickToBottom,
    follow: followBottom,
    restore: restoreScroll,
    atBottom,
    scrollToBottom,
  } = useChatScroll(active, followLatest);

  /*
   * Work自己是深色，但**不改全局主题**。
   *
   * 之前这里调 `setThemeMode("dark")`：它写的是全局偏好 + Windows 窗口材质，
   * 相当于"开一次Work把整个应用的配色改掉"，退出再恢复一次 —— 用户能明显
   * 感觉到闪一下，而且期间其他页面也跟着变。
   *
   * 现在深色 token 只在 `.extreme-core` 这棵子树内生效（见 extreme-core.css
   * 里的变量覆盖），外层主题、窗口材质、系统偏好都不动。
   */

  /*
   * 换服务器：先把上一台留下的东西全部清干净。
   *
   * 预检、错误、重试文本、预览、草稿都是**组件内**状态，不清就会把 A 的
   * 预检摘要和报错显示在 B 上（对话与附件已经在 store 里按会话分桶）。
   */
  const preflightSessionRef = useRef<string | null>(null);
  useEffect(() => {
    preflightSessionRef.current = null;
    envProbeKeyRef.current = null;
    setPreflight(null);
    setPreflightError(null);
    setNotice(null);
    setPreview(null);
    // 草稿跟着**对话**走：store 里已经切到目标那条了，这里只同步本地输入框。
    setDraftState(useExtremeStore.getState().draft);
    // 临时目录、候选服务、执行标记都只属于上一台：留着会显示/操作错服务器。
    setRemoteRoot(null);
    setCandidates(null);
    setProbing(false);
    setPlanStopping(false);
    setStopOverdueId(null);
    planTaskIdRef.current = null;
    // 目录由下方 layout effect 按对话恢复。后台任务仍会收到增量事件，
    // 只回收已移除任务的原始步骤，不能在切换连接时清空所有任务。
    const knownTasks = useExtremeStore.getState().tasks;
    for (const id of agentStepsRef.current.keys()) {
      if (!knownTasks[id]) agentStepsRef.current.delete(id);
    }
    /*
     * **待确认不能跟着会话清空。**
     *
     * 审批按 taskId + callId 归各自对话：切到另一台服务器时，A 那条任务还在
     * 等确认，清掉就等于把它的审批弄丢了（窗口收起后连通知也没了）。真实
     * 失效由 `approval_withdrawn` / 任务终态 / 后端拒绝来收。
     */
  }, [sessionId]);


  useLayoutEffect(() => {
    const state = useExtremeStore.getState();
    // 切对话：草稿、焦点、目录都从**目标那条**恢复，而不是清空。
    setDraftState(state.draft);
    setPreview(null);
    setFocusId(null);
    setFilePreview(null);
    setCandidates(null);
    setNotice(null);
    // 「停止没有确认」也只属于上一个对话：切走后不该跟着出现。
    setStopOverdueId(null);
    // 待确认按对话归属（见上）：切走不清理，切回来按 workspaceId 过滤显示。
    const savedPath = workspaceId ? state.remotePathByWorkspace[workspaceId] : undefined;
    setWorkspaceTarget(savedPath && sessionId ? { kind: "directory", path: savedPath, sessionId } : null);
    /*
     * 「谁在跑、停止按钮指向谁」是**按对话**的：A 在后台跑时切到 B，
     * B 不该显示停止，也不该把 A 的 taskId 当成自己的取消目标。
     */
    const runningTask = Object.values(state.tasks).find(
      (task) =>
        task.workspaceId === workspaceId &&
        (task.status === "running" || task.status === "confirming"),
    );
    setAsking(Boolean(runningTask));
    taskIdRef.current = runningTask?.id ?? null;
    // 下一次命令从这条对话最后那个任务的目录继续（没有就回到预检家目录）。
    agentCwdRef.current = latestTaskCwd(state.messages, state.tasks) ?? null;
    planTaskIdRef.current = state.planTaskId;
    // Only restore the managed staging directory of this workspace.
    const marker = workspaceId ? `/.bls-ops/staging/${workspaceId}/` : null;
    const path = state.attachments.find((item) => item.uploadState === "uploaded" &&
      marker && item.remotePath?.includes(marker))?.remotePath;
    setRemoteRoot(path && marker ? path.slice(0, path.indexOf(marker) + marker.length - 1) : null);
  }, [workspaceId, sessionId]);

  // 重连仍是同一条对话，保留刚失败的请求以供重试。
  useLayoutEffect(() => {
    setAskError(null);
    setRetryMessage(null);
  }, [workspaceId]);

  // 后端可能先发现 SSH 已关闭，本地连接记录还来不及收到关闭事件。
  useEffect(() => {
    if (!askError || !serverId || !sessionId) return;
    let cancelled = false;
    void opsApi.sshStatus(sessionId).then((connected) => {
      const store = useExtremeStore.getState();
      if (cancelled || connected !== false || store.connections[serverId]?.sessionId !== sessionId) return;
      useSessionStore.getState().remove(sessionId);
      store.markDisconnected(serverId);
    }).catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [askError, serverId, sessionId]);

  // 只读预检：同一条 SSH 会话进入时跑一次；在普通模式和超能模式间切换不重复执行。
  useEffect(() => {
    if (!active || !sessionId) return undefined;
    if (preflightSessionRef.current === sessionId) return undefined;
    let cancelled = false;
    setPreflightError(null);
    void runPreflight(sessionId)
      .then((result) => {
        if (!cancelled) {
          preflightSessionRef.current = sessionId;
          setPreflight(result);
        }
      })
      .catch((cause) => {
        if (!cancelled) setPreflightError(cause instanceof Error ? cause.message : t("预检失败"));
      });
    return () => {
      cancelled = true;
    };
  }, [active, sessionId, t]);

  /**
   * 实时记录当前对话的阅读位置：切到普通模式再切回超能时，DOM 会重新挂载，
   * 靠这里记录的 `scrollTop` 精准恢复离开前的阅读位置。
   */
  useLayoutEffect(() => {
    if (!active || !workspaceId) return undefined;
    const node = scrollRef.current;
    if (!node) return undefined;
    const recordScroll = () => {
      if (stickToBottom.current) scrollPositionsRef.current.delete(workspaceId);
      else scrollPositionsRef.current.set(workspaceId, node.scrollTop);
    };
    node.addEventListener("scroll", recordScroll, { passive: true });
    return () => {
      recordScroll();
      node.removeEventListener("scroll", recordScroll);
    };
  }, [active, scrollRef, stickToBottom, workspaceId]);

  /** 最后一条消息的文本长度：流式追加时 length 不变，靠它触发滚动。 */
  // A new user bubble resumes following for every execution target, including
  // queued sends and card actions. Switching workspaces preserves reading position.
  const priorTurn = useRef({ workspaceId, length: messages.length });
  useLayoutEffect(() => {
    const previous = priorTurn.current;
    priorTurn.current = { workspaceId, length: messages.length };
    if (!active || !followLatest || previous.workspaceId !== workspaceId ||
        messages.length <= previous.length || !messages.slice(previous.length).some(m => m.role === "user")) return;
    stickToBottom.current = true;
    windowControllerRef.current?.jumpToBottom();
    followBottom();
  }, [active, followLatest, workspaceId, messages, stickToBottom, followBottom]);

  const lastTextLength =
    messages.length > 0 ? messages[messages.length - 1].text.length : 0;

  useLayoutEffect(() => {
    if (!active || mainView !== null) return;
    // 有待执行的历史 / 通知定位指向当前对话时，不强制贴底，避免覆盖目标定位。
    const pendingHistory = historyFocusRef.current;
    const storeState = useExtremeStore.getState();
    const pendingNotify = storeState.focusTaskRequest;
    const hasLocateForWorkspace =
      Boolean(pendingHistory && pendingHistory.workspaceId === workspaceId) ||
      Boolean(
        pendingNotify &&
          (!pendingNotify.workspaceId || pendingNotify.workspaceId === workspaceId),
      ) ||
      Boolean(storeState.focusTaskId);
    if (hasLocateForWorkspace) {
      stickToBottom.current = false;
      return;
    }
    const saved = workspaceId ? scrollPositionsRef.current.get(workspaceId) : undefined;
    stickToBottom.current = true;
    if (saved !== undefined) restoreScroll(saved);
    else scrollToBottom();
  }, [active, mainView, workspaceId, stickToBottom, scrollToBottom, restoreScroll]);

  /** 计划步骤定位批次：切会话 / 连点会把上一批作废，迟到的回调不再动视图。 */
  const focusPlanRunRef = useRef(0);
  useEffect(
    () => () => {
      focusPlanRunRef.current += 1;
      useExtremeStore.setState({ stepReveal: null });
    },
    [workspaceId],
  );

  /**
   * 停靠托盘「任务列表」→ 聊天里的命令：按 `taskId + planStepId` 精确命中。
   */
  const scrollCollapsedPlanGroup = useCallback(
    (container: ParentNode, taskId: string, planStepId: string) => {
      const collapsedGroup = pickPlanGroup(container, taskId, planStepId);
      if (collapsedGroup) {
        stickToBottom.current = false;
        collapsedGroup.scrollIntoView({ block: "center", behavior: "smooth" });
      }
    },
    [stickToBottom],
  );

  const focusPlanStep = useCallback(
    (taskId: string, planStepId: string) => {
      const root = scrollRef.current;
      if (!root) return;
      const run = (focusPlanRunRef.current += 1);
      const alive = () => run === focusPlanRunRef.current;

      const pick = () => pickPlanRow(root, taskId, planStepId);
      const reveal = (node: HTMLElement) => {
        if (!alive()) return;
        stickToBottom.current = false;
        const attempts = node.closest<HTMLDetailsElement>("details.extreme-core-attempts");
        if (attempts) attempts.open = true;
        node.scrollIntoView({ block: "center", behavior: "smooth" });
        node.classList.add("extreme-core-locate-flash");
        window.setTimeout(() => node.classList.remove("extreme-core-locate-flash"), 1400);
      };

      const hit = pick();
      if (hit) {
        reveal(hit);
        return;
      }
      const targetMessage = [...useExtremeStore.getState().messages].reverse().find((message) =>
        message.parts?.some((part) => part.kind === "step" && part.taskId === taskId && part.planStepId === planStepId),
      );
      if (targetMessage) windowControllerRef.current?.ensureMessageMounted(targetMessage.id);
      scrollCollapsedPlanGroup(root, taskId, planStepId);
      useExtremeStore.setState({
        stepReveal: { workspaceId: workspaceId ?? "", taskId, planStepId },
      });
      let tries = 0;
      const tick = () => {
        if (!alive()) return;
        const node = pick();
        if (node) {
          reveal(node);
          window.setTimeout(() => {
            if (alive()) useExtremeStore.setState({ stepReveal: null });
          }, 300);
          return;
        }
        tries += 1;
        if (tries > 20) {
          useExtremeStore.setState({ stepReveal: null });
          setNotice(t("暂无执行记录"));
          return;
        }
        window.setTimeout(tick, 30);
      };
      window.setTimeout(tick, 30);
    },
    [scrollCollapsedPlanGroup, scrollRef, setNotice, stickToBottom, t, workspaceId],
  );

  /** 右栏执行输出 → 定位到对话里的对应步骤（支持任意 taskId + stepId，含虚拟化/收起步骤组）。 */
  const locateChatStep = useCallback(
    (taskId: string, stepId: string, callId?: string) => {
      const root = scrollRef.current;
      if (!root) return;
      const match = /^agent-(\d+)$/.exec(stepId);
      if (!match) return;
      const stepIndex = Number(match[1]);
      const workspaceAt = useExtremeStore.getState().workspaceId ?? "";
      const run = (focusPlanRunRef.current += 1);
      const alive = () => run === focusPlanRunRef.current;
      if (callId) stickToBottom.current = false;

      const pick = () => callId
        ? Array.from(root.querySelectorAll<HTMLElement>("[data-approval-key]")).find(
            (node) => node.dataset.approvalKey === approvalKeyOf(taskId, callId),
          )
        : Array.from(root.querySelectorAll<HTMLElement>("[data-step-index][data-task-id]")).find(
          (node) =>
            node.dataset.taskId === taskId && Number(node.dataset.stepIndex) === stepIndex,
        ) ?? null;

      const reveal = (node: HTMLElement) => {
        if (!alive()) return;
        stickToBottom.current = false;
        node.scrollIntoView({ block: "center", behavior: "smooth" });
        if (callId) node.focus({ preventScroll: true });
        node.classList.add("extreme-core-locate-flash");
        window.setTimeout(() => node.classList.remove("extreme-core-locate-flash"), 1400);
      };

      const hit = pick();
      if (hit) {
        reveal(hit);
        return;
      }

      const targetMessage = [...useExtremeStore.getState().messages].reverse().find((message) =>
        message.parts?.some(
          (part) =>
            part.kind === "step" && part.taskId === taskId && part.stepIndex === stepIndex,
        ),
      );
      if (targetMessage) windowControllerRef.current?.ensureMessageMounted(targetMessage.id);

      const collapsedGroup = Array.from(
        root.querySelectorAll<HTMLElement>("[data-step-group][data-task-id]"),
      ).find((group) => {
        if (group.getAttribute("data-task-id") !== taskId) return false;
        const indices =
          group.querySelector("[data-step-indices]")?.getAttribute("data-step-indices")?.split(/\s+/) ?? [];
        return indices.includes(String(stepIndex));
      });
      if (collapsedGroup) {
        stickToBottom.current = false;
        collapsedGroup.scrollIntoView({ block: "center", behavior: "smooth" });
      }

      useExtremeStore.setState({
        stepReveal: { workspaceId: workspaceAt, taskId, stepIndex },
      });

      let tries = 0;
      const tick = () => {
        if (!alive()) return;
        const node = pick();
        if (node) {
          reveal(node);
          window.setTimeout(() => {
            if (alive()) useExtremeStore.setState({ stepReveal: null });
          }, 300);
          return;
        }
        tries += 1;
        if (tries > 20) {
          useExtremeStore.setState({ stepReveal: null });
          setNotice(t("对话中未找到该步骤记录"));
          return;
        }
        window.setTimeout(tick, 30);
      };
      window.setTimeout(tick, 30);
    },
    [scrollRef, setNotice, stickToBottom, t],
  );
  const locateApproval = useCallback((entry: ApprovalEntry) => {
    const { taskId, stepIndex, callId } = entry.approval;
    locateChatStep(taskId, `agent-${stepIndex}`, callId);
  }, [locateChatStep]);

  /**
   * 计划步骤定位：按 `taskId + 步骤 id` 精确命中聊天里的那条命令。
   *
   * 目标可能在收起的命令组里，先展开对应步骤最近的组（`store.stepReveal`），
   * 等节点真正挂载后再滚动；定位期间暂停自动贴底，避免流式输出把视图拉走。
   */
  const locateStep = useCallback(
    (stepId: string) => {
      const taskId = planTaskIdRef.current ?? "";
      const workspaceAt = useExtremeStore.getState().workspaceId ?? "";
      if (!taskId) {
        setNotice(t("此步骤暂无执行记录"));
        return;
      }
      // 只在**这条计划的这一轮执行**里找：同名步骤不能跨任务命中。
      const find = () => pickPlanRow(scrollRef.current ?? document, taskId, stepId);
      const reveal = (node: HTMLElement) => {
        stickToBottom.current = false;
        node.scrollIntoView({ block: "center", behavior: "smooth" });
        node.classList.add("extreme-core-locate-flash");
        // 高亮结束只清高亮，**不把自动贴底打开** —— 否则流式输出立刻把
        // 用户从定位处拉回底部。
        window.setTimeout(() => node.classList.remove("extreme-core-locate-flash"), 1500);
      };
      const hit = find();
      if (hit) {
        reveal(hit);
        return;
      }
      // 目标可能在收起的单行步骤组里：先立刻滚到该组并触发展开，挂载后再精确聚焦到子步骤。
      scrollCollapsedPlanGroup(scrollRef.current ?? document, taskId, stepId);
      useExtremeStore.setState({ stepReveal: { workspaceId: workspaceAt, taskId, planStepId: stepId } });
      let tries = 0;
      const tick = () => {
        const node = find();
        if (node) {
          reveal(node);
          window.setTimeout(() => useExtremeStore.setState({ stepReveal: null }), 300);
          return;
        }
        tries += 1;
        if (tries > 20) {
          useExtremeStore.setState({ stepReveal: null });
          setNotice(t("此步骤暂无执行记录"));
          return;
        }
        window.setTimeout(tick, 30);
      };
      window.setTimeout(tick, 30);
    },
    [scrollCollapsedPlanGroup, scrollRef, setNotice, stickToBottom, t],
  );

  /*
   * 内容变了 → 跟着滚（用户翻过历史就不动）。
   *
   * 步骤、执行活动、确认条长高不改变消息条数或最后一条的文本长度，那一类由
   * `useChatScroll` 里的 ResizeObserver 兜住 —— 内容容器与滚动容器自身都盯。
   */
  useEffect(() => {
    if (!active) return undefined;
    followBottom();
    return undefined;
  }, [active, lastTextLength, messages.length, plan?.length, followBottom]);




  /**
   * 这次「重试」该重跑哪一条。
   *
   * 优先用错误条绑定的那条消息（`retryMessage`）；没有就找当前会话里最新的
   * 失败 / 已取消任务，按它的发起消息重放 —— 重试的是"上次那件事"，不是
   * 「重试」这两个字。
   */
  const resolveRetrySource = (): { message: ExtremeMessage; card?: TaskCardModel } | null => {
    const state = useExtremeStore.getState();
    /*
     * **只认当前这条对话的任务**。
     *
     * 以前按 `sessionId` 过滤：同一台服务器上另一条对话的失败任务也会被选中，
     * 于是「重试」去重跑了别人的任务（甚至可能是另一条对话里刚拒绝过的写操作）。
     */
    const cards = Object.values(state.tasks).filter((card) =>
      card.workspaceId
        ? card.workspaceId === state.workspaceId
        : // 旧卡片没有归属：只有它的发起消息就在当前对话里才算。
          Boolean(card.originMessageId) &&
          state.messages.some((message) => message.id === card.originMessageId),
    );
    if (retryMessage && state.messages.some((message) => message.id === retryMessage.id)) {
      const card = cards
        .filter((item) => item.originMessageId === retryMessage.id)
        .sort((a, b) => b.updatedAt - a.updatedAt)[0];
      return { message: retryMessage, card };
    }
    const failed = cards
      .filter(
        (card) =>
          (card.status === "failed" || card.status === "cancelled" || card.status === "interrupted") && card.originMessageId,
      )
      .sort((a, b) => b.updatedAt - a.updatedAt)[0];
    const message = failed?.originMessageId
      ? state.messages.find((item) => item.id === failed.originMessageId)
      : undefined;
    return message ? { message, card: failed } : null;
  };

  /**
   * 重试时补一句给模型：上次停在哪、**先核对远端状态**再继续。
   *
   * 上一次可能已经把文件写下去、把服务重启了，只是后面某步失败 —— 直接重放
   * 会把同一件事做两遍。
   */
  const retryNoteFor = (card?: TaskCardModel): string => {
    const failedStep = [...(card?.steps ?? [])].reverse().find((step) => step.state === "failed");
    const where = failedStep?.title ?? card?.result ?? "";
    return t(
      "上一次停在「{{step}}」。如果这一步涉及写文件、改配置或重启服务，先用只读命令核对远端当前状态，确认没有已经生效后再继续；不要盲目重复执行。",
      { step: where },
    );
  };

  /**
   * **用户发送入口**：`Sender` 提交的文本、回车、重试都走这里。
   *
   * 只有它会 push 用户气泡、清空草稿、落会话标题、跑意图路由。工具执行完把
   *
   * **直接用调用方给的文本**，不再「先 setDraft 再延迟读 state」—— 那条路径
   * 里 `ask()` 读到的可能还是上一轮的草稿，会把旧内容发出去。
   */
  /**
   * 模型请求打开面板：**先核对目标真实存在**，再打开。
   *
   * `journal:nginx` 在一台用 Docker 跑 nginx 的机器上会永远空着 —— 与其打开
   * 一个空面板，不如回一句"这台机器上没有 systemd 的 nginx"。
   */
  /**
   * 扫描这台机器上的日志来源，按用户这句话挑一个（歧义时只问一句）。
   *
   * `workspaceAt` / `sessionAt` 由调用方给出（发起这次运行的那条对话与连接），
   * 不用渲染闭包里的值 —— 响应回来时闭包可能已经是另一条对话了。
   */
  const openLogFromIntent = useCallback(
    async (
      text: string,
      workspaceAt: string,
      sessionAt: string,
    ): Promise<{ opened: boolean; question?: string; deferred?: boolean }> => {
      if (!sessionAt) return { opened: false };
      const tracker = scopeTracker.current!;
      const request = tracker.begin(workspaceAt, sessionAt);
      const scan = await opsApi
        .sshExec(sessionAt, discoveryCommand(), 10_000)
        .catch(() => null);
      /*
       * 探测期间可能：切了对话 / 重连换了连接 / 这条对话又发了一次请求。
       *
       * 结果**归发起的对话**：还在前台就直接开；不在前台就记下来，切回去
       * 再开 —— 既不打开另一条对话的右栏，也不把已经查到的结果丢掉。
       */
      if (!tracker.accept(request, { workspaceId: workspaceAt, sessionId: sessionAt })) return { opened: false };
      const candidates = scan ? parseCandidates(scan.stdout) : [];
      const { pick, choices } = pickLogSource(candidates, text);
      const items = pick ? [pick] : choices;
      if (items.length) setLogOptions(all => ({ ...all, [workspaceAt]: { scope: request, choices: items } }));
      return { opened: false };
    },
    [],
  );

  /**
   * 按模型的 `[[panel:…]]` 打开右栏。
   *
   * `workspaceAt` / `sessionAt` 是**发起这次运行的那条对话与连接**：探测期间
   * 用户可能已经切走，结果只允许回到它自己那条对话（否则 A 的日志会弹到
   * B 的脸上）。
   */
  const openPanelFromAction = useCallback(
    async (request: PanelRequest, workspaceAt: string, sessionAt: string): Promise<string> => {
      const tracker = scopeTracker.current!;
      const scope = tracker.begin(workspaceAt, sessionAt);
      const stillMine = () => {
        const now = useExtremeStore.getState();
        return tracker.accept(scope, { workspaceId: now.workspaceId, sessionId: now.sessionId });
      };
      if (request.tab !== "output") {
        const command = panelProbeCommand(request);
        if (command) {
          if (!sessionAt) return t("这条对话没有可用连接，先重新连接服务器。");
          const probe = await opsApi.sshExec(sessionAt, command, 8000).catch(() => null);
          if (!probe || !probeSucceeded(request, probe.stdout)) {
            // 目标不存在是**结果**：写回发起它的那条对话（不在前台也照样告知）。
            return t("这台服务器上没有找到 {{what}}：换个来源再试，或者先让我查一下它怎么跑的。", {
              what: panelTitle(request),
            });
          }
        }
      }
      const panelRequest: PanelRequest = { ...request, sessionId: sessionAt };
      if (!stillMine()) {
        // 已经切走：记在它自己那条对话名下，切回去再打开，不弹到别人脸上。
        pendingPanelRef.current!.set(workspaceAt, { ...panelRequest, scope });
        return "";
      }
      /*
       * 「远程文件」：AI 指了路径，右栏就得**真的展开**到文件标签 ——
       * 只写 workspaceTarget 而不展开，用户看到的还是收起的右栏。
       */
      if (request.tab === "files") {
        if (!request.path || !sessionAt) return "";
        setWorkspaceTarget({ kind: "directory", path: request.path, sessionId: sessionAt });
        openPaneTab("files");
        return "";
      }
      // 「命令输出」不传 taskId：面板按**当前对话最新那次执行**展示。
      openPanel(panelRequest);
      return t("已打开 {{what}}", { what: panelTitle(request) });
    },
    [openPaneTab, openPanel, t],
  );

  /** 从当前 workspace 的设置读一份模型快照（非输入区路径用）。 */
  const selectionFromStore = useCallback((): ModelSelection => {
    const state = useExtremeStore.getState();
    const provider = effectiveProvider(providers, state.chatPrefs.providerId);
    const modelName = provider?.model ?? state.chatPrefs.providerModel ?? "";
    const setting = effectiveModelSetting(
      state,
      modelKey(provider?.id ?? state.chatPrefs.providerId, modelName, provider?.configuredModel),
    );
    return {
      providerId: provider?.id ?? state.chatPrefs.providerId,
      model: modelName,
      effort: setting.effort,
      contextBudget: setting.budget,
    };
  }, [providers]);



  const { decideApprovalById } = useApprovalActions({
    t,
    approvalEntries,
    approvalEntriesRef,
    decideApprovalRef,
    updateApprovalEntry,
    dropApprovals,
    setNotice,
  });

  /** 按钮触发的用户动作：补一条消息，卡片才有"发起它的那句话"可挂。 */
  const pushUserMessageTo = useCallback((workspaceId: string, text: string): ExtremeMessage => {
    const message: ExtremeMessage = { id: `msg-${crypto.randomUUID()}`, role: "user", text };
    if (!workspaceId) return message;
    useExtremeStore.getState().pushMessageTo(workspaceId, message);
    // 只有原对话在前台时才动输入框并恢复贴底跟随新回复。
    if (useExtremeStore.getState().workspaceId === workspaceId) {
      setDraft("");
      stickToBottom.current = true;
      followBottom();
    }
    return message;
  }, [followBottom, stickToBottom]);
  const pushUserMessage = useCallback(
    (text: string): ExtremeMessage =>
      pushUserMessageTo(useExtremeStore.getState().workspaceId ?? "", text),
    [pushUserMessageTo],
  );

  /**
   * 落一版计划。
   *
   * 卡片与聊天里那条消息在**同一处**绑定（显式 `originMessageId`）：不再
   * `reverse().find` 一条"最近还没挂卡"的消息 —— 连发几句或切服务器时，那
   * 正是卡片挂错地方的根源。计划为空也不算失败：卡片停在「等待补充信息」，
   * 下一步是「重新检查」。
   */
  const {
    generatePlan,
    confirmDeployment,
    uploadToServer,
    planUpdate,
  } = useDeployActions({
    t,
    currentScope,
    scopeBlocked,
    scopeIsForeground,
    pauseAction,
    pushMessageTo,
    pushUserMessageTo,
    setNotice,
    setPlan,
    setPlanSession,
    updatePlan,
    patchMessageIn,
    patchWorkspaceContext,
    mergeFileChange,
    setAttachmentsIn,
    setExecutingFor,
    upsertTask,
    upsertReport,
    openPaneTab,
    planTaskIdRef,
    userConfirmedPlansRef,
    stopTasksRef,
    remoteRoot,
    setRemoteRoot,
    sessionId,
    uploading,
    setUploading,
    probing,
    setProbing,
    setCandidates,
  });

  /*
   * 输入区下栏的 MCP 能力：内置技能按服务器探测缓存默认勾选，外部连接
   * 要求已连接 + 绑定当前服务器/工作区；勾选按会话+服务器独立保存。
   */
  const mcpCapabilities = useMcpCapabilities({
    active,
    workspaceId,
    serverId,
    sessionId,
    connected: Boolean(sessionId),
  });
  const mcpSelectionRef = useRef(mcpCapabilities);
  mcpSelectionRef.current = mcpCapabilities;

  /**
   * 清理询问按 **taskId 持久化**：切换对话 / 重启后仍能找到；两个任务各自
   * 一条记录，后完成的任务不会覆盖前一个。
   */
  const cleanupRequests = useCleanupStore((state) => state.requests);
  /**
   * 本次界面里已经问过的任务：失败 / 仍被引用时**不再弹同一个框**，但
   * 请求留在 store 与「附件」面板里，可以重试。用户点「保留」才真正删掉。
   */
  const [askedCleanup, setAskedCleanup] = useState<string[]>([]);
  const cleanupOffer =
    cleanupRequests
      .filter(
        (item) =>
          item.workspaceId === workspaceId &&
          item.items.length > 0 &&
          !askedCleanup.includes(item.taskId),
      )
      .sort((a, b) => a.createdAt - b.createdAt)[0] ?? null;
  const { ask, cancelAsk, settleStoppedLocally } = useAsk({
    offerAttachmentCleanup: (scope, items) => {
      if (!scope.taskId) return;
      const entries = cleanupItemsOf(scope.workspaceId, items);
      if (entries.length === 0) return;
      useCleanupStore.getState().offer({
        taskId: scope.taskId,
        workspaceId: scope.workspaceId,
        serverId: scope.serverId,
        createdAt: Date.now(),
        items: entries,
      });
    },
    t,
    i18n,
    active,
    asking,
    executing,
    draft,
    approval,
    currentApprovals,
    sendWhileRunning,
    messages,
    tasks,
    queuedSends,
    connections,
    runEpoch,
    composerAttachments,
    chatPrefs,
    plan,
    planSession,
    candidates,
    remoteRoot,
    preflight,
    permission,
    envChecks,
    getMcpSelection: (target) =>
      mcpSelectionRef.current.ensureSelection(target.workspaceId, target.serverId),
    attachments,
    focusId,
    selectedAttachmentIds,
    providers,
    server,
    serverId,
    sessionId,
    staleTask,
    setDraft,
    getDraftVersion,
    restoreDraftIfUntouched,
    onForegroundEnqueue: (enqueuedWorkspaceId) => {
      if (useExtremeStore.getState().workspaceId === enqueuedWorkspaceId) {
        setForegroundEnqueueNonce((value) => value + 1);
      }
    },
    setNotice,
    setAskError,
    setRetryMessage,
    setAsking,
    setFocusId,
    setSelectedAttachmentIds,
    clearSelectedAttachmentsFor,
    clearPicked,
    setModel,
    setTaskUsage,
    upsertTask,
    setStaleTask,
    setRunEpoch,
    setStoppingIds,
    setStopOverdueId,
    pushMessage,
    pushUserMessage,
    pushMessageTo,
    patchMessage,
    patchMessageIn,
    removeMessageIn,
    dropClosedApprovals,
    queueSend,
    dropSend,
    failSend,
    saveAgentTask,
    applyTerminalSnapshot,
    selectionFromStore,
    resolveRetrySource,
    resumeTask: (task) => resumeTask(task),
    retryNoteFor,
    openLogFromIntent,
    openPanelFromAction,
    taskSelectionsRef,
    taskIdRef,
    inFlightRef,
    stagingWorkspacesRef,
    onAttachmentSendState: updateAttachmentSendState,
    askSeqRef,
    planTaskIdRef,
    runMetaRef,
    streamingReplies,
    streamFilters,
    textBuffers,
    openPendingReply,
    acknowledgePendingReply,
    agentStepsRef,
    agentCwdRef,
    scopeWorld,
    stickToBottom,
    getActiveTaskId: () => activeTask?.id ?? null,
    getStopping: () => stopping,
  });

  /**
   * 强制结束：用户明确选择不再等后端确认。
   *
   * 只停止跟踪，撤回不了已经发到服务器上的命令 —— 提示必须把这一点说清。
   */
  const forceStop = async () => {
    const taskId = stopOverdueId ?? staleTask ?? taskIdRef.current ?? activeTask?.id;
    if (!taskId) return;
    setNotice(null);
    try {
      const snapshot = await opsApi.aiAgentAbandon(taskId);
      if (snapshot) applyTerminalSnapshot(snapshot, false);
      else settleStoppedLocally(taskId, t("后端已经没有这条运行。"));
      setNotice(
        t("已强制结束这次运行：后端不再跟踪它。已经发到服务器上的命令可能仍在执行，请先核对。"),
      );
    } catch (cause) {
      setNotice(toAppError(cause).message);
    }
  };




  /**
   * 「状态待核对」时重新问一次后端。
   *
   * 事件流可能丢包、快照也可能超时；这里按 taskId 直查，把卡片/气泡补回来。
   * 查不到明确告诉用户"没有这次运行的记录"，不臆测结果。
   */
  const recheckTask = useCallback(
    async (taskId: string) => {
      const taskWorkspace = useExtremeStore.getState().tasks[taskId]?.workspaceId;
      try {
        const snapshot = await opsApi.aiAgentSnapshot(taskId);
        if (!snapshot) {
          if (useExtremeStore.getState().workspaceId === taskWorkspace) {
            setNotice(t("后端没有这次运行的记录：它可能已经结束并被清理。"));
          }
          return;
        }
        const state = useExtremeStore.getState();
        const existing = state.tasks[taskId];
        if (state.workspaceId !== taskWorkspace || snapshot.taskId !== taskId ||
            !existing || (existing.status !== "running" && existing.status !== "confirming")) return;
        if (!applyTerminalSnapshot(snapshot)) restoreLiveRun(snapshot);
      } catch (cause) {
        if (useExtremeStore.getState().workspaceId === taskWorkspace) {
          setNotice(toAppError(cause).message);
        }
      }
    },
    [applyTerminalSnapshot, restoreLiveRun, setNotice, t],
  );

  /**
   * 为历史任务的「继续执行 / 加需求」定位目标对话与真实 SSH 连接：
   * - 原对话仍在 → 优先切回原对话（若未连接则自动重连原服务器，绝不串到其他服务器）；
   * - 原对话已删 → 在原任务归属的服务器上新建一条对话并建连。
   */
  const prepareTaskConversation = useCallback(
    async (
      task: TaskCardModel,
    ): Promise<{
      workspaceId: string;
      sessionId: string;
      serverId: string | null;
      reusedWorkspace: boolean;
    } | null> => {
      const store = useExtremeStore.getState();
      const existingWs = task.workspaceId
        ? store.workspaces.find((ws) => ws.id === task.workspaceId)
        : undefined;
      const domainServers = useDomainStore.getState().servers;
      let targetServerId = task.serverId ?? existingWs?.serverId ?? null;
      if (!targetServerId && task.server) {
        const matches = domainServers.filter((srv) => srv.name === task.server);
        if (matches.length === 1) targetServerId = matches[0].id;
      }

      if (existingWs) {
        if (store.workspaceId !== existingWs.id) {
          openWorkspace(existingWs.id);
        }
        let after = useExtremeStore.getState();
        const serverMismatch = Boolean(
          targetServerId && after.serverId && after.serverId !== targetServerId,
        );
        const connected = !serverMismatch && after.sessionId &&
          await opsApi.sshStatus(after.sessionId).catch(() => false);
        if (useExtremeStore.getState().workspaceId !== existingWs.id) return null;
        if (!connected) {
          const resolveId = targetServerId ?? after.serverId;
          const targetServer = resolveId
            ? domainServers.find((srv) => srv.id === resolveId)
            : undefined;
          if (!targetServer) {
            setNotice(
              t("这台服务器已经不在服务器列表里：无法自动重连，请从服务器列表重新进入。"),
            );
            return null;
          }
          const ok = await enterExtremeForServer(targetServer, {
            workspaceId: existingWs.id,
            onChallenge: () => {
              setNotice(t("请先确认 {{name}} 的主机指纹以完成连接。", { name: targetServer.name }));
            },
            onError: (message) => setNotice(message),
          });
          if (!ok) return null;
          after = useExtremeStore.getState();
        }
        if (!after.sessionId || after.workspaceId !== existingWs.id) {
          setNotice(t("服务器未连接：重新连接后才能恢复任务。"));
          return null;
        }
        if (targetServerId && after.serverId && after.serverId !== targetServerId) {
          setNotice(t("当前连接与该任务所属服务器不一致，已取消执行。"));
          return null;
        }
        return {
          workspaceId: after.workspaceId,
          sessionId: after.sessionId,
          serverId: after.serverId ?? targetServerId,
          reusedWorkspace: true,
        };
      }

      if (!targetServerId) {
        setNotice(t("这条历史任务缺少服务器归属信息，无法自动新建对话。"));
        return null;
      }
      const targetServer = domainServers.find((srv) => srv.id === targetServerId);
      if (targetServer) {
        const ok = await enterExtremeForServer(targetServer, {
          newWorkspace: true,
          onChallenge: () => {
            setNotice(t("请先确认 {{name}} 的主机指纹以完成连接。", { name: targetServer.name }));
          },
          onError: (message) => setNotice(message),
        });
        if (!ok) return null;
      } else {
        const existingConn = store.connections[targetServerId];
        if (!existingConn?.sessionId) {
          setNotice(
            t("这台服务器已经不在服务器列表里：无法自动重连，请从服务器列表重新进入。"),
          );
          return null;
        }
        store.enter(
          targetServerId,
          task.server || targetServerId,
          existingConn.sessionId,
          existingConn.host,
          { keepRail: true },
        );
        useExtremeStore.getState().addWorkspace([]);
      }
      const ready = useExtremeStore.getState();
      if (!ready.workspaceId || !ready.sessionId || ready.serverId !== targetServerId) {
        setNotice(t("服务器未连接：重新连接后才能恢复任务。"));
        return null;
      }
      return {
        workspaceId: ready.workspaceId,
        sessionId: ready.sessionId,
        serverId: ready.serverId ?? targetServerId,
        reusedWorkspace: false,
      };
    },
    [openWorkspace, setNotice, t],
  );

  /**
   * 从检查点恢复一条被中断 / 手动中止 / 失败的任务（可附带补充需求）。
   *
   * 后端会先让模型只读核对已完成的步骤，再从第一条未完成处继续；这里先确保
   * 回到原对话（或原对话已删时在原服务器新开对话）并校验目标服务器连接，
   * 再用对应会话与模型设置重新启动。
   */
  const automations = useAutomations();
  const { capture: captureGitGrant, form: gitGrantForm } = useGitGrantRequest(workspaceId, serverId);
  const resumeInProgress = useRef(new Set<string>());
  const runResume = useCallback(
    async (task: TaskCardModel, extraInstruction?: string) => {
      const target = await prepareTaskConversation(task);
      if (!target) return;
      const workspaceAtRequest = target.workspaceId;
      const current = useExtremeStore.getState();
      if (current.workspaceId !== workspaceAtRequest || current.sessionId !== target.sessionId) return;
      if (inFlightRef.current.has(workspaceAtRequest) || Object.values(current.tasks).some((card) =>
        card.workspaceId === workspaceAtRequest && (card.status === "running" || card.status === "confirming"))) {
        setNotice(t("任务仍在执行：等它结束或点「停止」后再恢复。"));
        return;
      }
      const original = current.tasks[task.id] ?? task;
      if (!canResumeFromCheckpoint(original) || (original.serverId && original.serverId !== target.serverId)) return;
      const trimmedExtra = extraInstruction?.trim() || "";
      // A persisted "interrupted" checkpoint can still have a live Rust handle.
      // Check before appending messages, changing the stream target or rerunning tools.
      const readRun = async () => {
        const snapshot = await opsApi.aiAgentSnapshot(task.id).catch(() => null);
        const state = useExtremeStore.getState();
        if (state.workspaceId !== workspaceAtRequest || state.sessionId !== target.sessionId ||
            state.serverId !== target.serverId || (snapshot && snapshot.taskId !== task.id)) return "changed";
        return snapshot;
      };
      const live = await readRun();
      if (live === "changed") return;
      const checked = useExtremeStore.getState();
      if (inFlightRef.current.has(workspaceAtRequest) || checked.tasks[task.id] !== current.tasks[task.id]) return;
      if (live && (live.status === "running" || live.status === "waiting")) {
        if (!restoreLiveRun(live)) {
          setNotice(t("任务仍在执行：等它结束或点「停止」后再恢复。"));
        } else if (trimmedExtra) {
          setNotice(t("已接回正在运行的任务，补充内容尚未发送。"));
        }
        return;
      }
      if (live?.status === "success") {
        applyTerminalSnapshot(live);
        return;
      }
      if (useExtremeStore.getState().workspaceId === workspaceAtRequest &&
          captureGitGrant([task.goal, trimmedExtra].filter(Boolean).join("\n"), task.originMessageId)) return;
      if (useExtremeStore.getState().workspaceId === workspaceAtRequest &&
          automations.capture([task.goal, trimmedExtra].filter(Boolean).join("\n"), [], () => {}, { replay: true })) return;
      const extraMessageId = trimmedExtra ? `msg-${crypto.randomUUID()}` : undefined;
      if (extraMessageId) {
        pushMessageTo(workspaceAtRequest, {
          id: extraMessageId,
          role: "user",
          text: trimmedExtra,
        });
      }
      setAskError(null);
      setRetryMessage(null);
      setAsking(true);
      taskIdRef.current = task.id;
      inFlightRef.current.add(workspaceAtRequest);
      let replyId: string | undefined;
      let accepted = false;
      try {
        // 这条任务启动时锁过设置就沿用；没有则用当前 workspace 的设置。
        const selection = taskSelectionsRef.current.get(task.id) ?? selectionFromStore();
        taskSelectionsRef.current.set(task.id, selection);
        const activeProvider = providers.find((p) => p.id === selection.providerId && p.model === selection.model);
        const resumeBudget =
          selection.contextBudget &&
          (activeProvider?.budgets ?? []).includes(selection.contextBudget)
            ? selection.contextBudget
            : null;
        /*
         * 恢复已建立的计划及旧任务的计划门控；思考强度仍沿用任务自己的设置。
         */
        const taskMessages = current.messages;
        const knownPlan = planForTask(taskMessages, task.id);
        const planRequired =
          Boolean(knownPlan) ||
          taskMessages.some((message) => message.taskId === task.id && message.planRequired);
        // 续跑按这条任务自己的对话 / 服务器读取勾选，不读当前前台菜单。
        const mcpState = await mcpSelectionRef.current.ensureSelection(
          workspaceAtRequest,
          target.serverId,
        );
        if (mcpState.status !== "ready") {
          throw new Error(
            mcpState.status === "loading"
              ? t("MCP 连接列表还在加载，请稍后再恢复任务。")
              : t("MCP 连接读取失败：{{error}}", { error: mcpState.message }),
          );
        }
        const ready = useExtremeStore.getState();
        if (ready.workspaceId !== workspaceAtRequest || ready.sessionId !== target.sessionId ||
            ready.serverId !== target.serverId) return;
        // Resume reuses the task ID. Bind a fresh reply and reopen only the in-memory
        // task before IPC so early events cannot hit the previous terminal reply.
        upsertTask({
          ...original, workspaceId: workspaceAtRequest, serverId: target.serverId,
          sessionId: target.sessionId, status: "running", runtimePhase: "model_requesting",
          outcome: null, result: "", updatedAt: Date.now(),
        });
        replyId = openPendingReply(task.id, workspaceAtRequest, "activate");
        const finished = waitForAgentRun(task.id, {
          since: Date.now(),
          onSnapshot: (snap) => {
            if (snap.context) setTaskUsage(snap.taskId, snap.context);
          },
        });
        const initial = await opsApi.aiAgentResume({
          taskId: task.id,
          // 重连后的会话：记录里的那个 session 只用于关联。
          sessionId: target.sessionId,
          // 继续执行时的新变更仍挂回目标对话 / 服务器。
          serverId: target.serverId,
          workspaceId: workspaceAtRequest,
          // 恢复也按当前界面语言：提示词不会因为"接着上次跑"就退回中文。
          locale: i18n.resolvedLanguage ?? i18n.language,
          replyLanguage:
            useExtremeSettingsStore.getState().replyLanguage === "auto"
              ? null
              : (useExtremeSettingsStore.getState().replyLanguage as "zh" | "en"),
          providerId: selection.providerId,
          model: selection.providerId && selection.model || null,
          childProviderId: useExtremeSettingsStore.getState().childProviderId || null,
          childModel: useExtremeSettingsStore.getState().childModel || null,
          reasoningEffort: effortParam(selection.effort, activeProvider?.efforts ?? []),
          planRequired,
          plan: knownPlan,
          contextBudget: resumeBudget,
          permissionMode: permission,
          allowSudo:
            permission !== "readonly" &&
            useExtremePermissionsStore.getState().allowSudo,
          ...(() => {
            const { backup, protectedPaths } = useExtremePermissionsStore.getState();
            const { maxRounds, commandTimeoutSeconds, approvalTimeoutSeconds } =
              useExtremeSettingsStore.getState();
            return {
              backupBeforeWrite: backup.beforeWrite,
              backupBeforeDelete: backup.beforeDelete,
              backupRetentionDays: backup.retentionDays,
              protectedPaths,
              maxRounds,
              commandTimeoutSeconds,
              approvalTimeoutSeconds,
            };
          })(),
          enabledMcpTools: mcpState.tools,
          enabledBuiltins: mcpState.builtins,
          extraInstruction: trimmedExtra || null,
        });
        accepted = true;
        for (const previous of taskMessages) {
          if (previous.taskId === task.id && previous.interrupted === "failed") {
            patchMessageIn(workspaceAtRequest, previous.id, { interrupted: null, interruptReason: null });
          }
        }
        // Reopened history may have no in-memory steps. Preserve events received
        // during IPC while restoring the backend's normalized checkpoint.
        if (initial.steps?.length) {
          const byIndex = new Map(initial.steps.map((step) => [step.index, step]));
          for (const step of agentStepsRef.current.get(task.id) ?? []) {
            if (!byIndex.has(step.index)) byIndex.set(step.index, step);
          }
          agentStepsRef.current.set(task.id, [...byIndex.values()].sort((a, b) => a.index - b.index));
        }
        const snapshot = ["success", "failed", "cancelled"].includes(initial.status) ? initial : await finished;
        if (!snapshot) {
          // 事件丢了不代表任务失败：标成待核对，不假装完成。
          setStaleTask(task.id);
          return;
        }
        applyTerminalSnapshot(snapshot, true);
        if (snapshot.context) setTaskUsage(task.id, snapshot.context);
      } catch (cause) {
        if (replyId && !accepted) {
          // The run may have started elsewhere between our check and agent_resume.
          const concurrent = await readRun();
          removeMessageIn(workspaceAtRequest, replyId);
          if (concurrent && concurrent !== "changed" && restoreLiveRun(concurrent)) {
            if (extraMessageId) {
              removeMessageIn(workspaceAtRequest, extraMessageId);
              setNotice(t("已接回正在运行的任务，补充内容尚未发送。"));
            }
            return;
          }
          upsertTask(original);
        }
        setNotice(modelErrorLabel(toAppError(cause).message, t));
      } finally {
        if (replyId) {
          streamingReplies.current.delete(task.id);
          streamFilters.current.delete(task.id);
          textBuffers.current.delete(task.id);
          forgetAgentWait(task.id);
        }
        inFlightRef.current.delete(workspaceAtRequest);
        setRunEpoch((value) => value + 1);
        const latest = useExtremeStore.getState();
        const status = latest.tasks[task.id]?.status;
        if (taskIdRef.current === task.id && status !== "running" && status !== "confirming") {
          if (latest.workspaceId === workspaceAtRequest) setAsking(false);
          taskIdRef.current = null;
        }
      }
    },
    [
      openPendingReply, patchMessageIn, removeMessageIn, upsertTask, applyTerminalSnapshot, restoreLiveRun,
      streamingReplies, streamFilters, textBuffers,
      permission,
      prepareTaskConversation,
      automations,
      captureGitGrant,
      providers,
      pushMessageTo,
      setNotice,
      setStaleTask,
      setTaskUsage,
      t,
    ],
  );



  const resumeTask = useCallback(async (task: TaskCardModel, extraInstruction?: string) => {
    if (resumeInProgress.current.has(task.id)) return;
    resumeInProgress.current.add(task.id);
    try {
      await runResume(task, extraInstruction);
    } catch (cause) {
      setNotice(modelErrorLabel(toAppError(cause).message, t));
    } finally {
      resumeInProgress.current.delete(task.id);
    }
  }, [runResume, setNotice, t]);

  const doneCount = plan?.filter((step) => step.state === "success").length ?? 0;
  const failedStep = plan?.find((step) => step.state === "failed") ?? null;
  const currentStep =
    plan?.find((step) => step.state === "running") ?? failedStep ?? plan?.find((step) => step.state !== "success");
  const welcome = messages.length === 0 && !plan?.length;
  /*
   * 右栏开合**只由 store 按任务恢复**（`paneView` / `paneViewByWorkspace`）。
   *
   * 这里不能再按 `welcome` 兜底收起：空白任务切走再切回时 welcome 仍是
   * true，那样会把用户手动展开的右栏折回去，也会覆盖"新任务默认打开"的设置。
   */

  /**
   * 聊天里只显示**这一台**的任务卡。
   *
   * 切服务器时对话按会话分桶，任务卡却在全局 store 里：不过滤的话，上一台的
   * 「待确认」会作为孤儿卡出现在这一台的对话末尾。
   */
  /*
   * 卡片归属只看"这条对话里有没有引用它"。
   *
   * 不再按 `sessionId` 过滤：同一条对话重连后 sessionId 会变，旧卡片就再也
   * 找不到了；而 `taskId` 是稳定主键。
   */
  const sessionTasks = useMemo(() => {
    if (database?.turn) {
      const card = database.turn.taskCard(database.name ?? "");
      return { [card.id]: card };
    }
    const taskIds = new Set(messages.map((message) => message.taskId));
    return Object.fromEntries(
      Object.entries(tasks).filter(([id]) => taskIds.has(id)),
    );
  }, [messages, tasks, database, databaseRevision]);

  const { planCard, activeTaskId, activeTask } = useMemo(
    () => turnPresentation(messages, sessionTasks), [messages, sessionTasks],
  );
  const workspaceRunning = useMemo(() => Boolean(workspaceTask(tasks, workspaceId)), [tasks, workspaceId]);
  const chatAsking = databaseOpen ? Boolean(database?.chatting && !database.proposal) :
    asking || turnInProgress(activeTask);
  const chatRunning = databaseOpen ? Boolean(database?.busy) : asking || executing || workspaceRunning;
  const decisionPending = databaseOpen ? Boolean(database?.proposal) :
    needsDecision(activeTask, messages, currentApprovals.length > 0);
  const outputSelectionNonceRef = useRef(0);
  const [outputSelection, setOutputSelection] = useState<CommandOutputTarget | null>(null);
  useEffect(() => {
    setOutputSelection((prev) => (prev && prev.workspaceId !== workspaceId ? null : prev));
  }, [workspaceId]);
  const outputTask = outputSelection?.workspaceId === workspaceId
    ? sessionTasks[outputSelection.taskId] ??
      (tasks[outputSelection.taskId]?.workspaceId === workspaceId
        ? tasks[outputSelection.taskId]
        : undefined) ??
      activeTask
    : activeTask;

  useTaskLocate({
    active,
    workspaceId,
    messages,
    historyFocus,
    setHistoryFocus,
    focusTaskId,
    focusTaskRequest,
    clearFocusTask,
    scrollRef,
    stickToBottom,
    windowControllerRef,
    outputSelectionNonceRef,
    setOutputSelection,
    openPaneTab,
    setNotice,
    t,
  });
  /** 发起这条任务的那条用户消息（附件数等"材料"从它读，重开后也在）。 */
  const activeTaskMessage = activeTaskId
    ? messages.find((message) => message.taskId === activeTaskId)
    : undefined;
  const activeTaskAttachmentNames = (activeTaskMessage?.attachmentIds ?? [])
    .map((id) => attachments.find((item) => item.id === id)?.name)
    .filter((name): name is string => Boolean(name));

  /**
   * 底栏显示的用量：按**消息里的 taskId** 取，不强依赖任务卡还在内存里。
   * 重开应用后卡片没了，但历史消息与用量还在 —— 依然能显示最终值。
   */
  const contextUsage = activeTaskId ? taskUsage[activeTaskId] : undefined;

  /** 两阶段停止的中间态：点了停止、后端还没确认。 */
  const stopping = Boolean(activeTask && stoppingIds.has(activeTask.id));

  /**
   * 停止等待期在等什么：当前命令要跑完才停（最长 10 分钟），只说
   * "正在停止"用户会以为卡死了。从任务卡现有的步骤推导，不新增状态字段。
   */
  const stoppingDetail =
    stopping && activeTask
      ? (() => {
          const running = [...activeTask.steps]
            .reverse()
            .find((step) => step.state === "running");
          return running
            ? t("等待当前命令结束：{{title}}", {
                title: running.title || running.command || t("执行命令"),
              })
            : t("等待模型连接断开…");
        })()
      : null;

  /**
   * 一次运行在界面上的**唯一状态**（分析 / 执行 / 等待 / 停止中 / 待核对 / 终态）。
   *
   * 输入框、过程区、停止按钮都从它派生，避免三处各自猜。
   */
  const runState = deriveRunState({
    task: activeTask,
    thinking: chatAsking && !activeTask,
    stopping,
    stale: Boolean(staleTask),
  });

  /*
   * ── 唯一的「停止」入口 ──────────────────────────────────────────────
   *
   * 聊天区里只有 Prompt Bar 右下角那一个停止键，它停的是"现在在跑的那件事"：
   * Agent 循环 / 状态待核对的那次运行 / 部署计划执行。状态行只负责说明进度，
   * 不再各自摆一个按钮 —— 之前三处各有一个「停止」，哪个是权威全靠用户猜。
   */
  const canStop =
    executing ||
    planStopping ||
    runState === "analyzing" ||
    runState === "running" ||
    runState === "waiting" ||
    runState === "stopping" ||
    runState === "stale";
  /**
   * 已发出停止、还在等确认。
   *
   * 按钮仍可点：停止请求是幂等的，再点一次能重新问后端；禁用只会让用户觉得
   * "点了没反应"，也正是僵尸任务看起来停不下来的原因之一。
   */
  const stopPending = stopping || planStopping;
  /**
   * 点「停止」：按"现在在跑什么"分派。
   *
   * 部署计划是本地循环（`stopRef` 让它在下一步之前停下），Agent 循环在 Rust
   * 侧、必须通知后端；两条路都在**后端/循环确认之后**才改界面状态。
   */
  const stopRun = () => {
    if (executing) {
      if (planStopping) return;
      const currentPlanTask =
        planTaskIdRef.current ?? useExtremeStore.getState().planTaskId;
      if (currentPlanTask) stopTasksRef.current.add(currentPlanTask);
      setPlanStopping(true);
      setNotice(t("正在停止。当前步骤结束后不会运行后续步骤。"));
      return;
    }
    // 已经在等停止：再发一次（幂等），让用户看到"有反应"。
    void cancelAsk();
  };
  /**
   * 状态行那一句（空 = 没有在跑，不占高度）。
   *
   * 部署计划与 Agent 是两条独立的执行线：计划在跑时先说计划，否则按 Agent
   * 的真实状态说。都只说"在做什么"，可不可以停止由上面那一个键决定。
   */
  const statusLine = (() => {
    if (executing) {
      if (planStopping) return t("正在停止…当前步骤结束后不会再继续。");
      const total = plan?.length ?? 0;
      return total > 0
        ? t("正在执行部署计划：已完成 {{n}}/{{total}} 步", { n: doneCount, total })
        : t("正在执行部署计划…");
    }
    // 停止等待期把"在等什么"一起说清：只说"正在停止"会被当成卡死。
    if (stopping) return stoppingDetail ? `${t("正在停止…")} ${stoppingDetail}` : t("正在停止…");
    if (runState === "idle") return "";
    /*
     * 正常完成不再占一行状态：`已完成 · 已完成 3 步` 与任务卡、正文重复，
     * 还一直挂在对话上方。失败 / 停止 / 中断仍然要说（那是用户需要知道的）。
     */
    if (runState === "done") return "";
    /*
     * 带上这一句"在做什么"：重进接回来的卡片标题往往只是"服务器 · 自动化"，
     * 只显示"执行中"等于告诉用户有任务、却不知道是什么任务。
     *
     * **运行中用当前步骤 / 目标**，不再拼任务卡上的 `result`：那里的值是
     * 「正在执行：uname -a」，拼出来就成了"执行中 · 正在执行：uname -a"。
     * 终态才用 `result`，并且已经在说明同一件事时不重复。
     */
    const label = runStateLabel(runState, t);
    const detail = (() => {
      if (!activeTask) return "";
      if (runState === "running" || runState === "waiting" || runState === "analyzing") {
        const children = activeTask.steps.filter((s) => s.sourceTool === "child_agent" && s.state === "running");
        if (children.length > 1 && runState === "running") {
          return t("{{n}} 个子任务执行中", { n: children.length });
        }
        const current = [...activeTask.steps]
          .reverse()
          .find((step) => step.state === "running" || step.state === "waiting");
        return current?.title?.trim() || activeTask.goal.trim();
      }
      const result = activeTask.result?.trim() ?? "";
      return result.startsWith(label) ? "" : result;
    })();
    return detail ? `${label} · ${detail}` : label;
  })();

  /**
   * 这次的**运行记录**：计划页的数据源。
   *
   * 简单查询（没有步骤、没有写操作）只有一行状态；复杂任务才展开步骤。
   * 状态与证据全部来自执行器，模型的说法不进这里。
   */
  const runRecord = useMemo<RunRecord | null>(() => {
    if (!activeTask) return null;
    const steps = stepsFromExecution(
      (activeTask.steps ?? []) as unknown as Parameters<typeof stepsFromExecution>[0],
    );
    const goal =
      activeTask.goal ||
      [...messages].reverse().find((message) => message.role === "user")?.text ||
      "";
    const status: RunStatus =
      runState === "waiting"
        ? "waiting"
        : runState === "done"
          ? "done"
          : runState === "failed"
            ? "failed"
            : runState === "cancelled"
              ? "cancelled"
              : runState === "stale"
                ? "stale"
                : "running";
    /*
     * 本次实际用的上下文 / 输出 / 模型：只认发起时的快照；快照不属于这条
     * 任务（比如是从历史里点开的旧卡）就不显示，避免张冠李戴。
     */
    const snapshot = runMetaRef.current?.taskId === activeTask.id ? runMetaRef.current : null;
    const meta = snapshot
      ? [
          {
            session: t("当前会话"),
            only: t("仅本条"),
            picked: t("自选"),
          }[snapshot.context] ?? snapshot.context,
          {
            auto: t("自动"),
            brief: t("简洁结论"),
            detailed: t("详细说明"),
            structured: t("结构化结果"),
          }[snapshot.output] ?? snapshot.output,
          providers.find((provider) => provider.id === snapshot.providerId)?.name ??
            t("默认模型"),
        ].join(" · ")
      : null;
    const base = {
      taskId: activeTask.id,
      goal,
      status,
      complexity: shouldPlan({ goal, steps, approvals: approval ? 1 : 0 })
        ? ("plan" as const)
        : ("simple" as const),
      steps,
      meta,
      updatedAt: activeTask.updatedAt,
    };
    return { ...base, headline: headlineFor(base) };
  }, [activeTask, messages, runState, approval, providers, t]);

  /**
   * 左栏：**所有服务器**的对话（默认），按最近活跃排序。
   *
   * 真正的"按服务器筛选"在 `TaskSidebar` 内部做：它需要每台的展示名与地址，
   * 这里把 `server`/`host` 一起带过去。
   */
  const workspaceEntries = useMemo(
    () =>
      [...workspaces].sort(
        (a, b) => (b.updatedAt || 0) - (a.updatedAt || 0) || a.id.localeCompare(b.id),
      ),
    [workspaces],
  );

  /** 优先展示仍有后续动作的状态，普通任务失败沿用未读生命周期。 */
  const attentionById = useMemo(() => {
    const out: Record<string, WorkspaceAttention> = {};
    for (const entry of Object.values(approvalEntries)) {
      if (entry.closed) continue;
      const owner =
        entry.approval.workspaceId ?? tasks[entry.approval.taskId]?.workspaceId ??
        workspaces.find((item) =>
          item.messages.some((message) => message.taskId === entry.approval.taskId) || approvalMessage(item.messages, entry),
        )?.id;
      if (owner) out[owner] = "waiting";
    }
    const latestTask = new Map<string, TaskCardModel>();
    for (const task of Object.values(tasks)) {
      if (!task.workspaceId) continue;
      const previous = latestTask.get(task.workspaceId);
      if (!previous || previous.updatedAt < task.updatedAt) latestTask.set(task.workspaceId, task);
      if ((task.status === "confirming" || task.status === "waiting") && !out[task.workspaceId]) {
        const taskMessages = task.workspaceId === workspaceId
          ? messages : workspaces.find((entry) => entry.id === task.workspaceId)?.messages ?? [];
        out[task.workspaceId] = pendingQuestion(taskMessages, task.id) ? "question" : "waiting";
      }
    }
    const queueOwners = new Set(queuedSends.map((item) => item.workspaceId));
    const queueErrors = new Set(queuedSends.filter((item) => item.error).map((item) => item.workspaceId));
    for (const entry of workspaces) {
      const { id } = entry;
      if (out[id]) continue;
      const upload = attachmentSendStates[id];
      const recent = latestTask.get(id);
      const disconnected = entry.serverId && !connections[entry.serverId]?.sessionId;
      if (upload?.phase === "failed" && upload.attachmentId) out[id] = "upload_failed";
      else if (disconnected && (queueOwners.has(id) || upload?.phase === "failed" ||
        (recent && ["running", "inspecting", "verifying", "interrupted"].includes(recent.status)))) out[id] = "disconnected";
      else if (queueErrors.has(id) || upload?.phase === "failed") out[id] = "send_failed";
      else if (recent?.status === "failed" && unread[id]) out[id] = "failed";
    }
    for (const [id, phase] of Object.entries(databaseActivity)) {
      if (phase === "waiting") out[id] = "waiting";
    }
    return out;
  }, [databaseActivity, approvalEntries, attachmentSendStates, connections, messages, queuedSends, tasks, unread, workspaceId, workspaces]);
  const unreadIds = useMemo(() => new Set(Object.keys(unread)), [unread]);
  const [attentionRequest, setAttentionRequest] = useState<{ id: string; kind: WorkspaceAttention } | null>(null);
  useEffect(() => {
    if (mainView || !attentionRequest || attentionRequest.id !== workspaceId) return;
    const { id, kind } = attentionRequest;
    const current = useExtremeStore.getState();
    const pendingApproval = kind === "waiting" ? currentApprovals[0] : undefined;
    if (pendingApproval && inlineApprovalKeys.has(approvalKeyOf(pendingApproval.approval.taskId, pendingApproval.approval.callId))) {
      locateApproval(pendingApproval);
      setAttentionRequest(null);
      return;
    }
    const question = kind === "question" ? pendingQuestion(current.messages) : null;
    const queueItem = kind === "send_failed" ? current.queuedSends.find((item) => item.workspaceId === id && item.error) : undefined;
    const failedResult = kind === "failed" ? [...current.messages].reverse().find((message) =>
      message.deliveryError || (message.taskId && current.tasks[message.taskId]?.status === "failed"),
    ) : undefined;
    const targetMessage = question?.messageId ?? failedResult?.id;
    if (targetMessage) {
      stickToBottom.current = false;
      windowControllerRef.current?.ensureMessageMounted(targetMessage);
    }
    if (queueItem) setForegroundEnqueueNonce((value) => value + 1);
    let attempts = 0;
    let timer = 0;
    const locate = () => {
      if (useExtremeStore.getState().workspaceId !== id) return;
      const root = chatContentRef.current;
      const match = (selector: string, predicate: (node: HTMLElement) => boolean) =>
        Array.from(root?.querySelectorAll<HTMLElement>(selector) ?? []).find(predicate);
      const target = pendingApproval
        ? match("[data-approval-key]", (node) => node.dataset.approvalKey === approvalKeyOf(pendingApproval.approval.taskId, pendingApproval.approval.callId))
        : question ? match("[data-question-id]", (node) => node.dataset.questionId === question.questionId)
        : queueItem ? match("[data-queue-id]", (node) => node.dataset.queueId === queueItem.id)
        : failedResult ? match("[data-message-id]", (node) => node.dataset.messageId === failedResult.id)
        : root?.querySelector<HTMLElement>(kind === "disconnected" ? '[data-testid="server-connection-popover"]' : "[data-attachment-send-status]");
      if (target) {
        target.scrollIntoView({ block: "nearest", behavior: "smooth" });
        target.setAttribute("tabindex", "-1");
        target.focus({ preventScroll: true });
        target.classList.add("extreme-core-locate-flash");
        window.setTimeout(() => target.classList.remove("extreme-core-locate-flash"), 1400);
      } else if (++attempts < 16) {
        timer = window.setTimeout(locate, 30);
        return;
      }
      setAttentionRequest(null);
    };
    timer = window.setTimeout(locate, 30);
    return () => window.clearTimeout(timer);
  }, [attentionRequest, currentApprovals, inlineApprovalKeys, locateApproval, mainView, stickToBottom, workspaceId]);

  /**
   * 切会话时恢复它自己记住的标签。
   *
   * 四个标签的位置是固定的，用户在 A 看文件、在 B 看计划，切回来应该各归各的。
   */
  useEffect(() => {
    const state = useExtremeStore.getState();
    const key = state.workspaceId ?? "";
    if (!key) return;
    const nextPane = state.paneByWorkspace[key] ?? "files";
    // 输入偏好也按会话恢复：A 用「自选 + 简洁结论」，切到 B 不该沿用。
    const prefs = state.chatPrefsByWorkspace[key] ?? DEFAULT_CHAT_PREFS;
    useExtremeStore.setState({
      paneTab: nextPane,
      // 老数据只有"当前标签"：补成已打开列表，避免标签栏空着。
      paneLists: {
        ...state.paneLists,
        [key]: state.paneLists[key]?.length ? state.paneLists[key] : [nextPane],
      },
      paneMru: {
        ...state.paneMru,
        [key]: state.paneMru[key]?.length ? state.paneMru[key] : [nextPane],
      },
      chatPrefs: prefs,
    });
  }, [workspaceId]);

  /**
   * 切回某条对话时，把它在后台等着的面板打开。
   *
   * A 在看日志时切到 B：A 的探测结果**归 A**（消息已经写回它那条），右栏等
   * 用户回到 A 再展开 —— 既不弹到 B 脸上，也不把查到的结果丢在路上。
   */
  useEffect(() => {
    if (!workspaceId) return;
    const pending = pendingPanelRef.current!;
    const request = pending.get(workspaceId);
    if (!request) return;
    pending.delete(workspaceId);
    const now = useExtremeStore.getState();
    // 连接换了：旧来源不能打开（那是上一台机器/上一次连接的日志）。
    if (request.scope.sessionId !== now.sessionId) return;
    const { scope: _scope, ...panelRequest } = request;
    if (panelRequest.tab === "files") {
      if (!panelRequest.path) return;
      setWorkspaceTarget({
        kind: "directory",
        path: panelRequest.path,
        sessionId: request.scope.sessionId,
      });
      openPaneTab("files");
      return;
    }
    openPanel(panelRequest);
  }, [workspaceId, openPanel, openPaneTab, setWorkspaceTarget]);

  /**
   * 左栏当前对话的标题。
   *
   * 传**字符串**而不是整个 `messages`：流式回答时 messages 每个 token 都变，
   * 传数组会让整个侧栏跟着重渲染；标题只在首个用户消息变化时才不同。
   */
  const currentWorkspaceTitle = useMemo(() => {
    const entry = workspaces.find((item) => item.id === workspaceId);
    const custom = entry?.title?.trim();
    if (custom) return custom;
    const first = messages.find((message) => message.role === "user")?.text ?? "";
    return first.trim().split("\n")[0] ?? "";
  }, [workspaces, workspaceId, messages]);

  /**
   * 还有任务要处理的对话：删除会被拦下。
   *
   * 「删除对话」和「停止任务」是两件事 —— 正在跑或等确认时删掉记录，用户就
   * 再也看不到进度与输出，任务却还在服务器上跑。
   */
  const automationOpen = mainView === "automations";
  const securityOpen = mainView === "security";
  const chatVisible = active && !databaseOpen && !mainView && !historyOpen;
  const chatAutoReconnect = useExtremeSettingsStore(state => state.autoReconnect);
  const securityCenter = useSecurityCenter(securityOpen && active,
    chatVisible && workspaceId && !sessionId && chatAutoReconnect ? serverId : null);
  const blockedIds = useMemo(() => {
    const ids = new Set(blockedWorkspaces(tasks, workspaceId, executing));
    for (const id of Object.keys(databaseActivity)) ids.add(id);
    for (const job of automations.jobs) {
      if (job.status === "scheduled" || job.status === "running") ids.add(job.spec.workspaceId);
    }
    return ids;
  }, [databaseActivity, tasks, workspaceId, executing, automations.jobs]);

  /**
   * 正在跑的对话（左栏小状态点）。
   *
   * 只算真正在推进的状态：等确认 / 等补充信息是**停下来等用户**，不该亮
   * "运行中"。后台会话靠 `workspaceId` 归属，切走也不会丢。
   */
  const runningIds = useMemo(() => {
    const ids = new Set<string>();
    for (const task of Object.values(tasks)) {
      if (
        task.workspaceId &&
        (task.status === "inspecting" || task.status === "running" || task.status === "verifying")
      ) {
        ids.add(task.workspaceId);
      }
    }
    if (executing && workspaceId) ids.add(workspaceId);
    for (const [id, phase] of Object.entries(databaseActivity)) {
      if (phase === "running") ids.add(id);
    }
    return ids;
  }, [databaseActivity, tasks, workspaceId, executing]);

  const targetRequest = useRef<{ replace?: NewWorkspaceTab } | null>(null);
  useLayoutEffect(() => () => {
    // Leaving the launcher cancels its navigation intent, even on a quick round trip.
    if (targetRequest.current?.replace) targetRequest.current = null;
  }, [paneTab, paneShown, workspaceId, sessionId, mainView, active]);
  const openWorkspaceTarget = useCallback(
    async (target: WorkspaceTarget, options?: { previewFile?: boolean; replace?: NewWorkspaceTab }): Promise<boolean> => {
      const state = useExtremeStore.getState();
      const owner = state.workspaceId;
      const replace = options?.replace;
      if (!owner || (replace && state.paneTab !== replace)) return false;
      const request = { replace };
      targetRequest.current = request;
      if (target.kind === "website") {
        const browser = replace ? toolTab("browser", replace) : "browser";
        browserDrafts.current.delete(paneScope(owner, browser));
        setBrowserUrl(paneScope(owner, browser), target.url);
        if (replace) state.setPaneTab(browser, replace);
        else openPaneTab("browser");
        return true;
      }
      const session = state.sessionId;
      if (!session || (target.serverId ? target.serverId !== state.serverId : target.sessionId !== session)) {
        setNotice(t("服务器未连接：重新连接后才能打开这个文件。"));
        return false;
      }
      const stillHere = () => {
        const current = useExtremeStore.getState();
        return targetRequest.current === request && current.workspaceId === owner && current.sessionId === session &&
          (!replace || (current.paneTab === replace && current.paneView !== "hidden"));
      };
      try {
        let entry = await opsApi.sftpStat(session, target.path);
        if (entry.kind === "symlink" && options?.previewFile && stillHere()) {
          const resolvedPath = await opsApi.sftpRealpath(session, entry.path);
          if (!stillHere()) return !replace;
          entry = await opsApi.sftpStat(session, resolvedPath);
        }
        if (!stillHere()) return !replace;
        if (entry.kind !== "directory" && entry.kind !== "file") {
          if (options?.previewFile) setNotice(t("此路径不是可打开的目录或文件。"));
          return false;
        }
        if (replace) {
          const files = toolTab("files", replace);
          const directory = entry.kind === "file" ? entry.path.slice(0, entry.path.lastIndexOf("/")) || "/" : entry.path;
          state.setRemotePath(paneScope(owner, files), directory);
          state.setPaneTab(files, replace);
        } else {
          setWorkspaceTarget((previous) => ({
            ...target,
            path: entry.path,
            sessionId: session,
            revealNonce: previous?.kind === "directory" && previous.path === entry.path
              ? (previous.revealNonce ?? 1) + 1
              : 1,
          }));
          openPaneTab("files");
        }
        if (options?.previewFile && entry.kind === "file") {
          setFilePreview({ kind: "remote", sessionId: session, path: entry.path });
        }
        return true;
      } catch (cause) {
        if (!stillHere()) return !replace;
        setNotice(toAppError(cause).message);
        return false;
      }
    },
    [openPaneTab, setBrowserUrl, setFilePreview, t],
  );

  const retryingWorkspaces = useRef(new Set<string>());
  const workConnection = useWorkReconnect(chatVisible, retryingWorkspaces);
  const { reconnect, reconnecting } = workConnection;
  const attempt = workConnection.running;
  const reconnectStatus = attempt?.waitingKey ? t("等待确认主机指纹")
    : attempt?.remaining ? t("重连中 · {{seconds}} 秒后尝试第 {{n}} 次连接", { seconds: attempt.remaining, n: attempt.attempt })
    : attempt ? t("正在重连 {{name}} · 第 {{n}} 次", { name: server, n: attempt.attempt })
    : reconnecting ? t("正在重新连接服务器…") : undefined;


  /** 删掉服务器上的临时目录。退出Work、清空上下文都会调用。 */
  const planFromComposer = useCallback(() => {
    if (attachments.length === 0) {
      pushMessage({
        id: `msg-${crypto.randomUUID()}`,
        role: "assistant",
        local: true,
        text: t("先拖入 compose.yaml 或项目文件，再生成计划。"),
      });
      return;
    }
    const message = pushUserMessage(t("用这些附件生成部署计划"));
    // 按钮入口：这一次点击的对话与连接就是归属。
    void generatePlan(currentScope(), { originMessageId: message.id });
  }, [attachments.length, currentScope, generatePlan, pushMessage, pushUserMessage, t]);

  /**
   * 编辑自己发过的那句：原文回填输入框，替换掉当前草稿。
   *
   * 只改"接下来要发什么"，不会去改那条已经发出去的消息 —— 请求已经发出，
   * 假装它能被改写只会让人以为历史变了。
   */
  const editMessage = useCallback(
    (message: ExtremeMessage) => {
      /*
       * **编辑不能覆盖未发送的草稿**。
       *
       * 用户一边翻历史一边写了一半，点「编辑」把草稿清掉是数据丢失 ——
       * 这里宁可拒绝并说明，让他先发送或清空。
       */
      if (draft.trim() && draft.trim() !== message.text.trim()) {
        setNotice(t("输入框里还有未发送的草稿：先发送或清空，再编辑这条消息。"));
        return;
      }
      setDraft(message.text);
      focusComposerEnd();
    },
    [draft, setDraft, setNotice, t],
  );

  const [retryingWorkspace, setRetryingWorkspace] = useState<string | null>(null);
  const retryConversation = useCallback(
    async (source: ExtremeMessage, card?: TaskCardModel, assistant?: ExtremeMessage): Promise<void> => {
      const { workspaceId: owner, serverId: targetId, sessionId: boundSession, tasks } =
        useExtremeStore.getState();
      if (!owner || !targetId || retryingWorkspaces.current.has(owner)) return;
      const stillHere = () => {
        const current = useExtremeStore.getState();
        return current.workspaceId === owner && current.serverId === targetId;
      };
      if (Object.values(tasks).some((task) =>
        task.workspaceId === owner && (task.status === "running" || task.status === "confirming"),
      )) {
        setAskError(t("任务仍在执行：等它结束或点「停止」后再重试。"));
        return;
      }

      if (card && canResumeFromCheckpoint(card)) {
        await resumeTask(card);
        return;
      }
      if (captureGitGrant(source.text, source.id) || automations.capture(source.text, [], () => {}, { replay: true })) return;
      retryingWorkspaces.current.add(owner);
      setRetryingWorkspace(owner);
      setRetryMessage(source);
      try {
        const connected = boundSession && await opsApi.sshStatus(boundSession);
        if (!stillHere()) return;
        if (!connected) {
          if (Object.values(useSessionStore.getState().sessions).some(
            (session) => session.serverId === targetId && session.status === "connecting",
          )) {
            setAskError(t("正在重新连接服务器…"));
            return;
          }
          const target = useDomainStore.getState().servers.find((item) => item.id === targetId);
          if (!target) {
            setAskError(t("这台服务器已经不在服务器列表里：无法自动重连，请从服务器列表重新进入。"));
            return;
          }
          const attempt = await connectExtremeSession(target);
          if (attempt.kind === "challenge") {
            const clearChallengeSession = () => useSessionStore.getState().remove(attempt.sessionId);
            if (!stillHere()) {
              clearChallengeSession();
              return;
            }
            setAskError(t("请先确认 {{name}} 的主机指纹以完成连接。", { name: target.name }));
            raiseHostKeyChallenge(attempt.result, {
              retry: () => {
                clearChallengeSession();
                if (stillHere()) void retryConversation(source, card, assistant);
              },
              cancel: clearChallengeSession,
            });
            return;
          }
          if (!stillHere()) return;
          if (attempt.kind === "error") {
            setAskError(attempt.message);
            return;
          }
          enterExtremeWithSession(target, attempt.sessionId, { workspaceId: owner });
        }
        if (!stillHere()) return;
        setRetryingWorkspace((current) => current === owner ? null : current);
        const accepted = await ask(source, 0, { of: card, bubble: source }, { workspaceId: owner });
        if (accepted && assistant) {
          patchMessageIn(owner, assistant.id, { interrupted: null, interruptReason: null });
        }
      } catch (error) {
        if (stillHere()) setAskError(toErrorMessage(error));
      } finally {
        retryingWorkspaces.current.delete(owner);
        setRetryingWorkspace((current) => current === owner ? null : current);
      }
    },
    [ask, automations, captureGitGrant, patchMessageIn, resumeTask, t],
  );

  const retryInterrupted = useCallback(
    (assistant: ExtremeMessage) => {
      const state = useExtremeStore.getState();
      const list = state.messages;
      const at = list.findIndex((item) => item.id === assistant.id);
      if (at < 0) return;
      const card = assistant.taskId ? state.tasks[assistant.taskId] : undefined;
      const preceding = list.slice(0, at);
      const source = (card?.originMessageId
        ? preceding.find((item) => item.role === "user" && item.id === card.originMessageId)
        : undefined) ?? preceding.reverse().find((item) => item.role === "user");
      if (source && databaseOpen) {
        database?.send({ text: source.text, selection: selectionFromStore(), context: "", only: false });
      } else if (source) void retryConversation(source, card, assistant);
    },
    [database, databaseOpen, selectionFromStore, retryConversation],
  );

  const askServiceIntent = useCallback(
    (prompt: string) => {
      const text = prompt.trim();
      // 返回 false = 没有真正发出：服务卡片据此显示"检查请求未能发出"，不能报完成。
      if (!text) return false;
      const ownerKey = useExtremeStore.getState().workspaceId ?? "__welcome__";
      if (sendingByWorkspaceRef.current.has(ownerKey)) {
        setNotice(
          stagingWorkspacesRef.current.has(ownerKey)
            ? t("正在上传附件，上传完成后将自动发送；你也可以先切换到其他对话操作。")
            : t("上一条消息正在发送：请稍候。"),
        );
        return false;
      }
      const seq = (sendSeqRef.current += 1);
      sendingByWorkspaceRef.current.set(ownerKey, seq);
      const release = () => {
        if (sendingByWorkspaceRef.current.get(ownerKey) === seq) {
          sendingByWorkspaceRef.current.delete(ownerKey);
        }
      };
      // 把 Promise 交回服务卡片：检查中 → 完成 / 失败的收敛要等这一轮真正结束。
      return ask(text, 0, undefined, { preserveComposer: true, onAccepted: release }).finally(release);
    },
    [ask, setNotice, t],
  );

  /**
   * 基于已完成或无检查点的历史任务追加新需求：
   * 优先切回原对话发起新一轮任务（不篡改已完成的历史记录）；原对话已删则在原服务器新建对话并带入摘要上下文。
   */
  const followUpTask = useCallback(
    async (task: TaskCardModel, instruction: string) => {
      const trimmed = instruction.trim();
      if (!trimmed) return;
      const target = await prepareTaskConversation(task);
      if (!target) return;
      const ownerKey = target.workspaceId;
      if (sendingByWorkspaceRef.current.has(ownerKey)) {
        setNotice(t("上一条消息正在发送：请稍候。"));
        return;
      }
      const label = (task.title || task.goal || task.id).trim().slice(0, 120);
      const summarySnippet = !target.reusedWorkspace && task.result?.trim()
        ? task.result.trim().slice(0, 240)
        : "";
      const prompt = summarySnippet
        ? t("基于历史任务「{{title}}」（上次结果：{{summary}}）继续处理：\n{{instruction}}", {
            title: label,
            summary: summarySnippet,
            instruction: trimmed,
          })
        : t("基于历史任务「{{title}}」继续处理：\n{{instruction}}", {
            title: label,
            instruction: trimmed,
          });
      const seq = (sendSeqRef.current += 1);
      sendingByWorkspaceRef.current.set(ownerKey, seq);
      const release = () => {
        if (sendingByWorkspaceRef.current.get(ownerKey) === seq) {
          sendingByWorkspaceRef.current.delete(ownerKey);
        }
      };
      try {
        await ask(prompt, 0, undefined, {
          workspaceId: target.workspaceId,
          preserveComposer: true,
          onAccepted: release,
        });
      } finally {
        release();
      }
    },
    [ask, prepareTaskConversation, setNotice, t],
  );

  /** 没送达的那句话：原位重试发送（不覆写当前草稿，待重试被接受后再清除失败状态）。 */
  const resendMessage = useCallback(
    (message: ExtremeMessage) => {
      const owner = useExtremeStore.getState().workspaceId;
      if (!owner) return;
      if (sendingByWorkspaceRef.current.has(owner)) {
        setNotice(t("上一条消息正在发送：请稍候。"));
        return;
      }
      const seq = (sendSeqRef.current += 1);
      sendingByWorkspaceRef.current.set(owner, seq);
      const release = () => {
        if (sendingByWorkspaceRef.current.get(owner) === seq) {
          sendingByWorkspaceRef.current.delete(owner);
        }
      };
      void ask(message, 0, undefined, {
        workspaceId: owner,
        retryUndelivered: message,
        onAccepted: () => {
          patchMessageIn(owner, message.id, { deliveryError: null });
          release();
        },
      }).finally(release);
    },
    [ask, patchMessageIn, setNotice, t],
  );

  /** 没送达的那句话：仅恢复内容与原附件引用到输入框（保留原消息的失败状态直到重试被接受）。 */
  const restoreMessageToDraft = useCallback(
    (message: ExtremeMessage) => {
      setDraft(draft.trim() ? `${draft}\n${message.text}` : message.text);
      if (message.attachmentIds?.length) {
        const availableIds = new Set(attachments.map((item) => item.id));
        const restorable = message.attachmentIds.filter((id) => availableIds.has(id));
        if (restorable.length > 0) {
          setSelectedAttachmentIds((prev) => [...new Set([...prev, ...restorable])]);
        }
      }
      focusComposerEnd();
    },
    [attachments, draft, setDraft, setSelectedAttachmentIds],
  );

  const [textCardsByWorkspace, setTextCardsByWorkspace] = useState<Record<string, DraftTextCard[]>>({});
  const currentTextCards = workspaceId ? textCardsByWorkspace[workspaceId] ?? [] : [];

  const addTextCard = useCallback((card: DraftTextCard) => {
    const store = useExtremeStore.getState();
    const owner = store.workspaceId ?? store.ensureWorkspace();
    if (!owner) return false;
    setTextCardsByWorkspace((current) => {
      const list = current[owner] ?? [];
      if (list.some((item) => item.id === card.id)) return current;
      return { ...current, [owner]: [...list, card] };
    });
    return true;
  }, []);

  const pastedDrafts = useRef(new Set<string>());
  useEffect(() => {
    if (!draft) pastedDrafts.current.delete(workspaceId ?? "__welcome__");
  }, [draft, workspaceId]);
  const handlePasteText = useCallback((pasted: string) => {
    pastedDrafts.current.add(useExtremeStore.getState().workspaceId ?? "__welcome__");
    if (Array.from(pasted.trim()).length <= CONTEXT_TEXT_FILE_THRESHOLD) return false;
    return addTextCard({ id: crypto.randomUUID(), kind: "paste", text: pasted });
  }, [addTextCard]);

  const quoteMessage = useCallback((message: ExtremeMessage) => {
    if (!message.text.trim()) return;
    addTextCard({ id: `quote:${message.id}`, kind: "quote", text: message.text });
    focusComposerEnd();
  }, [addTextCard]);

  /**
   * 执行一条清理请求：只删平台暂存副本，失败保留路径与原因可重试。
   *
   * 删除期间切到别的对话也继续（归属是原 workspace 的记录），只有"动界面"
   * 的提示才按前台判断。
   */
  const requestCleanupDelete = useCallback(
    async (request: CleanupRequest) => {
      const outcome = await runCleanup(request);
      const foreground = useExtremeStore.getState().workspaceId === request.workspaceId;
      if (!foreground) return;
      if (!outcome.sessionId) {
        setNotice(t("服务器未连接：重新连接后才能清理暂存附件。附件已保留。"));
        return;
      }
      if (outcome.failures.length > 0) {
        setNotice(
          t("清理暂存失败：{{reason}}。路径与错误已保留，可以重试。", {
            reason: outcome.failures.map((item) => `${item.name}：${item.reason}`).join("；"),
          }),
        );
        return;
      }
      if (outcome.blocked > 0) {
        setNotice(
          t("有 {{n}} 个暂存副本仍被运行任务或排队消息使用：已保留，稍后可再清理。", {
            n: outcome.blocked,
          }),
        );
        return;
      }
      if (outcome.removed > 0) setNotice(t("已删除 {{n}} 个暂存副本。", { n: outcome.removed }));
    },
    [setNotice, t],
  );

  const clearContext = () => {
    /*
     * 上传中清空会让"正在写的文件"失去归属：明确拒绝并要求等它结束 ——
     * 清空是独立动作，但不该打断正在进行的执行。
     *
     * 检查的是**统一的传输状态**（store 里的 uploadState / 传输服务里的
     * 在飞任务），不只是按钮自己的 loading。
     */
    if (
      uploading ||
      hasActiveTransfers(workspaceId ?? "") ||
      attachments.some((item) => item.uploadState === "uploading")
    ) {
      setNotice(t("正在上传文件：等上传结束后再清空对话。"));
      return;
    }
    /*
     * **不删除服务器上的暂存副本**：清空对话只是清界面，副本该不该删由
     * 部署成功后的清理询问（按任务）决定，避免"清个屏把线上备份也带走"。
     */
    setMessages([]);
    if (workspaceId) {
      setTextCardsByWorkspace((current) => ({ ...current, [workspaceId]: [] }));
      updateAttachmentSendState(workspaceId, null);
    }
    // 清空界面 = 不再持有本机句柄：大文件不能因为"清空了列表"还占着内存。
    for (const item of attachments) dropAttachmentFile(item.id);
    setAttachments(() => []);
    setPlan(null);
    setPlanSession(null);
    planTaskIdRef.current = null;
    useExtremeStore.setState({ planTaskId: null });
    setNotice(null);
    setPreview(null);
  };

  const hasContext = messages.length > 0 || attachments.length > 0 || currentTextCards.length > 0 || !!plan?.length;

  /*
   * **提前 return 必须在所有 hooks 之后**。
   *
   * 之前它在中间：`active` 从 false 变 true 时，后面的 `useCallback` /
   * `useEffect` 会突然多执行几个，React 直接报
   * `Rendered more hooks than during the previous render`。
   */
  const workActions = useWorkActions(providers, mcpCapabilities, target => {
    switch (target.page) {
      case "history": setHistoryOpen(true); break;
      case "search": setChatSearchOpen(true); break;
      case "pane": openPaneTab(target.tool); break;
      case "automations": openContentPage("automations"); break;
      case "security":
        securityCenter.select(null);
        securityCenter.setTab(target.tab);
        openContentPage("security");
        break;
    }
  });
  const taskTools = useTaskTools({
    visible: active && !databaseOpen && !mainView,
    busy: asking || executing || workspaceRunning || currentApprovals.length > 0 ||
      Boolean(staleTask) || stopping || attachmentSendState?.phase === "uploading",
    draft, onDraft: setDraft, onCard: addTextCard, notify: setNotice,
    selection: selectionFromStore, resume: resumeTask,
    check: (text, owner, selection, onAccepted) => ask(text, 0, undefined, {
      workspaceId: owner, preserveComposer: true, readOnlyCheck: true, selection, onAccepted,
    }),
  });
  if (!active) return null;

  return (
    /* 主题提在根节点：气泡、输入、附件、弹窗共用同一套深色 token。 */
    <ConfigProvider theme={antdThemeFor(dark)}>
    <DatabaseContext.Provider value={databaseContext}>
    <AutomationChatContext.Provider value={{ ...automations, setDraft }}>
    <div
      className="extreme-core absolute inset-0 z-20 flex flex-col overflow-hidden text-fg"
      /*
       * **跟随应用主题**：不写死颜色、也不覆盖 token 变量，外层
       * `data-theme` 是浅色就是浅色、深色就是深色，和其他页面一致。
       */
      style={{ colorScheme: dark ? "dark" : "light" }}
      data-welcome={welcome}
      data-motion={motionMode}
      onDragOver={(event) => {
        /*
         * 拖**文件夹**时 `dataTransfer.types` 不一定含 "Files"（不同平台与
         * 浏览器给的值不一样）。以前这里一看到没有 "Files" 就直接 return，
         * 于是没有 `preventDefault`，浏览器认为"此区域不可放置"，**drop 事件
         * 根本不会触发** —— 这就是拖文件夹完全没反应的原因。
         */
        if (event.dataTransfer.items.length === 0 && event.dataTransfer.types.length === 0) return;
        event.preventDefault();
        if (databaseOpen || reconnecting) { event.dataTransfer.dropEffect = "none"; return; }
        event.dataTransfer.dropEffect = "copy";
        setDragOver(true);
      }}
      onDragLeave={(event) => {
        if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) {
          setDragOver(false);
        }
      }}
      onDrop={(event) => {
        event.preventDefault();
        setDragOver(false);
        if (databaseOpen || reconnecting) return;
        // 文件夹会被递归展开成相对路径；没有 Entry API 时退回普通文件列表。
        void collectDropped(event.dataTransfer).then((entries) => {
          if (entries.length > 0) addFiles(entries);
        });
      }}
    >

      {workConnection.editor}
      {slowTask && <SlowQueryDialog key={slowTask.owner} task={slowTask} optimize={sql => {
        slowTask.analysisDraft = true;
        const owner = slowTask.owner;
        const state = useExtremeStore.getState();
        const old = state.workspaceId === owner ? state.draft :
          state.workspaces.find(entry => entry.id === owner)?.draft;
        const prompt = [old, t("只分析以下慢查询，给出索引、过滤条件和执行计划优化建议，不要执行 SQL。"), sql]
          .filter(Boolean).join("\n");
        if (state.workspaceId === owner) setDraft(prompt);
        else { state.setDraftTextFor(owner, prompt); openWorkspace(owner); }
        setMainView(null);
        if (paneOverlay || paneView === "expanded") collapsePane();
      }}/>}
      {chatVisible && !chatSearchOpen && <ReconnectFocus chatRoot={chatContentRef} />}
      {cleanupOffer && (
        <ConfirmDialog
          open
          title={t("删除服务器上的暂存附件？")}
          description={t("仅删除本次任务的 {{n}} 个暂存副本，不会动线上文件和站点备份。", {
            n: cleanupOffer.items.length,
          })}
          confirmLabel={t("删除暂存")}
          cancelLabel={t("保留")}
          onCancel={() => useCleanupStore.getState().dismiss(cleanupOffer.taskId)}
          onConfirm={() => {
            const request = cleanupOffer;
            // 先收起询问，但**请求本身留在 store**：失败 / 仍被引用时可以重试。
            setAskedCleanup((ids) => [...ids, request.taskId]);
            void requestCleanupDelete(request);
          }}
        />
      )}

      <div ref={rowRef} data-managing={mainView ? "true" : undefined} className="extreme-core-row relative z-10 flex min-h-0 flex-1">
        {/*
         * 已上传到服务器 → 左栏直接显示**服务器的那个临时目录**，用项目
         * 自己的文件面板（浏览、预览、右键操作全都现成）。没上传时显示
         * 本机附件树。
         */}
        <div ref={railRef} className="flex min-h-0 shrink-0">
          <ExtremeNavigationRail
            activePage={!mainView || mainView === "new-task" || automationOpen || securityOpen ? "home" : mainView}
            showSidebarToggle={!mainView || automationOpen || securityOpen}
            homePreview={sidebarPreview && railCollapsed}
            onHomeEnter={() => {
              if (!railCollapsed) return;
              cancelSidebarPreviewClose();
              setSidebarPreview(true);
            }}
            onHomeLeave={closeSidebarPreviewSoon}
            onItemMouseDown={(event) => {
              // 保留输入框焦点，方便回到同一条对话时恢复光标。
              if (event.button === 0 && !mainView && focusedComposer()) event.preventDefault();
            }}
            onOpenPage={(page) => {
              if (page === "home") {
                setMainView(null);
                return;
              }
              if (page === "mcp") setMcpTab("market");
              openContentPage(page);
            }}
          />
        </div>
        <div className="extreme-core-workspace relative m-2 flex min-h-0 min-w-0 flex-1 overflow-hidden rounded-[12px] bg-content">
          <TaskSidebar
            chatAction={workActions.sidebar}
            onChatActionHandled={() => workActions.setSidebar(undefined)}
            entries={workspaceEntries}
            currentId={workspaceId}
            currentTitle={currentWorkspaceTitle}
            busy={executing || workspaceRunning || uploading || probing}
            /* 新建任务 = 主动开一条空白对话（唯一会主动建记录的地方之一）。 */
            onNew={() => {
              setSidebarPreview(false);
              openContentPage("new-task");
            }}
            onOpen={(id) => {
              setSidebarPreview(false);
              if (id !== workspaceId) composerFocusOnReturn.current = null;
              setMainView(null);
              const reason = attentionById[id];
              const kind = reason === "failed" && runningIds.has(id) ? undefined : reason;
              setAttentionRequest(kind ? { id, kind } : null);
              openWorkspace(id);
            }}
            onRename={renameWorkspace}
            onDelete={(id) => {
              const attachmentSend = attachmentSendStates[id];
              if (attachmentSend?.phase === "uploading") attachmentSend.cancel();
              updateAttachmentSendState(id, null);
              removeWorkspace(id);
              // 删完后若当前没有可展示的任务，直接退出空窗口并进入「新建任务」页。
              if (!useExtremeStore.getState().workspaceId) {
                composerFocusOnReturn.current = null;
                setSidebarPreview(false);
                openContentPage("new-task");
              }
            }}
            blockedIds={blockedIds}
            runningIds={runningIds}
            attentionById={attentionById}
            reconnectServerId={reconnecting ? serverId : null}
            unreadIds={unreadIds}
            outputStyle={chatPrefs.output}
            onOutputStyleChange={setOutputStyle}
            hasContext={hasContext && !(workspaceId && databaseActivity[workspaceId])}
            onClearCurrent={clearContext}
            hidden={Boolean(mainView) && !automationOpen && !securityOpen && !sidebarPreview}
            preview={railCollapsed && sidebarPreview}
            onPreviewEnter={cancelSidebarPreviewClose}
            onPreviewLeave={closeSidebarPreviewSoon}
            onShowChat={() => setMainView(null)}
            onOpenHistory={() => setHistoryOpen(true)}
            onOpenAutomations={(id) => {
              setSidebarPreview(false);
              automations.select(id);
              openContentPage("automations");
            }}
            automationOpen={automationOpen}
            automationJobs={automations.jobs}
            securityOpen={securityOpen}
            securityWatches={securityCenter.data.watches}
            onOpenSecurity={(id) => {
              setSidebarPreview(false);
              if (!securityOpen) securityCenter.show();
              securityCenter.setTab("watch");
              securityCenter.select(id);
              openContentPage("security");
            }}
            onNewOnDatabase={(profileId, name) => {
              setSidebarPreview(false);
              composerFocusOnReturn.current = null;
              useExtremeStore.getState().addDatabaseWorkspace(profileId, name);
              setMainView(null);
            }}
            onNewOnServer={(targetServerId) => {
              setSidebarPreview(false);
              const target = useDomainStore.getState().servers.find((item) => item.id === targetServerId);
              composerFocusOnReturn.current = null;
              setMainView(null);
              if (!target) {
                openContentPage("new-task");
                return;
              }
              const state = useExtremeStore.getState();
              if (state.serverId === target.id && state.sessionId) {
                state.addWorkspace([]);
              } else {
                void enterExtremeForServer(target, { newWorkspace: true });
              }
            }}
            databaseMenu={database && {
              tab: database.pane,
              redis: database.redis,
              listening: database.listening,
              open: (tab) => {
                setSidebarPreview(false);
                setMainView(null);
                if (!mainView && paneShown && database.pane === tab) collapsePane();
                else database.openPane(tab);
              },
            }}
            onOpenWorkspacePane={databaseOpen ? undefined : (tab) => {
              setSidebarPreview(false);
              const wasManaging = Boolean(mainView);
              setMainView(null);
              if (!wasManaging && paneShown && paneTab === tab) {
                collapsePane();
                return;
              }
              if (tab === "terminal") openPaneTab("terminal", "manual");
              else openPaneTab(tab);
            }}
            activePaneTab={activeTool}
            paneShown={paneShown && !automationOpen && !securityOpen}
            pendingChanges={databaseOpen ? 0 : pendingChangeCount}
            logLive={!!liveLogIds}
          />
        <div className="extreme-core-content relative flex min-h-0 min-w-0 flex-1">
      {/*
       * 背景按主题分工：深色用官方 **Galaxy**，浅色用官方 **Aero Shards**。
       *
       * 两个都是 canvas 组件，互斥挂载，任何时刻只初始化一个。这里只改公开
       * 参数：颜色取应用主色（蓝），密度 / 亮度压到"从空白处透出来"的强度；
       * 星层、点击曲速、鼠标斥力全部走官方实现。
       */}
      {welcome && !mainView && (dark ? (
        <div className="extreme-core-background" aria-hidden="true">
          <Galaxy
            data-testid="galaxy"
            starColors={["#ffffff", "#a8d7ff", "#5aa9ff", "#277ee6"]}
            density={0.9}
            speed={0.55}
            starSpeed={0.5}
            glowIntensity={0.28}
            twinkleIntensity={0.35}
            flareIntensity={0.9}
            layers={4}
            rotationSpeed={0.08}
            repulsionStrength={1.8}
            opacity={0.92}
            dpr={1.5}
            mouseInteraction
            mouseRepulsion
            clickWarp
          />
        </div>
      ) : (
        <div
          className="pointer-events-none absolute inset-0 overflow-hidden"
          aria-hidden="true"
          style={{ opacity: 0.7 }}
        >
          <AeroShards
            lightMode
            backgroundColor="transparent"
            shardColor="#33405c"
            accentColor="#4d82ff"
            material="glass"
            count={900}
            glow={0}
            grain={0.04}
            vignette={0.12}
            markers="plus"
            mouseInteraction
            dpr={1.5}
          />
        </div>
      ))}

        <main className="extreme-core-main relative flex min-w-0 flex-1 flex-col">
          {/*
           * 聊天区始终挂载，只用 hidden 隐藏：切到设置 / 权限 / MCP 再回来，
           * 滚动位置、草稿和输入区状态都保持原样，后台任务继续输出。
           */}
          <div ref={chatContentRef} className={cn("extreme-core-chat-content relative flex min-h-0 min-w-0 w-full flex-1 flex-col", mainView && "hidden")}>
          {/*
           * 断连与重连反馈：新任务居中展示，已有对话置于右上角。
           */}
          {databaseOpen ? (
            !welcome && <DatabaseStatus task={database} toggle={togglePane} paneShown={paneShown}/>
          ) : <ServerConnectionPopover
            centered={welcome}
            disconnected={!sessionId && !reconnecting && Boolean(workspaceId || serverId)}
            reconnectedName={workConnection.success}
            serverExists={boundServerExists}
            serverName={servers.find(item => item.id === serverId)?.name ?? server}
            reconnecting={reconnecting}
            reconnectError={workConnection.error}
            cancelled={workConnection.cancelled}
            onEdit={workConnection.onEdit}
            onCredential={workConnection.onCredential}
            onReconnect={reconnect}
            onSelectServer={() => openContentPage("new-task")}
          />}
          {/*
           * 本地历史保存失败（配额满 / 被禁用）：明确告诉用户"现在能看，重启后
           * 可能没有"。以前这个错误被吞掉，最容易出现"聊了一下午，重开全没了"。
           */}
          {historyError && (
            <div
              role="alert"
              className="mx-3 mt-2 flex items-start gap-2 rounded-md border border-warning/40 bg-warning/10 px-3 py-2 text-11 text-warning"
            >
              <span className="min-w-0 flex-1">{historyError}</span>
              <Tooltip label={t("关闭提示")}>
                <button
                  type="button"
                  aria-label={t("关闭提示")}
                  className="shrink-0 px-0.5 hover:text-fg"
                  onClick={dismissHistoryError}
                >
                  ×
                </button>
              </Tooltip>
            </div>
          )}
          {/*
           * 服务候选：探测完在这里列出，点一个就直接生成更新计划。
           * 只读探测的结果，不点就不会动服务器。
           */}
          {candidates && (
            <ServiceCandidates
              candidates={candidates}
              onPick={(service) => planUpdate(currentScope(), service)}
              onDismiss={() => setCandidates(null)}
            />
          )}
          {/*
           * 拖拽反馈：**只在拖动时**出现（松手后附件进左栏树），平时不占高度。
           */}
          {welcome && (
            <WelcomeIntro
              database={databaseOpen ? {
                name: server || t("数据库"),
                action: <DatabaseStatus task={database} paneShown={paneShown} welcome
                  toggle={paneShown || !database ? togglePane : () => database.openPane("query")}/>,
              } : undefined}
              hasServer={Boolean(serverId || sessionId)}
              onNewTask={() => openContentPage("new-task")}
              attachmentCount={panelAttachments.length}
              remoteRoot={remoteRoot}
              uploading={uploading}
              onUpload={() => void uploadToServer(currentScope())}
              onGeneratePlan={planFromComposer}
              onImportFolders={(folders, added) => {
                addFolders(folders);
                setAttachments((list) => [...list, ...added]);
              }}
            />
          )}


          {!welcome && workspaceId && !mainView && !historyOpen && !chatSearchOpen && (
            <ChatSelection key={workspaceId} scrollRef={scrollRef} locked={reconnecting}
              onQuote={(text) => {
                if (workspaceId !== useExtremeStore.getState().workspaceId) return;
                if (addTextCard({ id: crypto.randomUUID(), kind: "quote", text })) focusComposerEnd();
              }}
              onOpen={(url) => {
                if (workspaceId === useExtremeStore.getState().workspaceId) void openWorkspaceTarget({ kind: "website", url });
              }}
            />
          )}
          <ChatColumn
            welcome={welcome}
            scrollRef={scrollRef}
            stickToBottom={stickToBottom}
            atBottom={atBottom}
            scrollToBottom={scrollToBottom}
            messages={visibleMessages}
            asking={chatAsking}
            activeTaskId={activeTask?.id}
            suppressWait={stopping || Boolean(staleTask) || Boolean(activeTask?.sessionId && !sessionId)}
            uncertainTaskId={staleTask ?? (activeTask?.sessionId && !sessionId ? activeTask.id : undefined)}
            taskRunning={chatRunning}
            attachments={attachments}
            sessionTasks={sessionTasks}
            openArtifact={openArtifact}
            sessionId={sessionId}
            openWorkspaceTarget={openWorkspaceTarget}
            resumeTask={resumeTask}
            quoteMessage={quoteMessage}
            editMessage={editMessage}
            retryInterrupted={retryInterrupted}
            resendMessage={resendMessage}
            restoreMessageToDraft={restoreMessageToDraft}
            openChanges={openChanges}
            onOpenTerminal={workspaceId && serverId ? openReplyTerminal : undefined}
            onOpenOutput={(taskId, stepId) => {
              if (!workspaceId || !sessionTasks[taskId]) return;
              outputSelectionNonceRef.current += 1;
              setOutputSelection({
                workspaceId,
                taskId,
                stepId,
                nonce: outputSelectionNonceRef.current,
              });
              openPaneTab("terminal", "output");
            }}
            locateStep={locateStep}
            plan={plan}
            onConfirmDeployment={plan && permission !== "readonly" && !chatRunning && !decisionPending &&
              sessionId && planSession === sessionId ? () => void confirmDeployment(plan) : undefined}
            panelOpen={panelOpen}
            setPanelOpen={setPanelOpen}
            executing={executing}
            doneCount={doneCount}
            currentStep={currentStep}
            failedStep={failedStep}
            setNotice={setNotice}
            workspaceId={workspaceId}
            planCard={planCard}
            approvals={inlineApprovals}
            onDecideApproval={(allow, callId, taskId) =>
              void decideApprovalById(allow, callId, taskId)
            }
            onOpenServiceDetail={(item) => openServiceDetail(workspaceId, item)}
            onAskServiceIntent={askServiceIntent}
            windowControllerRef={windowControllerRef}
          />

          <StatusStack
            askError={askError}
            retrying={Boolean(workspaceId && retryingWorkspace === workspaceId)}
            onRetry={retryMessage && !reconnecting ? () => {
              const retry = resolveRetrySource();
              if (retry) void retryConversation(retry.message, retry.card);
            } : undefined}
            currentApprovals={currentApprovals}
            inlineApprovalKeys={inlineApprovalKeys}
            onLocateApproval={locateApproval}
            tasks={tasks}
            decideApprovalById={decideApprovalById}
            openPaneTab={openPaneTab}
            openChanges={openChanges}
            notice={notice}
            setNotice={setNotice}
            stopOverdueId={stopOverdueId}
            activeTask={activeTask}
            forceStop={forceStop}
            staleTask={staleTask}
            previousSession={Boolean(staleTask && sessionId && tasks[staleTask]?.sessionId &&
              tasks[staleTask].sessionId !== sessionId)}
            stopPending={stopPending}
            statusLine={statusLine}
            recheckTask={recheckTask}
            executing={executing}
          />

          {!databaseOpen && logChoices && scopeTracker.current?.accept(logChoices.scope, { workspaceId, sessionId }) && (
            <div className="extreme-core-column mx-auto flex max-h-28 w-full flex-wrap items-center gap-2 overflow-auto px-4 py-2 text-12 text-fg-muted">
              {t("选择日志来源")}
              {logChoices.choices.map(source => (
                <button key={describeSource(source)} type="button"
                  className="max-w-full truncate rounded-md bg-surface-2 px-2 py-1 hover:bg-surface-hover"
                  onClick={() => {
                    if (!scopeTracker.current?.accept(logChoices.scope, useExtremeStore.getState())) return;
                    openPanel({ tab: "logs", source, sessionId: logChoices.scope.sessionId });
                    dismissLogChoices();
                  }}>{describeSource(source)}</button>
              ))}
              <button type="button" className="ml-auto hover:text-fg" onClick={dismissLogChoices}>{t("取消")}</button>
            </div>
          )}

          <ComposerDockTray
            workspaceId={workspaceId}
            foregroundEnqueueNonce={foregroundEnqueueNonce}
            planCard={planCard}
            planTaskStatus={planCard ? sessionTasks[planCard.taskId]?.status : undefined}
            planOperations={planCard ? sessionTasks[planCard.taskId]?.steps : undefined}
            onFocusStep={focusPlanStep}
            queueItems={database?.queueItems ?? currentQueue}
            running={chatRunning || currentApprovals.length > 0}
            waitingLabel={activeTask?.goal?.trim() || activeTask?.title?.trim() || null}
            onMoveUp={database ? id => database.changeQueue(id, "up") : moveSendUp}
            onEdit={editQueuedSend}
            onInlineEdit={database ? (id, text) => database.changeQueue(id, "edit", text) : updateSendText}
            onDrop={(id) => {
              if (database) return database.changeQueue(id, "remove");
              if (attachmentSendState?.phase === "uploading" && attachmentSendState.queueId === id) {
                attachmentSendState.cancel();
              } else {
                dropSend(id);
              }
            }}
            onRetry={retrySend}
            onSteerNow={decisionPending ? undefined : database ? (database.canSteer ? item => database.changeQueue(item.id, "steer") : undefined) : item => void steerQueuedSend(item)}
            changedFilesCount={workspaceChangedFilesCount}
            changedFiles={workspaceChangedFiles}
            onSelectChangedFile={(taskId, changeId) => openChanges(taskId, changeId)}
            onOpenChangesPane={openAllChanges}
          />

          {database?.review && <div role="alert" className="mx-6 flex items-center gap-2 text-12 text-warning">
            {database.review}
            <button type="button" className="ml-auto shrink-0 hover:underline" disabled={!database.canResume}
              onClick={() => database.resumeQueue()}>{t("已核对，继续")}</button>
          </div>}
          {database?.connectionNotice && <div role="status" className="mx-6 flex items-center gap-2 text-12 text-warning">
            {database.connectionNotice}
            <button type="button" className="ml-auto shrink-0 hover:underline" onClick={() => {
              database.connectionNotice = ""; database.update();
            }}>{t("关闭")}</button>
          </div>}
          {database && <DatabaseApproval task={database} />}
          {workActions.review}
          <ComposerPanel
            databasePermissions={databaseOpen ? <DatabasePermissions key={workspaceId} task={database}/> : undefined}
            extraCommands={databaseOpen ? [
              { key: "query", name: t("新建查询"), action: () => { database?.newQuery(); setPaneView("split"); } },
              { key: "inspect", name: t(database?.redis ? "检查键数量和过期时间分布" : "列出数据库和表") },
            ] : taskTools.commands}
            extraSources={databaseOpen ? [{ key: "query", name: t("查询工作区"), action: () => setPaneView("split") }] : taskTools.sources}
            taskTools={databaseOpen
              ? database && <DatabaseTaskTools key={"database-tools-" + database.owner} task={database} welcome={welcome}/>
              : <TaskToolsPanel tools={taskTools}/>}
            draft={draft}
            attachmentSendState={attachmentSendState}
            onDismissAttachmentSend={() => {
              if (workspaceId) updateAttachmentSendState(workspaceId, null);
            }}
            onRemoveFailedAttachment={
              attachmentSendState?.phase === "failed" && attachmentSendState.attachmentId &&
              selectedAttachmentIds.includes(attachmentSendState.attachmentId)
                ? () => {
                    setSelectedAttachmentIds((ids) => ids.filter((id) => id !== attachmentSendState.attachmentId));
                    if (workspaceId) updateAttachmentSendState(workspaceId, null);
                  }
                : undefined
            }
            textCards={currentTextCards}
            onRemoveTextCard={(id) => {
              if (!workspaceId) return;
              setTextCardsByWorkspace((current) => {
                const list = current[workspaceId] ?? [];
                const next = list.filter((card) => card.id !== id);
                if (next.length === 0) {
                  const copy = { ...current };
                  delete copy[workspaceId];
                  return copy;
                }
                return { ...current, [workspaceId]: next };
              });
            }}
            onDraftChange={value => {
              if (!value) {
                pastedDrafts.current.delete(workspaceId ?? "__welcome__");
                if (database) database.analysisDraft = false;
              }
              setDraft(value);
            }}
            onPasteText={handlePasteText}
            onSend={(text, selection, modeOverride) => {
              const routeLocally = !decisionPending && !chatRunning;
              if (routeLocally && captureGitGrant(text)) {
                workActions.dismissReview();
                setDraft("");
                return;
              }
              if (routeLocally && wantsWatch(text)) workActions.dismissReview();
              else if (routeLocally && workActions.capture(text)) {
                setDraft("");
                return;
              }
              if (databaseOpen) {
                if (!workspaceId || database?.owner !== workspaceId) return;
                if (automationRequest(text, [], new Date())?.patch.kind === "deploy") {
                  setNotice(t("请切换到目标服务器对话，在自动化任务中安排发布。"));
                  return;
                }
                const context = [
                  ...currentTextCards.map(card => card.text),
                  ...(chatPrefs.context === "picked" ? chatPrefs.picked.map(item => item.detail) : []),
                ].join("\n");
                const queuedBefore = database.queued;
                if (database.send({
                  analysisOnly: database.analysisDraft || currentTextCards.some(card => card.analysisOnly),
                  text: text || context, selection, context: text ? context : "", only: chatPrefs.context !== "session",
                }, modeOverride ?? sendWhileRunning)) {
                  database.analysisDraft = false;
                  if (database.queued > queuedBefore) setForegroundEnqueueNonce(n => n + 1);
                  setDraft("");
                  setTextCardsByWorkspace(previous => ({ ...previous, [workspaceId]: [] }));
                }
                return;
              }
              const ownerKey = useExtremeStore.getState().workspaceId ?? "__welcome__";
              if (sendingByWorkspaceRef.current.has(ownerKey)) {
                if (!stagingWorkspacesRef.current.has(ownerKey)) {
                  setNotice(t("上一条消息正在发送：请稍候。"));
                }
                return;
              }
              const pasted = (textCardsByWorkspace[ownerKey] ?? []).filter((card) => card.kind === "paste");
              const requestText = [text, ...pasted.map((card) => card.text)].filter(Boolean).join("\n");
              const typed = !pastedDrafts.current.has(ownerKey) && !currentTextCards.length && !composerAttachments.length;
              if (routeLocally && typed && wantsWatch(text)) {
                const current = useExtremeStore.getState();
                const owner = current.workspaceId ?? current.ensureWorkspace();
                securityCenter.show(requestText, () => {
                  const latest = useExtremeStore.getState();
                  if (!owner || !latest.workspaces.some((w) => w.id === owner && w.serverId === current.serverId)) return;
                  latest.pushMessageTo(owner, { id: crypto.randomUUID(), role: "user", local: true, text: requestText });
                  latest.pushMessageTo(owner, { id: crypto.randomUUID(), role: "assistant", local: true,
                    text: t("值守已启动，结果会显示在安全事件中。") });
                  if (latest.workspaceId === owner && latest.draft === draft) setDraft("");
                  else if (latest.workspaceId !== owner && latest.workspaces.find((w) => w.id === owner)?.draft === draft) {
                    setDraftTextFor(owner, "");
                  }
                  if (pasted.length) {
                    const sent = new Set(pasted.map((card) => card.id));
                    setTextCardsByWorkspace((prev) => ({
                      ...prev, [ownerKey]: (prev[ownerKey] ?? []).filter((card) => !sent.has(card.id)),
                    }));
                  }
                });
                openContentPage("security");
                return;
              }
              // Pasted context may contain examples or logs with a schedule, not a new instruction.
              const isDeployRequest = pasted.length > 0 && (scriptRoute(text) === "ask" || automationRequest(text, composerAttachments)?.patch.kind === "deploy" ||
                Boolean(text.trim() && messages[messages.length - 1]?.automation));
              const page = pasted.length === 1 && /^\s*<(?:!doctype\s+html|html\b|body\b)/i.test(pasted[0].text) ? pasted[0].text : undefined;
              if (routeLocally && (!pasted.length || isDeployRequest) && automations.capture(text, composerAttachments, (owner) => {
                const current = useExtremeStore.getState();
                if (current.workspaceId === owner && current.draft === draft) setDraft("");
                else if (current.workspaceId !== owner && current.workspaces.find((w) => w.id === owner)?.draft === draft) {
                  setDraftTextFor(owner, "");
                }
                clearSelectedAttachmentsFor(owner, composerAttachments.map((item) => item.id));
                if (page) setTextCardsByWorkspace(prev => ({
                  ...prev, [ownerKey]: (prev[ownerKey] ?? []).filter(card => card.id !== pasted[0].id),
                }));
              }, { page })) return;
              const seq = (sendSeqRef.current += 1);
              sendingByWorkspaceRef.current.set(ownerKey, seq);
              updateAttachmentSendState(ownerKey, null);
              const cardsToSend = textCardsByWorkspace[ownerKey] ?? [];
              const release = () => {
                // 只释放自己这一代：上一次运行的收尾不能解开下一次的锁。
                if (sendingByWorkspaceRef.current.get(ownerKey) === seq) {
                  sendingByWorkspaceRef.current.delete(ownerKey);
                }
              };
              void ask(text, 0, undefined, {
                fromComposer: true,
                selection,
                sendMode: modeOverride,
                textCards: cardsToSend.map(({ kind, text }) => ({ kind, text, label: t(kind === "paste" ? "粘贴文本" : "引用文本") })),
                onAccepted: () => {
                  if (cardsToSend.length > 0) {
                    const sent = new Set(cardsToSend.map((card) => card.id));
                    setTextCardsByWorkspace((current) => {
                      const remaining = (current[ownerKey] ?? []).filter((card) => !sent.has(card.id));
                      return { ...current, [ownerKey]: remaining };
                    });
                  }
                  release();
                },
              }).finally(release);
            }}
            onCancel={databaseOpen ? () => database?.stop() : stopRun}
            busy={databaseOpen ? Boolean(database?.busy) : canStop}
            onOpenAttachments={() => openPaneTab("attachments")}
            onOpenChangesPane={databaseOpen ? undefined : openAllChanges}
            onClearContext={clearContext}
            onNewWorkspace={() => {
              openContentPage("new-task");
            }}
            hasContext={hasContext}
            contextUsage={contextUsage}
            databaseHistory={databaseOpen ? messages : undefined}
            attachmentNames={activeTaskAttachmentNames}
            planSteps={planCard?.plan.steps.filter((step) => !step.superseded).length ?? 0}
            selectedAttachments={composerAttachments.map((item) => item.path ?? item.name)}
            selectedAttachmentPreviews={composerAttachments.map((item) => item.text?.trim() ?? "")}
            onRemoveAttachmentAt={(index) => {
              const target = composerAttachments[index];
              if (!target) return;
              setSelectedAttachmentIds((ids) => ids.filter((id) => id !== target.id));
              if (target.inlineText) {
                const referenced = useExtremeStore
                  .getState()
                  .messages.some((msg) => msg.attachmentIds?.includes(target.id));
                if (!referenced) {
                  setAttachments((list) => list.filter((item) => item.id !== target.id));
                }
              }
            }}
            onRemoveAttachment={(name) => {
              // 输入区里删掉的附件 = 右栏取消勾选（文件本身仍在会话里）。
              // 用路径做标识：不同目录下的同名文件不会一起被删掉。
              setSelectedAttachmentIds((ids) =>
                ids.filter((id) => {
                  const item = attachments.find((entry) => entry.id === id);
                  return (item?.path ?? item?.name) !== name;
                }),
              );
            }}
            focusLabel={
              focusId
                ? (() => {
                    const item = attachments.find((entry) => entry.id === focusId);
                    return item ? (item.path ?? item.name) : null;
                  })()
                : null
            }
            onClearFocus={() => setFocusId(null)}
            permission={permission}
            onPermissionChange={setPermission}
            onManagePermissions={databaseOpen ? undefined : () => openContentPage("permissions")}
            connected={databaseOpen ? Boolean(database?.target && !database.connecting && !database.sampling && !database.review && (!database.watch || database.busy)) : Boolean(sessionId)}
            reconnectStatus={databaseOpen ? undefined : reconnectStatus}
            onCancelReconnect={attempt ? workConnection.cancel : undefined}
            hasServer={databaseOpen || Boolean(serverId || sessionId)}
            onSendBlocked={() => {
              if (databaseOpen) {
                setNotice(t("请先连接数据库"));
                return;
              }
              if (!serverId && !sessionId) {
                setNotice(t("未连接服务器：请先选择或添加一台服务器后再发送。"));
              } else {
                setNotice(t("服务器未连接：请先重新连接服务器后再发送。"));
              }
            }}
            contextMode={chatPrefs.context}
            onContextModeChange={setContextMode}
            picked={chatPrefs.picked}
            onRemovePicked={removePicked}
            providers={providers}
            providerId={chatPrefs.providerId}
            providerModel={chatPrefs.providerModel}
            onProviderChange={setProviderId}
            modelSettings={modelSettings}
            onModelSettingChange={setModelSetting}
            running={chatRunning || decisionPending}
            decisionPending={decisionPending}
            sendWhileRunning={sendWhileRunning}
            onSendWhileRunningChange={setSendWhileRunning}
            maxRows={welcome ? Math.min(6, composerMaxRows) : composerMaxRows}
            minRows={welcome ? 1 : 2}
            suspended={Boolean(mainView)}
            mcp={databaseOpen ? undefined : mcpCapabilities}
            onOpenMcpMarket={() => {
              setMcpTab("market");
              openContentPage("mcp");
            }}
            onManageMcp={databaseOpen ? undefined : () => {
              setMcpTab("connections");
              openContentPage("mcp");
            }}
          />
          {/*
           * 拖拽反馈只盖聊天区：右栏（尤其是文件变更面板）不能被这层半透明
           * 框罩住 —— 它同样接收 drop，但视觉上应该保持清晰可读。
           */}
          {dragOver && !mainView && !reconnecting && (
            <div className="pointer-events-none absolute inset-0 z-20 border-2 border-dashed border-accent/50 bg-accent/5" />
          )}
          </div>
          {/* 独立页面占用整个内容区，首页对话和工作区仍保持挂载。 */}
          {mainView === "new-task" && (
            <NewTaskPage
              currentServerId={serverId}
              onCancel={() => setMainView(null)}
              /* 连接成功并已进入对话后才关页；失败时页面（含选择与草稿）保留。 */
              onEntered={() => setMainView(null)}
            />
          )}
          {mainView === "settings" && (
            <ExtremeSettingsPage
              onManagePermissions={() => setMainView("permissions")}
              onManageMcp={() => {
                setMcpTab("connections");
                setMainView("mcp");
              }}
            />
          )}
          {mainView === "memory" && <MemorySettings />}
          {securityOpen && <SecurityPage center={securityCenter} onAddServer={() => openContentPage("new-task")}
            onChat={(entry) => {
              const state = useExtremeStore.getState();
              const owner = state.serverId === entry.serverId ? state.workspaceId ?? state.ensureWorkspace() :
                state.workspaces.find((w) => w.serverId === entry.serverId)?.id;
              if (!owner) { securityCenter.setServer(entry.serverId); securityCenter.setTab("watch"); return; }
              if (owner !== state.workspaceId) openWorkspace(owner);
              const summary = [t("安全事件"), entry.id, securityLabel(entry.signal),
                dateText(entry.lastSeen), "P" + entry.severity, "≥ " + entry.count,
                t("请只读核对此事件，区分已确认事实和仍需检查的影响。")].join(" · ");
              addTextCard({ id: "security-" + entry.id + "-" + entry.lastSeen, kind: "quote", text: summary });
              setMainView(null);
              focusComposerEnd();
            }} />}
          {mainView === "automations" && <AutomationPage controller={automations}
            onChat={(id) => {
              const job = automations.jobs.find(j => j.id === automations.selected && j.spec.workspaceId === id);
              openWorkspace(id);
              setMainView(null);
              if (job) automations.show(job);
            }}
            onNew={() => openContentPage("new-task")} />}
          {gitGrantForm}
          {workActions.panel && <WorkEditor panel={workActions.panel} setPanel={workActions.setPanel} mcp={mcpCapabilities}
            onRestore={(backup, original) => setDraft(t("请把备份 {{backup}} 还原到 {{original}}，先核对目标文件和当前版本。", {backup,original}))} />}
          {automations.editing && <AutomationEditor key={automations.editing.original?.id ?? "new"}
            initial={automations.editing} controller={automations} />}
          {mainView === "permissions" && (
            <ExtremePermissionsPage
              workspaceId={workspaceId}
              workspaceTitle={currentWorkspaceTitle}
              serverId={serverId}
              serverName={server ?? undefined}
              onManageMcp={() => {
                setMcpTab("connections");
                setMainView("mcp");
              }}
              onRestoreBackup={(backupPath, originalPath) => {
                setMainView(null);
                void ask(
                  `请把备份 ${backupPath} 还原到 ${originalPath}。先确认目标文件、当前版本和权限；目标不明确或备份不存在就停下说明原因，不要猜路径。`,
                  0, undefined, { preserveComposer: true },
                );
              }}
            />
          )}
          {mainView === "mcp" && (
            <ExtremeMcpPage
              capabilities={mcpCapabilities}
              tab={mcpTab}
              onTabChange={setMcpTab}
              workspaceId={workspaceId}
              serverId={serverId}
              serverName={server ?? ""}
              connected={Boolean(sessionId)}
            />
          )}
        </main>

        {database && paneShown && !mainView && !(database.proposal && (paneOverlay || paneView === "expanded")) && (
          <DatabasePane key={database.owner} task={database} width={paneFit} overlay={paneOverlay}
            expanded={paneView === "expanded"} onQuote={(text, analysisOnly) => {
              addTextCard({ id: crypto.randomUUID(), kind: "quote", text, analysisOnly });
              if (paneOverlay || paneView === "expanded") collapsePane();
              focusComposerEnd();
            }}/>
        )}
        {!databaseOpen && paneShown && (
          <WorkspacePanel
            sessionId={sessionId}
            serverName={server ?? ""}
            view={paneView === "expanded" ? "expanded" : "split"}
            width={paneFit}
            overlay={paneOverlay}
            tab={paneTab}
            tabs={openTabs}
            terminalTab={paneTab.startsWith("terminal:") ? shellView ?? "manual" : terminalPane}
            onTabChange={setPaneTab}
            onOpenPaneTab={openPaneTab}
            onOpenAddress={(target, replace) => openWorkspaceTarget(target, { previewFile: true, replace })}
            sideChat={workspaceId && openTabs.filter(id => paneKind(id) === "sidechat").map(id =>
              <WorkspaceSideChat key={paneScope(workspaceId, id)} owner={workspaceId} tab={id} memory={sideChatMemory}
                selection={selectionFromStore} visible={paneTab === id && !mainView} />)}
            sql={workspaceId && openTabs.filter(id => paneKind(id) === "sql").map(id =>
              <WorkspaceSql key={paneScope(workspaceId, id)} visible={paneTab === id && !mainView} onOpen={openSql} />)}
            docker={workspaceId && openTabs.filter(id => paneKind(id) === "docker").map(id =>
              <WorkspaceDocker key={JSON.stringify([workspaceId, serverId, sessionId, id])} tab={id} visible={paneTab === id && !mainView}
                owner={workspaceId} server={server ?? ""} serverId={serverId} sessionId={sessionId} />)}
            hasServiceTarget={!!selectedServiceList || !!(workspaceId && serviceDetailTargetByWorkspace[workspaceId])}
            onCloseTab={closePane}
            onTerminalTabChange={view => {
              if (!paneTab.startsWith("terminal:")) setTerminalPane(view);
              else useExtremeStore.setState(s => ({
                terminalPaneByWorkspace: { ...s.terminalPaneByWorkspace, [scope]: view },
              }));
            }}
            monitor={workspaceId && (
              <WorkspaceMonitor
                key={workspaceId}
                sessionId={sessionId}
                serverId={serverId}
                active={chatVisible && activeTool === "monitor"}
                reconnecting={reconnecting}
                onReconnect={reconnect}
              />
            )}
            liveLogIds={liveLogIds.split(",")}
            logs={
              workspaceId ? (
                <LogsPane
                  key={scope}
                  workspaceId={scope}
                  serverId={serverId}
                  sessionId={sessionId}
                  source={logSourceByWorkspace[scope] ?? logStream?.source ?? null}
                  onChoose={(source) => {
                    setLogSource(scope, source);
                  }}
                />
              ) : null
            }
            browser={
              workspaceId ? (
                <BrowserPane
                  key={scope}
                  workspaceId={scope}
                  url={browserByWorkspace[scope] ?? null}
                  drafts={browserDrafts.current}
                  suspended={Boolean(mainView) || activeTool !== "browser"}
                  onUrlChange={(url) => {
                    if (useExtremeStore.getState().paneLists[workspaceId]?.includes(paneTab)) setBrowserUrl(scope, url);
                  }}
                />
              ) : null
            }
            changes={
              <FileChangesPane
                key={workspaceId ?? "none"}
                workspaceId={workspaceId}
                serverName={server ?? ""}
                sessionId={sessionId}
                focus={changeFocus}
                onOpenRemotePath={(path) => {
                  // 打开**所在目录**：远程面板按目录定位，文件本身由面板高亮。
                  setWorkspaceTarget({
                    kind: "directory",
                    path: path.slice(0, path.lastIndexOf("/")) || "/",
                    sessionId: sessionId ?? "",
                  });
                  openPaneTab("files");
                }}
              />
            }
            pendingChanges={pendingChangeCount}
            // 拖到"聊天只剩 520"为止；再往里拖没有意义，宽度也存不下。
            onWidthChange={(next, persist) => setPaneWidth(next, { persist })}
            onOuterDragStart={onPaneOuterDragStart}
            onDraggingChange={setPaneDragging}
            onCollapse={collapsePane}
            onAddTerminalOutput={() => void addTerminalOutput(scope)}
            onExpand={() => setPaneView("expanded")}
            onRestore={() => setPaneView("split")}
            attachments={panelAttachments}
            selectedIds={panelSelectedIds}
            onSelectedChange={(next) => {
              const inlineIds = selectedAttachmentIds.filter((id) =>
                attachments.some((item) => item.id === id && item.inlineText),
              );
              setSelectedAttachmentIds([...next, ...inlineIds]);
            }}
            onPreviewAttachment={(id) => handleAttachmentPreview({ uid: id })}
            onRetryAttachment={(id) => {
              const state = useExtremeStore.getState();
              const item = state.attachments.find((entry) => entry.id === id);
              if (!item || !state.sessionId || !state.workspaceId) return;
              if (permission === "readonly") {
                setNotice(t("只读模式下无法暂存附件：调整权限后再上传。"));
                return;
              }
              void stageWorkspaceAttachment({
                workspaceId: state.workspaceId,
                serverId: state.serverId,
                sessionId: state.sessionId,
                attachment: item,
              });
            }}
            cleanupRequests={cleanupRequests.filter((item) => item.workspaceId === workspaceId)}
            onRunCleanup={(request) => void requestCleanupDelete(request)}
            onDismissCleanup={(taskId) => useCleanupStore.getState().dismiss(taskId)}
            onRemoveAttachment={(id) => handleAttachmentRemove({ uid: id })}
            onOpenRemotePath={(path) => {
              setWorkspaceTarget({
                kind: "directory",
                path: path.slice(0, path.lastIndexOf("/")) || "/",
                sessionId: sessionId ?? "",
              });
              openPaneTab("files");
            }}
            runLabel={runStateLabel(runState, t)}
            steps={activeTask?.steps ?? []}
            plan={runRecord}
            onFocusStep={() => {
              setPaneTab("terminal");
              setTerminalPane("output");
            }}
            outputCount={outputTask?.steps.length ?? 0}
            files={
              <RemoteWorkspacePanel
                key={scope}
                embedded
                sessionId={sessionId ?? ""}
                remoteRoot={remoteRoot}
                target={scopedFiles
                  ? initialFilePath ? { kind: "directory", path: initialFilePath, sessionId: sessionId ?? "" } : null
                  : workspaceTarget ??
                  (panelTarget?.path
                    ? { kind: "directory", path: panelTarget.path, sessionId: sessionId ?? "" }
                    : null)
                }
                onReset={() => { if (!scopedFiles) setWorkspaceTarget(null); }}
                onClose={collapsePane}
                attachments={panelAttachments}
                preview={preview}
                follow={
                  scopedFiles || workspaceTarget
                    ? null
                    : agentCwdRef.current
                      ? { nonce: followNonce, path: agentCwdRef.current }
                      : null
                }
                onPreview={handlePreview}
                onRemove={handleRemoveAttachment}
                onAddToChat={handleAddToChat}
                onAddRemoteToChat={handleAddRemoteToChat}
                onPathChange={(path) => {
                  if (workspaceId && useExtremeStore.getState().paneLists[workspaceId]?.includes(paneTab)) setRemotePath(scope, path);
                }}
                onError={(cause) => setAskError(toAppError(cause).message)}
              />
            }

            manual={<ManualTerminal key={scope} workspaceId={scope} sessionId={sessionId} />}
            output={
              <CommandOutput
                key={`${workspaceId ?? "none"}:${outputTask?.id ?? "none"}`}
                task={outputTask}
                onRetryChild={workspaceId && sessionId && !asking && !executing && !workspaceRunning &&
                  outputTask?.workspaceId === workspaceId && ["done", "failed", "cancelled", "interrupted"].includes(outputTask.status)
                  ? async (step) => {
                    const goal = step.childGoal || step.childRun?.goal;
                    if (!step.serverId || !goal || !outputTask.steps.includes(step)) return false;
                    return ask(t("仅重试只读检查「{{title}}」 · {{server}}", {
                      title: step.title, server: step.server || step.serverId,
                    }), 0, undefined, {
                      workspaceId, preserveComposer: true, readOnlyCheck: true,
                      selection: selectionFromStore(),
                      retryChild: { server: step.serverId, title: step.title, goal, recheck: true },
                    });
                  } : undefined}
                target={
                  outputSelection?.workspaceId === workspaceId &&
                  outputSelection.taskId === outputTask?.id
                    ? outputSelection
                    : undefined
                }
                onLocateInChat={locateChatStep}
              />
            }
            servicesListActive={serviceListSelection?.mode === "list" && Boolean(selectedServiceList)}
            services={
              serviceListSelection?.mode === "list" && selectedServiceList ? (
                <ServiceListCard
                  key={JSON.stringify([workspaceId, selectedServiceList.listId])}
                  panel
                  list={selectedServiceList}
                  sessionId={sessionId ?? undefined}
                  onOpenDetail={(item) => openServiceDetail(workspaceId, item)}
                  onAskServiceIntent={askServiceIntent}
                  onOpenRemotePath={(path, targetSessionId) => {
                    const boundSession = targetSessionId || sessionId;
                    if (!boundSession) return;
                    void openWorkspaceTarget({ kind: "directory", path, sessionId: boundSession }, { previewFile: true });
                  }}
                />
              ) : <>
              {selectedServiceList && workspaceId && (
                <button type="button" aria-label={t("返回服务列表")}
                  onClick={() => useServiceListPanel.getState().showList(workspaceId, selectedServiceList.listId)}
                  className="mx-3 mt-2 inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 self-start rounded-md px-2 text-12 text-fg-muted transition-colors hover:bg-fg/[0.06] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent">
                  <ChevronLeft size={15} aria-hidden="true" />{t("返回服务列表")}
                </button>
              )}
              <ServiceDetailPane
                target={workspaceId ? serviceDetailTargetByWorkspace[workspaceId] : undefined}
                fallbackSessionId={sessionId}
                onReconnect={reconnect}
                onOpenRemotePath={(path) => {
                  const service = workspaceId ? serviceDetailTargetByWorkspace[workspaceId]?.service : undefined;
                  if (!service) return;
                  void openWorkspaceTarget({
                    kind: "directory",
                    path,
                    sessionId: sessionId || service.sessionId,
                    serverId: service.serverId,
                  }, { previewFile: true });
                }}
                onOpenLogs={(source) => {
                  if (!workspaceId) return;
                  setLogSource(workspaceId, source);
                  openPaneTab("logs");
                }}
                onAskServiceIntent={askServiceIntent}
              />
              </>
            }
          />
        )}
        </div>
        </div>
      </div>

      {chatSearchOpen && (
        <ChatSearch
          entries={workspaceEntries}
          currentId={workspaceId}
          onClose={() => setChatSearchOpen(false)}
          onOpen={(id, messageId) => {
            setChatSearchOpen(false);
            setHistoryOpen(false);
            setSidebarPreview(false);
            composerFocusOnReturn.current = null;
            setMainView(null);
            setAttentionRequest(null);
            openWorkspace(id);
            if (useExtremeStore.getState().paneView === "expanded") setPaneView("split");
            setHistoryFocus(messageId ? {
              workspaceId: id, messageId, nonce: ++historyLocateNonceRef.current,
            } : null);
          }}
        />
      )}
      {/* 任务历史与统一文件预览：都是浮层，挂在最外层，切面板不会把它们带走。 */}
      <TaskHistoryPanel
        open={historyOpen}
        onClose={() => setHistoryOpen(false)}
        onPreview={openArtifact}
        onOpenWorkspace={(id) => {
          setHistoryOpen(false);
          setMainView(null);
          openWorkspace(id);
        }}
        onOpenTask={(id, taskId) => {
          setHistoryOpen(false);
          setMainView(null);
          openWorkspace(id);
          // 切过去之后统一由定位 effect 挂载并滚到消息，同时同步右栏到这次历史执行。
          historyLocateNonceRef.current += 1;
          setHistoryFocus({
            workspaceId: id,
            taskId,
            nonce: historyLocateNonceRef.current,
          });
        }}
        onResumeTask={(task, extraInstruction) => {
          setHistoryOpen(false);
          setMainView(null);
          return resumeTask(task, extraInstruction);
        }}
        onFollowUpTask={(task, instruction) => {
          setHistoryOpen(false);
          setMainView(null);
          return followUpTask(task, instruction);
        }}
      />
      {filePreview && (
        <FilePreviewModal source={filePreview} onClose={() => setFilePreview(null)} />
      )}
    </div>
    </AutomationChatContext.Provider>
    </DatabaseContext.Provider>
    </ConfigProvider>
  );
}
