import {
  Suspense,
  lazy,
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
} from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowUpDown,
  ChevronLeft,
  ClipboardCopy,
  CornerDownLeft,
  Copy,
  Download,
  Eye,
  FilePlus2,
  FolderPlus,
  Loader2,
  MoreHorizontal,
  Pause,
  Server as ServerIcon,
  Pencil,
  RefreshCw,
  Sparkles,
  Trash2,
  Upload,
} from "@/components/icons";
import { ContextMenu, useContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ErrorState } from "@/components/ui/error-state";
import { LoadingState } from "@/components/ui/loading";
import { modalZIndex } from "@/components/ui/overlay";
import { pushErrorToast } from "@/components/ui/toast";
import { VscodeLogoIcon } from "@/components/ui/vscode-logo-icon";
import { useInspectionMode } from "@/stores/inspection-store";
import { comboFromKey, useShortcutBindings } from "@/stores/shortcut-store";
import { opsApi, TRANSFER_EVENT, type TransferTask, type RemoteFileEntry } from "@/api/ops-api";
import type { EditorSyncEventPayload } from "@/api/types/editor-sync";
import { editorSyncEvent } from "@/lib/events";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { fileKind, isEditableKind } from "@/lib/file-kind";
import { copyTextWithFeedback as copyText } from "@/lib/clipboard-feedback";
import { cn } from "@/lib/cn";
import { toAppError } from "@/lib/app-error";
import type { PreviewTarget } from "@/workbench/views/preview/FilePreviewModal";
import { useDirSizeStore } from "@/stores/dir-size-store";
import { activityLabel, useTransferStore, useTransferSync } from "@/stores/transfer-store";
import { FileRow } from "./FileRow";
import { NamePromptModal } from "./NamePromptModal";
import { PanelButton } from "./PanelButton";
import { TrashDialog } from "./TrashDialog";
import { TransferCenterPanel } from "./TransferCenterPanel";
import { useRemoteDirectory } from "./use-remote-directory";
import {
  AUTO_DIR_SIZE_LIMIT,
  hasUsableSize,
  useAutoDismiss,
  useDirSizeQueue,
  useDirSizeWatchdog,
  useTransientNotice,
} from "./use-dir-size-queue";
import {
  isEditableTarget,
  parentOf,
  validateName,
  type EditorTarget,
  type FilePanelFollow,
  type NameDialog,
} from "./utils";

const DEFAULT_WIDTH = 320;
const MIN_WIDTH = 240;
const MAX_WIDTH = 560;

/**
 * The editor (and its CodeMirror dependency tree) is code-split: it loads the
 * first time a text file is actually opened, never on app start.
 */
const FileEditorModal = lazy(() => import("@/workbench/views/FileEditorModal"));

/**
 * The universal preview (and its parsers) is code-split too: opening a text
 * file must not pull in the PDF renderer, and vice versa.
 */
const FilePreviewModal = lazy(() => import("@/workbench/views/preview/FilePreviewModal"));

/**
 * Loading scrim for a lazily imported overlay. Sits at the modal layer so it
 * never covers a confirmation dialog that opened above it.
 */
function LazyOverlayFallback() {
  return (
    <div
      className="fixed inset-0 flex items-center justify-center bg-black/40"
      style={{ zIndex: modalZIndex(1) }}
    >
      <LoadingState />
    </div>
  );
}

export interface RemoteFilePanelProps {
  /** Owning SSH session. Each session opens its own SFTP client. */
  sessionId: string;
  connected: boolean;
  /**
   * Terminal follow state: bumped on every `cd` typed in the paired terminal,
   * carrying the **absolute path the terminal resolved** for it.
   */
  follow: FilePanelFollow;
  /**
   * 挂载时直接落地的路径（P3 项目发现的"查看项目文件"）。与 `reveal` 的区别：
   * 这是**首次打开**的位置，放在这里才不会和"打开 home 目录"的初始化逻辑
   * 抢着写导航栈（两者都是异步的，谁后完成谁生效）。
   */
  initialPath?: string;
  /**
   * 后续跳转请求：`path` 可以是目录也可以是文件。目录直接打开；文件则打开
   * 其所在目录并**选中**它，让"查看 docker-compose.yml / nginx.conf"这类
   * 入口一步到位。`nonce` 变化即触发（同一个路径可能被重复请求）。
   */
  reveal?: { nonce: number; path: string };
  /**
   * 右键「添加到对话」：把这一行交给上层（超能模式会把它挂成远程附件）。
   * 普通终端不传，菜单里就没有这一项。
   */
  onAddToChat?: (entry: RemoteFileEntry) => void;
  /**
   * 嵌入模式：由父容器（如极核右栏）负责宽度与拖拽。
   *
   * 此时面板铺满父容器、隐藏自己的拖拽手柄和身份条，避免父栏已经拖宽、
   * 内部却还停在 320px 露出空白；独立使用时行为不变。
   */
  embedded?: boolean;
  /** 当前目录变化（上层按对话记住，右栏重新打开时恢复）。 */
  onPathChange?: (path: string) => void;
  onClose: () => void;
}

/**
 * 工具栏上的传输入口：活动数量 + 汇总百分比（`2 · 46%`）。
 *
 * 单独成组件的唯一原因：`transfer-progress` 每 250ms 一条，订阅必须停在
 * 这一层 —— 放在 `RemoteFilePanel` 里会让整个文件列表跟着进度重渲染。
 */
function TransferEntry({ sessionId, onOpen }: { sessionId: string; onOpen: () => void }) {
  const { t } = useTranslation();
  useTransferSync();
  const label = useTransferStore((state) => activityLabel(state.tasks, sessionId));
  return (
    <button
      type="button"
      aria-label={label ? t("Transfers · {{label}}", { label }) : t("Transfers")}
      title={label ? t("Transfers · {{label}}", { label }) : t("Transfers")}
      onClick={onOpen}
      className={cn(
        "flex h-6 shrink-0 items-center gap-1 rounded-[6px] px-1.5 text-10",
        label
          ? "bg-accent/12 text-accent hover:bg-accent/20"
          : "text-fg-muted hover:bg-surface-hover hover:text-fg",
      )}
    >
      <ArrowUpDown size={13} strokeWidth={1.75} />
      {label && <span className="tabular-nums">{label}</span>}
    </button>
  );
}

