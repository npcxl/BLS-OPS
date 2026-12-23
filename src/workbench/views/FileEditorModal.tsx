import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { History, Loader2, Save } from "@/components/icons";
import CodeMirror from "@uiw/react-codemirror";
import type { EditorView } from "@uiw/react-codemirror";
import { useFileSyntax } from "./use-file-syntax";
import { Button } from "@/components/ui/button";
import { CodeSearchBox } from "@/components/ui/code-search-box";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ErrorState } from "@/components/ui/error-state";
import { Modal } from "@/components/ui/modal";
import { useActionError } from "@/hooks/use-action-error";
import {
  opsApi,
  type EditorHistoryEntry,
  type RemoteFileVersion,
} from "@/api/ops-api";
import type { EditorLanguage } from "@/lib/file-kind";
import { formatSize } from "@/lib/format";
import { onMac } from "@/platform/macos/bridge";
import { isMacOS } from "@/lib/platform";
import { editorCursorTheme, useEditorTheme } from "@/lib/cm-theme";
import { opsSearch } from "@/lib/cm-search";
import { useActivityTicket } from "@/stores/activity-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useInspectionMode } from "@/stores/inspection-store";
import { comboFromKey } from "@/stores/shortcut-store";

/**
 * 编辑器里的保存 / 查找是**固定键位**，不进可自定义的绑定表。
 */
const SAVE_COMBO = "ctrl+s";
const FIND_COMBO = "ctrl+f";

/**
 * 固定引用的 basicSetup：内联对象字面量会导致 `@uiw/react-codemirror` 在每次
 * 按键（`onChange` 触发重渲染）时重建并重新配置全部 CodeMirror 扩展，造成明显输入卡顿。
 */
const EDITOR_BASIC_SETUP = {
  foldGutter: true,
  highlightActiveLine: true,
} as const;

/**
 * Read/edit modal for remote text files (phase 2 of the file panel).
 *
 * Content flows through SFTP read/write on the session's own connection; the
 * CodeMirror bundle is code-split — it only loads when an editor is opened.
 * Saving overwrites the remote file in place; nothing is cached locally.
 */
