import { create } from "zustand";

// The market can unmount during the first handshake. Keep only presentation data
// here, never the launch arguments, config, credentials, tool schemas or raw errors.
export type McpDownload = {
  token: number;
  catalogId: string;
  serverId?: string;
  name: string;
  local: boolean;
  startedAt: number;
  phase: "saving" | "connecting" | "done" | "attention";
  result?: string;
};

export function inProgress(item: McpDownload) {
  return item.phase === "saving" || item.phase === "connecting";
}

const RECENT_LIMIT = 8;
let sequence = 0;
export const useMcpDownloads = create<readonly McpDownload[]>(() => []);

function publish(items: McpDownload[]) {
  const active = items.filter(inProgress);
  const recent = items.filter((item) => !inProgress(item)).slice(0, RECENT_LIMIT);
  useMcpDownloads.setState([...active, ...recent], true);
}

export function beginDownload(catalogId: string, name: string, local: boolean, serverId?: string) {
  const items = useMcpDownloads.getState();
  const matches = (item: McpDownload) => serverId && item.serverId
    ? item.serverId === serverId
    : item.catalogId === catalogId;
  if (items.some((item) => matches(item) && inProgress(item))) return null;
  const token = ++sequence;
  publish([
    { token, name, catalogId, local, serverId, startedAt: Date.now(), phase: serverId ? "connecting" : "saving" },
    ...items.filter((item) => !matches(item)),
  ]);
  return token;
}

export function updateDownload(token: number, patch: Pick<McpDownload, "phase"> & Partial<Pick<McpDownload, "result" | "serverId">>) {
  const items = useMcpDownloads.getState();
  const item = items.find((item) => item.token === token);
  if (!item || !inProgress(item)) return;
  publish([{ ...item, ...patch }, ...items.filter((other) => other !== item)]);
}

export function removeDownload(serverId: string) {
  publish(useMcpDownloads.getState().filter((item) => item.serverId !== serverId));
}

export function clearDownloadHistory() {
  publish(useMcpDownloads.getState().filter(inProgress));
}