/**
 * Remote file panel backed by SFTP.
 *
 * Directory listing and navigation, drag & drop and picker uploads, delete /
 * rename / copy / new folder / new file, on-demand directory sizes (via the
 * `dirsize` module, because SFTP cannot report folder content sizes), and
 * double-click editing of text/code files (SQL, conf, JS, Java, …) with
 * syntax highlighting.
 */
function RemoteFilePanelImpl({
  sessionId,
  connected,
  follow,
  initialPath,
  reveal,
  onAddToChat,
  embedded = false,
  onPathChange,
  onClose,
}: RemoteFilePanelProps) {
  const { t } = useTranslation();
  const [width, setWidth] = useState(DEFAULT_WIDTH);
  /** Canonical navigation history: back/forward + current location. */
  const [selected, setSelected] = useState<string | null>(null);
  const menu = useContextMenu();
  const [nameDialog, setNameDialog] = useState<(NameDialog & { directory: string }) | null>(null);
  /**
   * 就地重命名状态：只记路径与进入编辑时的文件名，输入框长在那一行里
   * （像资源管理器那样），不再弹 Modal。
   */
  const [renaming, setRenaming] = useState<{ path: string; name: string } | null>(null);
  const [editor, setEditor] = useState<EditorTarget | null>(null);
  const [preview, setPreview] = useState<PreviewTarget | null>(null);
  // Non-blocking notice (used for unsupported types) — auto-dismisses after 4s.
  const [notice, setNotice] = useTransientNotice();
  /** 提示的语气：操作失败要红，别把错误混在灰色说明里。 */
  const [noticeTone, setNoticeTone] = useState<"info" | "danger">("info");
  const showNotice = useCallback(
    (message: string, tone: "info" | "danger" = "info") => {
      setNoticeTone(tone);
      setNotice(message);
    },
    [setNotice],
  );
  const [dragging, setDraggingState] = useState(false);
  const [uploadNotice, setUploadNotice] = useState<string | null>(null);
  const [transferOpen, setTransferOpen] = useState(false);
  /** 巡检模式（只读）：所有写入口都要过它。 */
  const inspection = useInspectionMode();
  /** 文件面板的键位也走可自定义的绑定表。 */
  const shortcutKeys = useShortcutBindings();

  /**
   * 巡检模式的统一闸门：写操作先过这里，并说清为什么没执行。
   * 只挡客户端入口 —— 自由终端里照样能 `rm`，所以 UI 文案不承诺"安全"。
   */
  const blockedByInspection = useCallback((): boolean => {
    if (!inspection) return false;
    showNotice(t("Inspection mode: changes are disabled"), "danger");
    return true;
  }, [inspection, showNotice, t]);

  /**
   * `over` fires on every mouse move while dragging. Writing the highlight
   * through a ref keeps that from turning into a setState — and a full
   * re-render of the file list — dozens of times per second.
   */
  const draggingRef = useRef(false);
  const setDragging = useCallback((next: boolean) => {
    if (draggingRef.current === next) return;
    draggingRef.current = next;
    setDraggingState(next);
  }, []);

  const onListed = useCallback((items: RemoteFileEntry[], nextSelection?: string | null) => {
    const paths = new Set(items.map(entry => entry.path));
    setSelected(current => {
      const candidate = nextSelection === undefined ? current : nextSelection;
      return candidate && paths.has(candidate) ? candidate : null;
    });
    setRenaming(current => current && paths.has(current.path) ? current : null);
  }, []);
  const { cwd, entries, status, run: load, refresh: refreshDirectory, refreshChanged } =
    useRemoteDirectory(sessionId, connected, initialPath, onListed);
  // 只上报已落地的目录，不跟随输入中的地址栏草稿。
  useEffect(() => {
    if (cwd) onPathChange?.(cwd);
  }, [cwd, onPathChange]);
  const selectedEntry = entries.find((entry) => entry.path === selected) ?? null;

  /**
   * 地址栏：`null` = 不在编辑（显示当前目录）。聚焦后变成可编辑输入框，
   * 回车跳转、Esc 放弃 —— 和 Windows 资源管理器的地址栏同一个用法。
   */
  const [pathDraft, setPathDraft] = useState<string | null>(null);
  const pathInputRef = useRef<HTMLInputElement>(null);
  /** 工具栏「⋯」的菜单（与行右键菜单各自独立，全局仍只允许一个可见）。 */
  const toolMenu = useContextMenu();

  const followNonce = follow.nonce;
  const followPath = follow.path;
  useEffect(() => {
    if (connected && followNonce !== 0 && followPath) void load(followPath);
  }, [connected, followNonce, followPath, load]);

  const revealNonce = reveal?.nonce ?? 0;
  const revealPath = reveal?.path;
  useEffect(() => {
    if (!connected || revealNonce === 0 || !revealPath) return;
    if (revealNonce === 1 && initialPath === revealPath) return;
    void load(revealPath, { resolve: true });
  }, [connected, initialPath, load, revealNonce, revealPath]);

  const navigate = useCallback((path: string) => {
    setRenaming(null);
    void load(path);
  }, [load]);

  const goUp = () => {
    if (cwd && cwd !== "/") navigate(parentOf(cwd));
  };

  const refresh = () => {
    if (cwd) void refreshDirectory(cwd);
    else void load(null);
  };

  const commitPath = useCallback((draft: string) => {
    const raw = draft.trim();
    setPathDraft(null);
    if (!raw) return;
    const target = raw.startsWith("/") ? raw : `${cwd === "/" ? "" : cwd ?? ""}/${raw}`;
    if (target !== cwd) void load(target, { resolve: true });
  }, [cwd, load]);

  const openEntry = useCallback(
    (entry: RemoteFileEntry) => {
      if (entry.kind === "directory") {
        navigate(entry.path);
        return;
      }
      // Text/code files open straight in the editor — editing is the useful
      // action there. Everything else goes to the preview, which renders what
      // it can and explains what it cannot.
      if (isEditableKind(entry)) {
        setEditor({ path: entry.path, name: entry.name, language: fileKind(entry).language });
        return;
      }
      setPreview({ path: entry.path, name: entry.name, size: entry.size });
    },
    [navigate],
  );

  // -- file operations -------------------------------------------------------

  const runAndRefresh = useCallback(
    (action: () => Promise<unknown>, path = cwd) => {
      void action()
        .then(() => { if (path) return refreshDirectory(path); })
        .catch((cause) => pushErrorToast(cause, { title: t("Operation failed"), persist: false }));
    },
    [cwd, refreshDirectory, t],
  );

  const refreshSilently = useCallback(() => {
    if (cwd) void refreshDirectory(cwd);
  }, [cwd, refreshDirectory]);

  // A transfer can complete after the upload picker or transfer dialog closes.
  useEffect(() => {
    if (!connected) return;
    let disposed = false;
    let timer: number | undefined;
    const folders = new Set<string>();
    const unlisten = listen<TransferTask>(TRANSFER_EVENT, ({ payload }) => {
      if (disposed || payload.session_id !== sessionId ||
          payload.kind !== "upload" || payload.state !== "completed") return;
      folders.add(parentOf(payload.target));
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        refreshChanged(folders);
        folders.clear();
      }, 120);
    });
    void unlisten.catch(() => undefined);
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      void unlisten.then(stop => stop()).catch(() => undefined);
    };
  }, [connected, refreshChanged, sessionId]);

  const [deleteTarget, setDeleteTarget] = useState<RemoteFileEntry | null>(null);
  /** 永久删除（跳过回收站）：必须由用户显式选择，绝不作为删除的回退。 */
  const [purgeTarget, setPurgeTarget] = useState<RemoteFileEntry | null>(null);
  const [trashOpen, setTrashOpen] = useState(false);

  const removeEntry = (entry: RemoteFileEntry) => {
    if (blockedByInspection()) return;
    setDeleteTarget(entry);
  };

  /**
   * Saves a remote file to a local path picked in the native save dialog.
   * Streaming happens in the backend, so a multi-GB file never lands in the
   * WebView's memory.
   */
  const downloadEntry = async (entry: RemoteFileEntry) => {
    try {
      const { save } = await import("@tauri-apps/plugin-dialog");
      const destination = await save({ title: t("Download {{name}}", { name: entry.name }), defaultPath: entry.name });
      if (!destination) return;
      // 任务化：立刻返回，进度在传输入口看；同名默认重命名，不静默覆盖本地文件。
      const task = await opsApi.transferDownload(sessionId, entry.path, destination, "rename");
      useTransferStore.getState().applyRemote(task);
      setNotice(t("Download queued: {{name}}", { name: entry.name }));
    } catch (cause) {
      pushErrorToast(cause, { title: t("Download failed"), persist: false });
    }
  };

  /**
   * Open a remote folder in the user's VSCode via Remote-SSH. The backend
   * registers (or reuses) a marked Host in ~/.ssh/config and spawns `code`;
   * VSCode then talks to the server itself, so the folder is live. Only
   * saved servers qualify (a stable alias needs a stable server), and
   * ProxyJump chains are refused server-side — hidden here.
   */
  const savedServerId = useSessionStore((state) => state.sessions[sessionId]?.serverId);
  const usesJumpHost = useDomainStore((state) =>
    savedServerId ? state.servers.find((server) => server.id === savedServerId)?.proxy_jump_id != null : false,
  );
  /** 面板顶部固定的身份条：文件名再像，也不能搞错自己在哪台机器上。 */
  const server = useDomainStore((state) =>
    savedServerId ? state.servers.find((item) => item.id === savedServerId) ?? null : null,
  );
  const canOpenInVscode = Boolean(savedServerId) && !usesJumpHost;

  const openInVscode = async (path: string) => {
    if (!savedServerId) return;
    try {
      await opsApi.vscodeOpenRemoteFolder(savedServerId, path);
    } catch (cause) {
      pushErrorToast(cause, { title: t("Could not open in VSCode"), persist: false });
    }
  };

  /**
   * 本地编辑器同步（editor_sync）：远程文件副本下载到本地工作区，用本机
   * VSCode 打开，之后每次保存自动 SFTP 回传。与文件夹的 Remote-SSH 模式
   * 互补——这里走的是本面板自己的 SSH 连接，quick target 也能用。
   * 探测本机是否装了 VSCode（挂载时一次）；没装就不显示入口。
   */
  const [vscodeEditor, setVscodeEditor] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void opsApi
      .editorListAvailable()
      .then((editors) => {
        if (!cancelled) {
          setVscodeEditor(editors.some((editor) => editor.id === "vscode" && editor.available));
        }
      })
      .catch(() => {
        /* 探测失败：视为未安装，不显示入口 */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const openInVscodeEditor = async (entry: RemoteFileEntry) => {
    try {
      // 同一文件重复右键时不建第二个会话（第二份本地副本会互相覆盖）。
      const sessions = await opsApi.editorSyncList(sessionId);
      if (
        sessions.some(
          (sync) =>
            sync.remotePath === entry.path && (sync.status === "starting" || sync.status === "active"),
        )
      ) {
        setNotice(t("Already open in VSCode"));
        return;
      }
      await opsApi.editorSyncOpen(sessionId, entry.path, "vscode");
      setNotice(
        t("Opened {{name}} in VSCode — saving syncs back to the server", { name: entry.name }),
      );
    } catch (cause) {
      pushErrorToast(cause, { title: t("Could not open in VSCode"), persist: false });
    }
  };

  // 保存回传失败必须可见（status=error 持续到下一次保存成功）。
  useEffect(() => {
    if (!connected) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void listen<EditorSyncEventPayload>(editorSyncEvent, (event) => {
      const { session } = event.payload;
      if (session.sessionId !== sessionId || session.status !== "error") return;
      setNotice(
        t("Save sync failed: {{message}}", { message: session.message ?? "" }),
      );
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [connected, sessionId, t]);

  /**
   * 删除后清掉指向该文件的状态。
   * 不清的话，重新创建同名文件时新行会命中旧的 `selected` / `renaming`，
   * 表现为"整行一直选中、单击没反应"或"直接变成重命名输入框、打不开"。
   */
  const forgetEntryState = (path: string) => {
    setSelected((current) => (current === path ? null : current));
    setRenaming((current) => (current?.path === path ? null : current));
  };

  const confirmRemove = () => {
    if (!deleteTarget || blockedByInspection()) return;
    const target = deleteTarget;
    setDeleteTarget(null);
    forgetEntryState(target.path);
    // 删除 = 移入服务器回收区。移不过去（跨文件系统 / 无权限）时如实报错，
    // **不会**偷偷改成永久删除 —— 那正是"以为能恢复、其实已经没了"的来源。
    runAndRefresh(() => opsApi.trashMove(sessionId, target.path));
  };

  const confirmPurge = () => {
    if (!purgeTarget || blockedByInspection()) return;
    const target = purgeTarget;
    setPurgeTarget(null);
    forgetEntryState(target.path);
    runAndRefresh(() => opsApi.sftpRemove(sessionId, target.path));
  };

  /** 进入就地重命名：选中该行，名字输入框会出现在行内。 */
  const renameEntry = (entry: RemoteFileEntry) => {
    if (blockedByInspection()) return;
    setSelected(entry.path);
    setRenaming({ path: entry.path, name: entry.name });
  };

  const cancelRename = useCallback(() => setRenaming(null), []);

  /**
   * 提交就地重命名。返回 `false` 表示名字不合法 —— 行内输入框会留在编辑态，
   * 用户可以直接改，而不是把刚打的字丢掉。
   */
  const submitRename = useCallback(
    (entry: RemoteFileEntry, name: string): boolean => {
      const trimmed = name.trim();
      if (trimmed === entry.name) {
        // 没改名：当成取消，不发无意义的 SFTP 请求。
        setRenaming(null);
        return true;
      }
      // `validateName` 返回的已经是翻译好的文案，这里不再包一层 t()。
      const error = validateName(trimmed);
      if (error) {
        setNotice(error);
        return false;
      }
      setRenaming(null);
      const parent = parentOf(entry.path);
      void opsApi.sftpRename(sessionId, entry.path, trimmed)
        .then(path => refreshDirectory(parent, path))
        .catch(cause => pushErrorToast(cause, { title: t("Operation failed"), persist: false }));
      return true;
    },
    [refreshDirectory, sessionId, setNotice, t],
  );

  const copyEntry = (entry: RemoteFileEntry) => {
    if (blockedByInspection()) return;
    const dot = entry.name.lastIndexOf(".");
    // 建议副本名是数据（会创建的文件名），扩展名只是纯数据拼接；" - 副本"
    // 这段建议文案本身走插值 key。
    const stem = dot > 0 ? entry.name.slice(0, dot) : entry.name;
    const extension = dot > 0 ? entry.name.slice(dot) : "";
    const suggested = `${t("{{name}} - Copy", { name: stem })}${extension}`;
    setNameDialog({
      directory: parentOf(entry.path),
      title: "Create a copy",
      label: "Copy name",
      initial: suggested,
      submitLabel: "Create a copy",
      validate: validateName,
      onConfirm: (name) => opsApi.sftpCopy(sessionId, entry.path, name),
    });
  };

  const createFolder = () => {
    if (!cwd || blockedByInspection()) return;
    setNameDialog({
      directory: cwd,
      title: "New folder",
      label: "Folder name",
      initial: t("New folder"),
      submitLabel: "Create",
      validate: validateName,
      onConfirm: (name) => opsApi.sftpMkdir(sessionId, `${cwd === "/" ? "" : cwd}/${name}`),
    });
  };

  const createFile = () => {
    if (!cwd || blockedByInspection()) return;
    setNameDialog({
      directory: cwd,
      title: "New file",
      label: "File name",
      initial: t("New file.txt"),
      submitLabel: "Create",
      validate: validateName,
      onConfirm: (name) => opsApi.sftpTouch(sessionId, `${cwd === "/" ? "" : cwd}/${name}`),
    });
  };

  const uploadFiles = useCallback(
    async (paths: string[]) => {
      if (!cwd || paths.length === 0) return;
      if (blockedByInspection()) return;
      setUploadNotice(null);
      try {
        // 任务化：入队后立刻返回，面板不再干等整个传输。
        // 同名默认重命名（不静默覆盖服务器上的文件）。
        const tasks = await opsApi.transferUpload(sessionId, paths, cwd, "rename");
        // 入队回执直接进共享状态：不等事件，入口角标立刻有数。
        for (const task of tasks) useTransferStore.getState().applyRemote(task);
        const skipped = tasks.filter((task) => task.state === "skipped").length;
        const queued = tasks.length - skipped;
        setUploadNotice(
          skipped > 0
            ? t("{{count}} queued, {{skipped}} skipped (already exist)", { count: queued, skipped })
            : t("{{count}} files queued for upload", { count: queued }),
        );
        // 刻意**不**自动展开面板：上传后用户还在当前目录继续操作，
        // 入口上的活动数量就是"已入队"的确认。
      } catch (cause) {
        pushErrorToast(cause, { title: t("Upload failed"), persist: false });
      }
    },
    [cwd, sessionId, t, blockedByInspection],
  );

  // The drag listener is registered once, so it calls through this ref rather
  // than closing over a directory that is about to change.
  const uploadRef = useRef(uploadFiles);
  uploadRef.current = uploadFiles;

  /** The panel element, used to hit-test OS drag events. */
  const panelRef = useRef<HTMLElement>(null);

  // Directory-size queue (max 2 concurrent) — logic lives in the hook.
  // 错误回调必须引用稳定：useDirSizeQueue 的监听器注册 effect 依赖它。
  const handleDirSizeError = useCallback((message: string) => {
    showNotice(message, "danger");
  }, [showNotice]);

  const { computeDirSize, dropQueued, releaseStale, requireDirSize, listenerReady } =
    useDirSizeQueue(sessionId, handleDirSizeError);

  /**
   * 每次列出目录就自动计算列表里每个子文件夹的大小，结果通过
   * `directory-size-update` 事件回填 store，行内直接渲染。
   *
   * - **必须等 `listenerReady`**：监听器未注册完成就启动计算，小目录的
   *   completed 事件会在事件到达前发出并丢失，行永远停在"排队中"。
   * - 后端按 (session, path) 缓存已完成结果：重复进入同一目录只会回放缓存，
   *   不会重复跑 `du`，这里跳过已完成的条目进一步省掉无谓 IPC。
   * - 真正的并发限制在 Rust 端（每会话 2 个），超出的任务报 `pending`，
   *   行内显示"排队中"。
   */
  /**
   * 当前目录里**已算出结果**的文件夹数量。
   *
   * 订阅它，是为了让自动统计变成"滚动窗口"而不是"只算前 12 个"：
   * 每完成一个，这个数就变，下面的 effect 重跑并补上下一个。
   * 50 个文件夹也会陆续算完，只是同时占用的任务数始终有上限。
   */
  const completedInView = useDirSizeStore((state) => {
    let count = 0;
    for (const entry of entries) {
      if (entry.kind !== "directory") continue;
      if (state.get(sessionId, entry.path)?.complete) count += 1;
    }
    return count;
  });

  useEffect(() => {
    if (!connected || !listenerReady) return;
    const current = new Set<string>();
    for (const entry of entries) {
      if (entry.kind === "directory") current.add(entry.path);
    }
    // **需求登记独立于是否启动任务**：已有缓存的目录也要登记，
    // 否则另一个面板离开目录时会把我们还需要的结果当成"没人要"取消掉。
    for (const path of current) requireDirSize(path);

    // 待发送：旧目录的项直接丢；在途/已完成：减需求，没人需要才真的取消。
    dropQueued((path) => current.has(path));
    releaseStale((path) => current.has(path));

    // 补到上限。只有**有数字的结果**才跳过；cancelled / timed_out / failed
    // 会重新入队（内部有退避，不会空转）。
    let scheduled = 0;
    for (const entry of entries) {
      if (entry.kind !== "directory") continue;
      if (scheduled >= AUTO_DIR_SIZE_LIMIT) break;
      const store = useDirSizeStore.getState();
      // 刷新/文件操作刚把这个目录标脏：必须带 force 重算，否则后端会回放旧数字。
      const stale = store.consumeStale(sessionId, entry.path);
      const cached = store.get(sessionId, entry.path);
      if (!stale && hasUsableSize(cached)) continue;
      // 排队中 / 计算中：已经占着名额，不重复提交。
      if (!stale && cached && !cached.complete) {
        scheduled += 1;
        continue;
      }
      // 没有状态，或"结束了但没结果"：入队。退避中的不占名额。
      if (computeDirSize(entry.path, stale)) scheduled += 1;
    }
  }, [
    connected,
    listenerReady,
    entries,
    sessionId,
    computeDirSize,
    dropQueued,
    releaseStale,
    completedInView,
  ]);

  // 低频兜底：事件是主通道；3 秒一次、单轮 ≤20 条的批量查询只捞丢失的事件。
  useDirSizeWatchdog({ connected, listenerReady, sessionId, entries });

  // Stale results for this session are cleared when the connection drops.
  useEffect(() => {
    if (!connected) useDirSizeStore.getState().forgetSession(sessionId);
  }, [connected, sessionId]);

  useAutoDismiss(uploadNotice, () => setUploadNotice(null), 4500);

  // Upload from a click: opens the OS file picker, because drag & drop is not
  // discoverable and does not work at all for keyboard-only users. The native
  // dialog returns absolute local paths — exactly what `sftp_upload` wants.
  const [picking, setPicking] = useState(false);
  const pickFilesToUpload = useCallback(async () => {
    if (!cwd || picking) return;
    setPicking(true);
    try {
      const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
      const chosen = await openDialog({
        multiple: true,
        directory: false,
        title: t("Upload to {{path}}", { path: cwd }),
      });
      if (!chosen) return; // cancelled
      const paths = Array.isArray(chosen) ? chosen : [chosen];
      if (paths.length === 0) return;
      await uploadFiles(paths);
    } catch (cause) {
      pushErrorToast(cause, { title: t("Upload failed") });
    } finally {
      setPicking(false);
    }
  }, [cwd, picking, uploadFiles, t]);

  // Drag & drop from the local machine. Tauri intercepts the OS drop and hands
  // over absolute paths; DOM drop events would only give opaque File objects.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    void (async () => {
      const [{ getCurrentWebview }, { getCurrentWindow }] = await Promise.all([
        import("@tauri-apps/api/webview"),
        import("@tauri-apps/api/window"),
      ]);
      if (cancelled) return;
      // `over` reports physical pixels; the panel is measured in CSS pixels.
      const scale = await getCurrentWindow().scaleFactor();
      if (cancelled) return;

      const el = panelRef.current;
      // The event goes to the whole webview, so hit-test it: dragging over the
      // terminal or another pane must not highlight this panel and must not
      // upload into its directory.
      const hit = (position: { x: number; y: number }) => {
        if (!el) return false;
        const rect = el.getBoundingClientRect();
        const x = position.x / scale;
        const y = position.y / scale;
        return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
      };

      const handler = await getCurrentWebview().onDragDropEvent((event) => {
        if (cancelled) return;
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setDragging(hit(payload.position));
        } else if (payload.type === "leave") {
          setDragging(false);
        } else if (payload.type === "drop") {
          setDragging(false);
          if (hit(payload.position)) void uploadRef.current(payload.paths);
        }
      });
      if (cancelled) handler();
      else unlisten = handler;
    })().catch(() => {
      // 非 Tauri 环境 / 平台不支持拖放：只是没有拖入能力，不该冒未处理异常。
    });

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [setDragging]);

  // -- interactions ----------------------------------------------------------

  const startDrag = (event: React.PointerEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = width;
    const onMove = (move: PointerEvent) => {
      const next = startWidth - (move.clientX - startX);
      setWidth(Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, next)));
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    // 焦点在编辑框 / 代码编辑器里：按键归它们。不放行的话 Backspace 删不了字，
    // 还会把面板退回上一级 —— 看起来就是"编辑时按退格在回退"。
    if (isEditableTarget(event.target)) return;
    const combo = comboFromKey(event);
    if (!combo) return;
    if (combo === shortcutKeys.file_up) {
      event.preventDefault();
      goUp();
      return;
    }
    if (!selectedEntry) return;
    if (combo === shortcutKeys.file_open) {
      event.preventDefault();
      openEntry(selectedEntry);
    } else if (combo === shortcutKeys.file_rename) {
      event.preventDefault();
      renameEntry(selectedEntry);
    } else if (combo === shortcutKeys.file_delete) {
      event.preventDefault();
      removeEntry(selectedEntry);
    }
  };

  /**
   * The row currently being right-clicked. The menu factory is created once
   * per render but only reads this at click time, so it stays stable.
   */
  const contextTargetRef = useRef<RemoteFileEntry | null>(null);

  // 菜单 label 在右键回调（事件期）里用当前语言即时求值，无需存 key。
  const entryMenu = menu.onContextMenu(() => {
    const entry = contextTargetRef.current;
    if (!entry) return [];
    const isDir = entry.kind === "directory";
    const items: import("@/components/ui/context-menu").ContextMenuItem[] = [
      { id: "open", label: t("Open"), icon: CornerDownLeft, onSelect: () => openEntry(entry) },
    ];
    // 超能模式的入口：把服务器文件挂到对话里（AI 按绝对路径读写）。
    if (onAddToChat) {
      items.push({
        id: "add-to-chat",
        label: t("添加到对话"),
        icon: Sparkles,
        onSelect: () => onAddToChat(entry),
      });
    }
    if (!isDir) {
      items.push(
        {
          id: "preview",
          label: t("Preview"),
          icon: Eye,
          onSelect: () => setPreview({ path: entry.path, name: entry.name, size: entry.size }),
        },
        // 本机装了 VSCode 才显示（单文件编辑同步模式）。
        ...(vscodeEditor
          ? [
              {
                id: "vscode-file",
                label: t("Open in VSCode"),
                icon: VscodeLogoIcon,
                onSelect: () => void openInVscodeEditor(entry),
              },
            ]
          : []),
        {
          id: "download",
          label: t("Download to local…"),
          icon: Download,
          onSelect: () => void downloadEntry(entry),
        },
      );
    } else if (canOpenInVscode) {
      // Folders only: Remote-SSH opens a workspace root. Quick targets and
      // ProxyJump servers have no stably registrable host, so no item at all.
      items.push({
        id: "vscode",
        label: t("Open in VSCode"),
        icon: VscodeLogoIcon,
        onSelect: () => void openInVscode(entry.path),
      });
    }
    items.push({ id: "sep1", separator: true });
    return [
      ...items,
      {
        id: "rename",
        label: t("Rename"),
        icon: Pencil,
        hint: "F2",
        disabled: inspection,
        onSelect: () => renameEntry(entry),
      },
      {
        id: "duplicate",
        label: t("Create a copy"),
        icon: Copy,
        disabled: inspection,
        onSelect: () => copyEntry(entry),
      },
      {
        id: "copy-path",
        label: t("Copy full path"),
        icon: ClipboardCopy,
        onSelect: () => void copyText(entry.path),
      },
      {
        id: "copy-name",
        label: t("Copy file name"),
        icon: ClipboardCopy,
        onSelect: () => void copyText(entry.name),
      },
      { id: "sep2", separator: true },
      {
        id: "delete",
        label: t("Move to recycle bin"),
        icon: Trash2,
        hint: "Delete",
        disabled: inspection,
        onSelect: () => removeEntry(entry),
      },
      {
        id: "purge",
        label: t("Delete permanently…"),
        icon: Trash2,
        danger: true,
        disabled: inspection,
        onSelect: () => setPurgeTarget(entry),
      },
    ];
  });

  const backgroundMenu = menu.onContextMenu(() => {
    // No row is the subject of a background menu.
    contextTargetRef.current = null;
    return [
      {
        id: "upload",
        label: t("Upload files…"),
        icon: Upload,
        disabled: !cwd || picking,
        onSelect: () => void pickFilesToUpload(),
      },
      { id: "sep1", separator: true },
      { id: "mkdir", label: t("New folder"), icon: FolderPlus, disabled: !cwd, onSelect: createFolder },
      { id: "touch", label: t("New file"), icon: FilePlus2, disabled: !cwd, onSelect: createFile },
      { id: "sep2", separator: true },
      { id: "refresh", label: t("Refresh"), icon: RefreshCw, disabled: !cwd, onSelect: refresh },
    ];
  });

  // Kept in refs so the callbacks handed to memoised rows never change.
  const entryMenuRef = useRef(entryMenu);
  entryMenuRef.current = entryMenu;

  const handleRowContextMenu = useCallback((event: ReactMouseEvent, entry: RemoteFileEntry) => {
    setSelected(entry.path);
    contextTargetRef.current = entry;
    entryMenuRef.current(event);
  }, []);

  const handleRowSelect = useCallback((entry: RemoteFileEntry) => setSelected(entry.path), []);

  const openEntryRef = useRef(openEntry);
  openEntryRef.current = openEntry;
  const handleRowOpen = useCallback((entry: RemoteFileEntry) => openEntryRef.current(entry), []);

  /**
   * 工具栏「⋯」菜单：上传 / 新建 / 刷新 / 折叠都收在这里，顶上只留地址栏。
   * 菜单项在渲染期构造，label 直接取当前语言。
   */
  const toolItems: ContextMenuItem[] = [
    {
      id: "upload",
      label: t("Upload files…"),
      icon: Upload,
      disabled: !cwd || picking || inspection,
      onSelect: () => void pickFilesToUpload(),
    },
    {
      id: "mkdir",
      label: t("New folder"),
      icon: FolderPlus,
      disabled: !cwd || inspection,
      onSelect: createFolder,
    },
    {
      id: "touch",
      label: t("New file"),
      icon: FilePlus2,
      disabled: !cwd || inspection,
      onSelect: createFile,
    },
    { id: "sep-tools", separator: true },
    { id: "refresh", label: t("Refresh"), icon: RefreshCw, disabled: !cwd, onSelect: refresh },
    {
      id: "transfers",
      label: t("Transfers"),
      icon: ArrowUpDown,
      onSelect: () => setTransferOpen(true),
    },
    { id: "trash", label: t("Recycle bin"), icon: Trash2, onSelect: () => setTrashOpen(true) },
    { id: "collapse", label: t("Collapse panel"), icon: Pause, onSelect: onClose },
  ];

  return (
    <aside
      ref={panelRef}
      className={
        embedded
          ? "relative flex h-full min-h-0 w-full min-w-0 flex-1 flex-col bg-surface-1"
          : "relative flex h-full min-h-0 shrink-0 flex-col border-l border-line-strong/45 bg-content"
      }
      style={embedded ? undefined : { width }}
      aria-label={t("Remote files")}
    >
      {/* 宽度由父栏统一管：嵌入时不画自己的拖拽手柄。 */}
      {!embedded && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label={t("Drag to resize")}
          className="page-resizer absolute inset-y-0 left-0 z-10 w-[5px] cursor-col-resize hover:bg-accent/40"
          onPointerDown={startDrag}
        />
      )}

      {/* 身份条：服务器与环境始终可见 —— 路径再像，也不能搞错在哪台机器上。 */}
      {/* 嵌入时顶部已经有一处服务器名，不再重复。 */}
      {!embedded && server && (
        <div className="flex h-7 shrink-0 items-center gap-1.5 bg-fg/[0.03] px-2 text-10">
          <ServerIcon size={11} className="shrink-0 text-fg-subtle" />
          <span
            className="min-w-0 truncate text-fg-muted"
            title={`${server.username}@${server.host}:${server.port}`}
          >
            {server.name}
          </span>
          <span className="ml-auto min-w-0 truncate font-mono text-fg-subtle" title={server.host}>
            {server.host}
          </span>
          {inspection && (
            <span className="shrink-0 rounded bg-warning/15 px-1.5 py-0.5 text-warning">
              {t("Read-only")}
            </span>
          )}
        </div>
      )}

      <div className="page-panel-header border-b border-line-strong/45 px-1.5">
        {/* 上一级与"返回"合并为一个：文件树里最常用的后退就是回父目录。 */}
        <PanelButton
          label="Go up"
          icon={ChevronLeft}
          disabled={!cwd || cwd === "/"}
          onClick={goUp}
        />
        <input
          ref={pathInputRef}
          value={pathDraft ?? cwd ?? ""}
          aria-label={t("Path")}
          spellCheck={false}
          placeholder={t("Disconnected")}
          onChange={(event) => setPathDraft(event.target.value)}
          onFocus={() => {
            setPathDraft(cwd ?? "");
            // 像地址栏那样整体选中：直接输入就替换整条路径。
            requestAnimationFrame(() => pathInputRef.current?.select());
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              const target = event.currentTarget;
              void commitPath(target.value);
              target.blur();
            } else if (event.key === "Escape") {
              event.preventDefault();
              setPathDraft(null);
              event.currentTarget.blur();
            }
          }}
          onBlur={() => setPathDraft(null)}
          className="h-[24px] min-w-0 flex-1 rounded-[8px] border-0 bg-transparent px-2 font-mono text-11 text-fg outline-none transition-colors hover:bg-fg/[0.06] focus:bg-fg/[0.06] focus:ring-2 focus:ring-accent/25"
        />
        {/* 传输入口：有任务时显示数量与简短进度，点开才展开面板。 */}
        <TransferEntry sessionId={sessionId} onOpen={() => setTransferOpen(true)} />
        <button
          type="button"
          aria-label={t("More actions")}
          title={t("More actions")}
          disabled={!cwd}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            // 菜单右对齐到按钮，并保证不跑出窗口左边。
            toolMenu.openAt(Math.max(8, rect.right - 184), rect.bottom + 4, toolItems);
          }}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] text-fg-muted hover:bg-surface-hover hover:text-fg disabled:pointer-events-none disabled:opacity-40"
        >
          <MoreHorizontal size={14} strokeWidth={1.75} />
        </button>
      </div>

      {/*
       * 选中项的操作条已移除（用户裁决）：同一组动作右键菜单里全都有，
       * 选中就把工具栏顶下去一行，反而让列表跟着"跳"。键盘（F2 / Delete /
       * Enter）仍然作用于当前选中项。
       */}

      {/* 提示固定在列表上方：列表滚到哪儿都看得见（地址栏输错路径要靠它）。 */}
      {notice && (
        <div
          className={cn(
            "shrink-0 px-3 py-2 text-11",
            noticeTone === "danger"
              ? "bg-danger/10 text-danger"
              : "bg-surface-2/70 text-fg-muted",
          )}
        >
          {notice}
        </div>
      )}

      <div
        tabIndex={0}
        className="min-h-0 flex-1 overflow-y-auto outline-none"
        onKeyDown={onKeyDown}
        onContextMenu={backgroundMenu}
        onClick={(event) => {
          // Clicking empty space clears the selection (rows stop propagation).
          if (event.target === event.currentTarget) setSelected(null);
        }}
      >

        {uploadNotice && (
          <div className="flex items-center justify-between bg-success/10 px-3 py-2 text-11 text-success">
            <span>{uploadNotice}</span>
            <button type="button" className="text-success/70 hover:text-success" onClick={() => setUploadNotice(null)}>
              {t("Close")}
            </button>
          </div>
        )}

        {status.state === "loading" && (
          <div className="flex items-center gap-2 px-3 py-3 text-11 text-fg-subtle">
            <Loader2 size={13} className="animate-spin" />
            {t("Loading")}
          </div>
        )}

        {status.state === "empty" && (
          <p className="px-3 py-3 text-11 text-fg-subtle">{t("This folder is empty. Drop local files here to upload.")}</p>
        )}

        {status.state === "error" && embedded && (
          <div role="alert" className="flex flex-col items-center gap-1 px-4 py-8 text-center">
            <p className="text-12 font-medium text-fg-muted">{t("Could not read this folder")}</p>
            <p className="max-w-sm break-words text-11 leading-relaxed text-fg-subtle">
              {toAppError(status.error).message}
            </p>
          </div>
        )}

        {status.state === "error" && !embedded && (
          <ErrorState
            error={status.error}
            compact
            title={t("Could not read this folder")}
            onRetry={refresh}
            className="px-3 py-2"
          />
        )}

        {status.state === "disconnected" && (
          <div className={cn(
            "text-11 text-fg-subtle",
            embedded ? "px-4 py-8 text-center" : "flex items-center gap-2 px-3 py-3",
          )}>
            {!embedded && <Pause size={13} />}
            {t("Connection lost. File browsing is unavailable.")}
          </div>
        )}

        {status.state === "ready" && (
          <div>
            {entries.map((entry) => (
              <FileRow
                key={entry.path}
                sessionId={sessionId}
                entry={entry}
                selected={entry.path === selected}
                renaming={renaming?.path === entry.path}
                renameInitial={renaming?.path === entry.path ? renaming.name : ""}
                onRenameSubmit={submitRename}
                onRenameCancel={cancelRename}
                onSelect={handleRowSelect}
                onOpen={handleRowOpen}
                onContextMenu={handleRowContextMenu}
              />
            ))}
          </div>
        )}
      </div>

      {/* 传输中心停靠在面板底部：不遮罩、不抢焦点，打开时仍能继续浏览文件。 */}
      {transferOpen && (
        <TransferCenterPanel sessionId={sessionId} onClose={() => setTransferOpen(false)} />
      )}

      {/* Drop overlay lives outside the scroll container: inside it the
          highlight would scroll away with the file list and sit off-screen. */}
      {dragging && (
        <div className="pointer-events-none absolute inset-0 z-30 flex items-center justify-center p-2">
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 rounded-[12px] border-2 border-dashed border-accent bg-accent/10 backdrop-blur-[2px]">
            <div className="flex flex-col items-center gap-2 rounded-[10px] bg-surface-1/95 px-5 py-4 text-11 text-accent shadow-lg">
              <Upload size={20} />
              <span className="font-medium">{t("Drop to upload here")}</span>
              <span className="truncate text-fg-subtle">{cwd ?? ""}</span>
              <span className="text-fg-subtle">{t("Files and folders supported")}</span>
            </div>
          </div>
        </div>
      )}

      {/* <div className="flex h-6 shrink-0 items-center justify-between border-t border-line px-2 text-10 text-fg-subtle">
        <span className="truncate">{cwd ?? "—"}</span>
        <span className="shrink-0">SFTP</span>
      </div> */}

      {/* Names the row the menu applies to — set by the row's context handler
          and cleared by the background one. */}
      <ContextMenu {...menu.props} title={contextTargetRef.current?.name ?? undefined} />
      {/* 工具栏「⋯」：命令式打开，与行右键菜单共用一个全局可见槽位。 */}
      <ContextMenu {...toolMenu.props} />

      <ConfirmDialog
        open={deleteTarget !== null}
        title={t(deleteTarget?.kind === "directory" ? "Move folder to recycle bin" : "Move file to recycle bin")}
        description={
          deleteTarget?.kind === "directory"
            ? t(
                'Move folder "{{name}}" and everything inside to the recycle bin? You can restore it later.',
                { name: deleteTarget?.name ?? "" },
              )
            : t('Move file "{{name}}" to the recycle bin? You can restore it later.', {
                name: deleteTarget?.name ?? "",
              })
        }
        confirmLabel={t("Move to recycle bin")}
        onConfirm={confirmRemove}
        onCancel={() => setDeleteTarget(null)}
      />

      <ConfirmDialog
        open={purgeTarget !== null}
        danger
        title={t("Delete {{name}} permanently?", { name: purgeTarget?.name ?? "" })}
        description={t("This cannot be undone — no copy is kept in the recycle bin.")}
        confirmLabel={t("Delete permanently")}
        onConfirm={confirmPurge}
        onCancel={() => setPurgeTarget(null)}
      />

      <TrashDialog
        open={trashOpen}
        sessionId={sessionId}
        onClose={() => setTrashOpen(false)}
        onChanged={refreshSilently}
      />

      {nameDialog && (
        <NamePromptModal
          dialog={nameDialog}
          onClose={() => setNameDialog(null)}
          onSaved={() => {
            setNameDialog(null);
            // 新建 / 复制的文件直接出现在列表里，避免整块列表闪一次。
            void refreshDirectory(nameDialog.directory);
          }}
        />
      )}

      {editor && (
        <Suspense fallback={<LazyOverlayFallback />}>
          <FileEditorModal
            sessionId={sessionId}
            path={editor.path}
            name={editor.name}
            language={editor.language}
            onClose={() => setEditor(null)}
            onSaved={() => {
              // 保存只改文件内容与 mtime，列表原地更新即可。
              void refreshDirectory(parentOf(editor.path));
            }}
          />
        </Suspense>
      )}

      {preview && (
        <Suspense fallback={<LazyOverlayFallback />}>
          <FilePreviewModal
            sessionId={sessionId}
            target={preview}
            onClose={() => setPreview(null)}
            onEdit={(next) => {
              setPreview(null);
              setEditor({
                path: next.path,
                name: next.name,
                language: fileKind({ name: next.name, kind: "file" }).language,
              });
            }}
          />
        </Suspense>
      )}
    </aside>
  );
}

/**
 * 文件面板的整体渲染隔离。
 *
 * 它是 `TerminalView` 的子组件，而终端**每个按键**都会更新 draft 触发父组件
 * 重渲染。没有这层 memo，父组件每敲一个字，面板就要重跑一遍渲染函数
 * （包括对全部 `entries` 的遍历），这正是"同时开着文件面板时输入不跟手"的
 * 直接原因。
 *
 * 生效前提是 props 引用稳定 —— 调用方必须传 `useCallback` 包过的 `onClose`。
 * 面板内部从 zustand 读的数据变化时仍会正常重渲染（那是它自己的订阅）。
 */
export const RemoteFilePanel = memo(RemoteFilePanelImpl);