export default function FileEditorModal({
  sessionId,
  path,
  name,
  language,
  onClose,
  onSaved,
}: {
  sessionId: string;
  /** Absolute remote path. */
  path: string;
  name: string;
  language?: EditorLanguage;
  onClose: () => void;
  /** Called after a successful save so the listing can refresh. */
  onSaved: () => void;
}) {
  const [content, setContent] = useState<string | null>(null);
  // 以服务器确认的内容为基线。保存期间仍可输入，后续修改不能被标成已保存。
  const [baseline, setBaseline] = useState<{
    text: string;
    version: RemoteFileVersion;
    saved: boolean;
  } | null>(null);
  const dirty = content !== null && content !== baseline?.text;
  // 原始异常：读/存失败要带阶段、详情与重试；本地提示（二进制、巡检）也走同一条通道。
  const { error, fail, clear, retry } = useActionError();
  // Unsaved remote edits: an update restart would lose them, so they are
  // registered with the restart guard (P5.1).
  useActivityTicket("editor", dirty);
  const [saving, setSaving] = useState(false);
  /** 浮动搜索框开关（Ctrl+F）。 */
  const [searchOpen, setSearchOpen] = useState(false);
  /** 冲突状态：`current = null` 表示文件已被删除或不再可读。 */
  const [conflict, setConflict] = useState<{ current: RemoteFileVersion | null } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** 本机历史版本（保存前自动留存）。 */
  const [historyOpen, setHistoryOpen] = useState(false);
  const [history, setHistory] = useState<EditorHistoryEntry[] | null>(null);
  const {
    error: historyError,
    fail: failHistoryError,
    clear: clearHistoryError,
    retry: retryHistory,
  } = useActionError();
  const [historyBusy, setHistoryBusy] = useState(false);
  /** 有未保存修改时关闭：先确认，绝不静默丢掉编辑器里的内容。 */
  const [discardOpen, setDiscardOpen] = useState(false);
  const { t } = useTranslation();
  const tRef = useRef(t);
  tRef.current = t;
  const theme = useEditorTheme();
  const viewRef = useRef<EditorView | null>(null);
  // 巡检模式：可以看、可以搜，但不能写回。
  const inspection = useInspectionMode();
  const nativeSheet = onMac();
  const handleCreateEditor = useCallback((view: EditorView) => {
    viewRef.current = view;
  }, []);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const result = await opsApi.sftpReadFile(sessionId, path);
        if (cancelled) return;
        if (result.binary) {
          fail(tRef.current("This is a binary file and cannot be opened as text."));
          return;
        }
        setContent(result.content ?? "");
        setBaseline({ text: result.content ?? "", version: result.version, saved: false });
      } catch (cause) {
        if (!cancelled) fail(cause, () => void reload());
      }
    })();
    return () => {
      cancelled = true;
    };
    // 刻意不依赖 `t`：切换界面语言绝不能重新拉取文件覆盖未保存的编辑内容。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId, path]);

  const { syntax, picker } = useFileSyntax(path || name, baseline?.text ?? content ?? "", language);
  const extensions = useMemo(() => [opsSearch(), editorCursorTheme, ...syntax], [syntax]);

  /**
   * 这次保存属于哪条超能对话。
   *
   * 后端据此把变更记录挂到 workspace / server 上；独立远程面板里没有绑定，
   * 返回 `undefined` 即可（记录仍会生成，只是不在右栏里显示）。
   */
  const ownerOf = () => {
    const state = useExtremeStore.getState();
    const workspace = state.workspaces.find((entry) => entry.sessionId === sessionId);
    return workspace
      ? {
          workspaceId: workspace.id,
          server: workspace.server,
          serverId: workspace.serverId ?? null,
        }
      : undefined;
  };

  /**
   * 保存。`expected` 默认是最近一次读取或保存的版本；冲突后用户选择「覆盖」时传**当前**
   * 版本，这样若这期间又变了会再弹一次 —— 绝不静默盖掉别人的修改。
   */
  const save = async (expected?: RemoteFileVersion | null) => {
    if (content === null || saving) return;
    if (inspection) {
      fail(t("Inspection mode: saving is disabled."));
      return;
    }
    setSaving(true);
    clear();
    setNotice(null);
    try {
      const outcome = await opsApi.sftpSaveEditorFile(
        sessionId,
        path,
        content,
        expected === undefined ? baseline?.version : expected,
        // 归属：同一会话只属于一条对话；右栏按 workspaceId 筛得到这次保存。
        ownerOf(),
      );
      if (outcome.status === "saved") {
        setBaseline({ text: content, version: outcome.version, saved: true });
        setConflict(null);
        setHistory(null);
        onSaved();
        return;
      }
      setConflict({ current: outcome.current ?? null });
    } catch (cause) {
      fail(cause, () => void save(expected));
    } finally {
      setSaving(false);
    }
  };

  /** 重新加载：丢掉本地改动，换成服务器上的当前版本。 */
  const reload = async () => {
    setSaving(true);
    clear();
    try {
      const result = await opsApi.sftpReadFile(sessionId, path);
      if (result.binary) {
        fail(t("This is a binary file and cannot be opened as text."));
        return;
      }
      setContent(result.content ?? "");
      setBaseline({ text: result.content ?? "", version: result.version, saved: false });
      setConflict(null);
      setNotice(t("Reloaded the current version from the server."));
    } catch (cause) {
      fail(cause, () => void reload());
    } finally {
      setSaving(false);
    }
  };

  /** 另存为副本：不碰原文件，冲突时最安全的选择。 */
  const saveAsCopy = async () => {
    if (content === null || saving) return;
    setSaving(true);
    clear();
    try {
      const stamp = new Date().toISOString().replace(/[-:T.Z]/g, "").slice(0, 14);
      const target = `${path}.bls-conflict-${stamp}`;
      const outcome = await opsApi.sftpSaveEditorFile(sessionId, target, content, null);
      if (outcome.status === "saved") {
        setConflict(null);
        setNotice(t("Saved as {{path}}. The original file was left untouched.", { path: target }));
        onSaved();
      } else {
        fail(t("The copy target changed too. Try again."));
      }
    } catch (cause) {
      fail(cause, () => void saveAsCopy());
    } finally {
      setSaving(false);
    }
  };

  const openHistory = async () => {
    setHistoryOpen(true);
    clearHistoryError();
    if (history !== null) return;
    setHistoryBusy(true);
    try {
      setHistory(await opsApi.editorHistoryList(path));
    } catch (cause) {
      failHistoryError(cause, () => void openHistory());
    } finally {
      setHistoryBusy(false);
    }
  };

  /** 把历史版本载入编辑器；是否写回由用户再点保存决定。 */
  const loadHistory = async (id: string) => {
    setHistoryBusy(true);
    clearHistoryError();
    try {
      const text = await opsApi.editorHistoryRead(path, id);
      setContent(text);
      setHistoryOpen(false);
      setNotice(t("Loaded a historical version into the editor. Save to write it back."));
    } catch (cause) {
      failHistoryError(cause, () => void loadHistory(id));
    } finally {
      setHistoryBusy(false);
    }
  };

  return (
    <Modal
      open
      busy={saving}
      filePanel
      size="xl"
      title={name}
      description={path}
      onClose={() => {
        if (saving) return;
        if (dirty) setDiscardOpen(true);
        else onClose();
      }}
      footer={
        <>
          <span className="shrink-0 text-11 tabular-nums text-fg-subtle">
            {baseline && formatSize(baseline.version.size)}
            <span role="status">
              {dirty ? ` · ${t("Unsaved")}` : baseline?.saved && !saving && !error && !conflict && (
                <span className="text-success"> · {t("Saved")}</span>
              )}
            </span>
          </span>
          <div className="mr-auto min-w-0">{content !== null && picker}</div>
          <Button variant="ghost" size="sm" disabled={saving} onClick={() => void openHistory()}>
            <History size={13} />
            {t("History")}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            disabled={saving}
            onClick={() => (dirty ? setDiscardOpen(true) : onClose())}
          >
            {dirty ? t("Cancel") : t("Close")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={saving || content === null || inspection}
            onClick={() => void save()}
          >
            <Save size={13} />
            {saving
              ? t("Saving")
              : isMacOS()
                ? t("Save (Ctrl+S)").replace("Ctrl+S", "⌘S")
                : t("Save (Ctrl+S)")}
          </Button>
        </>
      }
    >
      <div className={nativeSheet ? "flex h-full min-h-0 flex-col gap-2" : "flex min-h-0 flex-col gap-2"}>
        {content === null && !error && (
          <div className="flex items-center justify-center gap-2 py-10 text-12 text-fg-subtle">
            <Loader2 size={14} className="animate-spin" />
            {t("Reading file…")}
          </div>
        )}
        {error ? <ErrorState error={error} compact onRetry={retry} /> : null}
        {inspection && (
          <p className="text-11 leading-relaxed text-warning">
            {t("Inspection mode: editing is view-only. Turn it off in Settings to save changes.")}
          </p>
        )}
        {notice && <p className="text-11 leading-relaxed text-success">{notice}</p>}
        {content !== null && (
          <div
            className={nativeSheet
              ? "relative min-h-0 flex-1 overflow-hidden rounded-control border border-line"
              : "relative overflow-hidden rounded-control border border-line"}
            onKeyDown={(event) => {
              if (comboFromKey(event) === SAVE_COMBO) {
                event.preventDefault();
                void save();
              }
            }}
            // Ctrl+F 必须在捕获阶段拦下：searchKeymap 挂在编辑器 DOM 上，
            // 冒泡阶段拦截时它已经把默认面板打开了。
            onKeyDownCapture={(event) => {
              if (comboFromKey(event) === FIND_COMBO) {
                event.preventDefault();
                event.stopPropagation();
                setSearchOpen(true);
              }
            }}
          >
            <CodeMirror
              value={content}
              className={nativeSheet ? "h-full" : undefined}
              height={nativeSheet ? "100%" : "52vh"}
              theme={theme}
              extensions={extensions}
              basicSetup={EDITOR_BASIC_SETUP}
              editable={!inspection}
              readOnly={inspection}
              onCreateEditor={handleCreateEditor}
              onChange={setContent}
            />
            {searchOpen && (
              <CodeSearchBox view={viewRef.current} onClose={() => setSearchOpen(false)} />
            )}
          </div>
        )}
      </div>

      {/* 冲突：文件在打开之后被改过。三条路都给用户，绝不替用户决定覆盖。 */}
      <Modal
        open={conflict !== null}
        size="md"
        title={t("This file changed on the server")}
        onClose={() => setConflict(null)}
      >
        <div className="flex flex-col gap-3">
          <p className="text-12 leading-relaxed text-fg-muted">
            {t("You opened this file earlier, but it has been modified since. Saving now would overwrite those changes.")}
          </p>
          {conflict?.current ? (
            <div className="rounded-control border border-line bg-surface-2/60 px-3 py-2 text-11 tabular-nums text-fg-muted">
              {formatSize(conflict.current.size)} ·{" "}
              {conflict.current.modified_at
                ? new Date(conflict.current.modified_at * 1000).toLocaleString()
                : t("Unknown time")}
            </div>
          ) : (
            <p className="rounded-control border border-warning/30 bg-warning/10 px-3 py-2 text-11 text-warning">
              {t("The file no longer exists on the server.")}
            </p>
          )}
          <div className="flex flex-wrap items-center justify-end gap-2 border-t border-line pt-3">
            <Button variant="ghost" size="sm" disabled={saving} onClick={() => void reload()}>
              {t("Reload from server")}
            </Button>
            <Button variant="secondary" size="sm" disabled={saving} onClick={() => void saveAsCopy()}>
              {t("Save as a copy")}
            </Button>
            <Button
              variant="danger"
              size="sm"
              disabled={saving || !conflict?.current}
              onClick={() => void save(conflict?.current ?? null)}
            >
              {t("Overwrite anyway")}
            </Button>
          </div>
        </div>
      </Modal>

      {/* 本机历史：每次覆盖前自动留存，保留最近若干份。 */}
      <Modal
        open={historyOpen}
        size="sm"
        title={t("Version history")}
        onClose={() => setHistoryOpen(false)}
      >
        <div className="flex flex-col">
          {historyError ? <ErrorState error={historyError} compact onRetry={retryHistory} /> : null}
          {historyBusy && history === null && (
            <div className="flex items-center gap-2 py-6 text-11 text-fg-subtle">
              <Loader2 size={13} className="animate-spin" />
              {t("Reading…")}
            </div>
          )}
          {history !== null && history.length === 0 && (
            <p className="py-4 text-11 text-fg-subtle">
              {t("No history yet — the first copy is recorded when you save over this file.")}
            </p>
          )}
          {history?.map((entry) => (
            <div
              key={entry.id}
              className="page-list-row items-center justify-between gap-2 rounded-control"
            >
              <span className="text-11 tabular-nums text-fg">{new Date(entry.saved_at).toLocaleString()}</span>
              <span className="text-11 tabular-nums text-fg-subtle">
                {formatSize(entry.size)}
              </span>
              <Button
                variant="secondary"
                size="xs"
                disabled={historyBusy}
                onClick={() => void loadHistory(entry.id)}
              >
                {t("Load this version")}
              </Button>
            </div>
          ))}
        </div>
      </Modal>

      {/* 未保存就关闭：和"文件被别人改过"一样，都是会丢内容的操作。 */}
      <ConfirmDialog
        open={discardOpen}
        risk="danger"
        title={t("Discard unsaved changes?")}
        description={t("{{name}} has unsaved changes. Closing now discards them.", { name })}
        confirmLabel={t("Discard and close")}
        onConfirm={() => {
          setDiscardOpen(false);
          onClose();
        }}
        onCancel={() => setDiscardOpen(false)}
      />
    </Modal>
  );
}
