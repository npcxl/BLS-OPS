import { strToU8, zipSync } from "fflate";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { readAttachment } from "../attachments";

export function testPage(heading: string) {
  return '<!doctype html>\n<html><head><meta charset="utf-8"><title>Work</title></head>\n<body><h1>Work · ' +
    heading + '</h1></body></html>';
}

export function htmlPackage(html: string) {
  const content = strToU8(html);
  // Store verbatim. The existing attachment and release paths validate the archive.
  const bytes = zipSync({ "index.html": content }, { level: 0 });
  return new File([new Uint8Array(bytes)], "index.html.zip", { type: "application/zip" });
}

export async function localPackage(workspaceId: string, serverId: string, file: File) {
  const entry = await readAttachment(file, { id: "att-" + crypto.randomUUID(), path: file.name, t: i18n.t });
  if (entry.state !== "ready") throw new Error(entry.error ?? i18n.t("请重新上传部署包"));
  const state = useExtremeStore.getState();
  if (!state.workspaces.some(w => w.id === workspaceId && w.serverId === serverId)) throw new Error(i18n.t("请选择服务器对话"));
  state.setAttachmentsIn(workspaceId, items => [...items, { ...entry, manualUpload: true }]);
  return { attachmentId: entry.id, fileName: entry.name, path: "", sha256: "" };
}
