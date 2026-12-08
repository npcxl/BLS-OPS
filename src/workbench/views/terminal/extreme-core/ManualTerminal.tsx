import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { Terminal } from "@xterm/xterm";
import { useTranslation } from "react-i18next";
import { Copy } from "@/components/icons";
import { ClipboardPaste } from "@/components/icons/lucide";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ContextMenu, useContextMenu } from "@/components/ui/context-menu";
import { pushToast } from "@/components/ui/toast";
import { readText } from "@/lib/clipboard";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { isMacOS, modKeyLabel } from "@/lib/platform";

import {
  attachManualShell,
  detachManualShell,
  ensureManualShell,
  manualShellTerminal,
} from "./manual-shell";

/**
 * 手动终端（「终端 › 手动终端」）。
 *
 * 真正的 PTY：`cd` 会延续、有提示符、支持交互式命令；走**独立的**一条
 * SSH shell 通道（`ssh_shell_open`），与主终端、AI 执行互不干扰。
 *
 * 组件只负责挂载 DOM：xterm 实例和 SSH 通道存在 `manual-shell.ts` 里，
 * 切标签卸载组件不会丢输入与回显，切回来直接接着用。
 */
export function ManualTerminal({
  workspaceId,
  sessionId,
}: {
  workspaceId: string | null;
  sessionId: string | null;
}) {
  const { t } = useTranslation();
  const ref = useRef<HTMLDivElement>(null);
  const menu = useContextMenu();
  const [pendingPaste, setPendingPaste] = useState<{ terminal: Terminal; text: string } | null>(null);
  const getTerminal = () => {
    const terminal = manualShellTerminal(workspaceId, sessionId);
    return terminal?.element && ref.current?.contains(terminal.element) ? terminal : null;
  };

  const paste = (terminal: Terminal, text: string, confirmed = false) => {
    if (!text || terminal !== getTerminal()) return;
    if (!confirmed && /[\r\n]/.test(text) && !terminal.modes.bracketedPasteMode) {
      setPendingPaste({ terminal, text });
      return;
    }
    terminal.clearSelection();
    terminal.paste(text);
    terminal.focus();
  };

  const pasteClipboard = async () => {
    const terminal = getTerminal();
    if (!terminal) return;
    const text = await readText();
    if (terminal !== getTerminal()) return;
    if (text === null) {
      pushToast(t("Paste failed — the clipboard could not be read"), "error", { persist: false });
      return;
    }
    paste(terminal, text);
  };

  const copySelection = (terminal: Terminal, text: string) => {
    if (!text || terminal !== getTerminal()) return;
    terminal.clearSelection();
    void copyTextWithFeedback(text);
  };

  const onTerminalKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing) return;
    const terminal = getTerminal();
    if (!terminal) return;
    const primary = isMacOS() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    const plainShortcut = primary && !event.altKey && !event.shiftKey;
    const isCopy = plainShortcut && (event.code === "KeyC" || event.key.toLowerCase() === "c");
    const isPaste = (plainShortcut && (event.code === "KeyV" || event.key.toLowerCase() === "v"))
      || (event.shiftKey && event.key === "Insert" && !event.altKey && !event.ctrlKey && !event.metaKey);
    const selection = isCopy ? terminal.getSelection() : "";
    if (!isPaste && !selection) return; // Ctrl+C with no selection still reaches the shell.
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    if (isPaste) void pasteClipboard();
    else copySelection(terminal, selection);
  };

  useEffect(() => {
    if (!workspaceId || !sessionId) return undefined;
    const container = ref.current;
    if (!container) return undefined;

    let alive = true;
    void ensureManualShell(workspaceId, sessionId).then(() => {
      if (alive && ref.current) attachManualShell(workspaceId, ref.current);
    });

    return () => {
      alive = false;
      if (container) detachManualShell(workspaceId, container);
    };
  }, [workspaceId, sessionId]);

  if (!sessionId) {
    return (
      <p className="px-3 py-2 text-11 text-fg-subtle">
        {t("服务器未连接：重新连接后才能使用手动终端。")}
      </p>
    );
  }

  return (
    <>
      <div
        ref={ref}
        className="min-h-0 flex-1 overflow-hidden px-2 py-1.5 [&_.xterm]:h-full [&_.xterm-viewport]:!bg-transparent"
        onKeyDownCapture={onTerminalKeyDown}
        onPasteCapture={(event) => {
          const terminal = getTerminal();
          if (!terminal) return;
          event.preventDefault();
          event.stopPropagation();
          paste(terminal, event.clipboardData.getData("text/plain"));
        }}
        onContextMenuCapture={(event) => {
          const terminal = getTerminal();
          if (!terminal) return;
          event.preventDefault();
          event.stopPropagation();
          const selection = terminal.getSelection();
          menu.openAt(event.clientX, event.clientY, [
            { id: "copy", label: t("Copy"), icon: Copy, hint: `${modKeyLabel()}+C`, disabled: !selection, onSelect: () => copySelection(terminal, selection) },
            { id: "paste", label: t("Paste"), icon: ClipboardPaste, hint: `${modKeyLabel()}+V`, onSelect: () => void pasteClipboard() },
          ]);
        }}
      />
      <ContextMenu {...menu.props} />
      {pendingPaste && (
        <ConfirmDialog
          open
          title={t("Paste multiple lines?")}
          description={t("This terminal may execute pasted lines immediately.")}
          confirmLabel={t("Paste")}
          onConfirm={() => {
            paste(pendingPaste.terminal, pendingPaste.text, true);
            setPendingPaste(null);
          }}
          onCancel={() => setPendingPaste(null)}
        />
      )}
    </>
  );
}
