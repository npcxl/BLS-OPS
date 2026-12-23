import type { KeyboardEvent } from "react";
import { opsApi, type RemoteFileEntry } from "@/api/ops-api";
import { pushErrorToast, pushToast } from "@/components/ui/toast";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { i18n } from "@/i18n";
import { native, nativeReady, request } from "./bridge";

const limit = 8 * 1024 * 1024;
const restricted =
  /(?:^|\/)(?:\.|id_(?:rsa|dsa|ed25519|ecdsa)|authorized_keys|known_hosts|shadow|passwd|etc\/|proc\/|sys\/|dev\/)|(?:private|passwd|passphrase|password|secret|credential|keychain|bearer|token|cookie|kubeconfig|api[-_]?key|\.pem|\.pfx|\.p12|\.key|\.kdbx|\.jks|\.ppk)/i;
const types = /\.(?:png|jpe?g|gif|webp|pdf|txt|md|csv|log)$/i;
export function mayPreview(file: RemoteFileEntry) {
  return (
    file.kind === "file" &&
    !file.hidden &&
    file.size >= 0 &&
    file.size <= limit &&
    !restricted.test(file.path) &&
    types.test(file.name)
  );
}
const label = (en: string, zh: string) => (i18n.language.startsWith("zh") ? zh : en);
let reading = false;
export async function previewRemoteFile(sessionId: string, file: RemoteFileEntry) {
  if (reading) return;
  const unavailable = () =>
    pushToast(
      label(
        "Quick Look unavailable. Use the explicit Preview action.",
        "此文件不支持快速查看，可手动选择“预览”。",
      ),
      "info",
    );
  if (!mayPreview(file)) return unavailable();
  reading = true;
  try {
    const data = await opsApi.sftpReadBinary(sessionId, file.path, limit);
    if (data.truncated || data.path !== file.path || data.size > limit || document.hidden)
      return unavailable();
    if (!(await native("preview", { name: file.name, ext: file.name.split(".").pop(), bytes: data.data })))
      unavailable();
  } catch (cause) {
    pushErrorToast(cause);
  } finally {
    reading = false;
  }
}

export function fileKey(
  event: KeyboardEvent,
  file: RemoteFileEntry | null,
  sessionId: string,
  upload: (paths: string[]) => Promise<void>,
  cwd: string,
  blocked: () => boolean,
) {
  if (!nativeReady() || event.nativeEvent.isComposing || event.altKey || event.shiftKey || event.ctrlKey)
    return false;
  const target = event.target;
  if (target instanceof Element && (
    target.closest('input, textarea, select, [role="textbox"], [contenteditable]:not([contenteditable="false"])') ||
    (target instanceof HTMLElement && target.isContentEditable)
  )) return false;
  const key = event.key.toLowerCase();
  if (event.metaKey && key === "v" && cwd) {
    event.preventDefault();
    if (event.repeat || blocked()) return true;
    const panel = event.currentTarget;
    void request("files")
      .then(async (raw) => {
        if (!raw || !panel.isConnected) return;
        const paths: string[] = JSON.parse(raw);
        if (!paths.length) return;
        const description =
          label("Upload selected Finder files to ", "将所选 Finder 文件上传至 ") +
          cwd +
          "?\n" +
          paths.map((p) => p.split("/").pop()).join("\n");
        const reply = await request("alert", {
          title: label("Upload files", "上传文件"),
          description,
          confirm: label("Upload", "上传"),
          cancel: label("Cancel", "取消"),
          danger: false,
        });
        const accepted = reply
          ? reply === "ok"
          : await (await import("@tauri-apps/plugin-dialog")).confirm(description, { title: "OPS" });
        if (accepted && panel.isConnected && !blocked()) await upload(paths);
      })
      .catch(pushErrorToast);
    return true;
  }
  if (!file) return false;
  if (!event.metaKey && key === " ") {
    event.preventDefault();
    if (!event.repeat && !blocked()) void previewRemoteFile(sessionId, file);
    return true;
  }
  if (event.metaKey && key === "i") {
    event.preventDefault();
    if (!event.repeat)
      void native("info", {
        name: file.name,
        detail: [
          file.path,
          file.permissions,
          file.kind === "file" ? file.size.toLocaleString() + " bytes" : "",
          file.modified_at ? new Date(file.modified_at * 1000).toLocaleString() : "",
        ]
          .filter(Boolean)
          .join("\n"),
      });
    return true;
  }
  if (event.metaKey && key === "c") {
    event.preventDefault();
    void copyTextWithFeedback(file.path);
    return true;
  }
  return false;
}

// Only preview bytes already held by the chat. Never fetch an attachment by path.
export async function previewAttachment(name: string, file: File | null, data?: string) {
  if (!nativeReady() || !types.test(name) || restricted.test(name)) return false;
  if (file && file.size <= limit) {
    data = await new Promise<string | undefined>(resolve => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onabort = reader.onerror = () => resolve(undefined);
      reader.readAsDataURL(file);
    });
  }
  if (!data || data.length > Math.ceil(limit / 3) * 4 + 128) return false;
  const match = /^data:[^,]*;base64,([A-Za-z0-9+/=]+)$/.exec(data);
  return !!match && native("preview", { name, ext: name.split(".").pop(), bytes: match[1] });
}
