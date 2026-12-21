import { useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { opsApi } from "@/api/ops-api";
import { securityApi, type Watch } from "@/api/security-center";
import type { ServerRecord } from "@/api/types/servers";
import { i18n } from "@/i18n";
import { sshClosedEvent } from "@/lib/events";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import { Sha256Digest } from "../attachments/hash";

const key = "bls-ops.security-auto-reconnect.v1";
export const delays = [3000, 10000, 30000];

export function networkFailure(reason: string) {
  if (/认证|密码|凭据|密钥|私钥|口令|权限|指纹|auth|denied|credential|passphrase|password|keyring|key|fingerprint/i.test(reason)) return false;
  return /超时|网络|拒绝连接|连接被拒绝|连接重置|连接断开|无法连接到|不可达|解析失败|timed? ?out|network|connection (refused|reset|closed|aborted)|unreachable|dns|broken pipe|os error 1006|ECONN|ETIMEDOUT/i.test(reason);
}

function binding(host: ServerRecord) {
  // updated_at also changes after a successful login. Bind only the connection
  // fields, without copying endpoints or account names into local storage.
  const identity = [host.id, host.host, host.port, host.username, host.credential_id, host.proxy_jump_id];
  return new Sha256Digest().update(new TextEncoder().encode(JSON.stringify(identity))).hex();
}

function load(): Map<string, string> {
  try {
    const rows = new Map<string, string>(JSON.parse(localStorage.getItem(key) ?? "[]"));
    return new Map([...rows].filter(([id, hash]) => typeof id === "string" && /^[a-f0-9]{64}$/.test(hash)));
  } catch { return new Map(); }
}

export const disconnected = (w: Watch) => !!w.enabled && w.source !== "database" &&
  !w.serverId.startsWith("db:") && w.issue === "ops_ssh_waiting";

export async function checkTarget(host: ServerRecord, approved: string, waiting: Watch[]) {
  const [current, snapshot] = await Promise.all([opsApi.getServer(host.id), securityApi.snapshot()]);
  if (!current || binding(current) !== approved || binding(host) !== approved) {
    throw new Error(i18n.t("连接配置已变化，请重新连接"));
  }
  return snapshot.watches.some(w => w.serverId === host.id && disconnected(w) &&
    waiting.some(old => old.id === w.id && old.revision === w.revision && disconnected(old)));
}

export function useAutoReconnect(watches: Watch[], ready: boolean) {
  const [approved, setApproved] = useState(load);
  const servers = useDomainStore(s => s.servers);
  const manual = useExtremeStore(s => s.manualDisconnects);
  const sessions = useSessionStore(s => s.sessions);
  const targets = useMemo(() => {
    const ids = new Set(watches.filter(w => !!w.enabled && w.source !== "database" &&
      !w.serverId.startsWith("db:")).map(w => w.serverId));
    return new Map(servers.filter(h => ids.has(h.id)).map(h => [h.id, binding(h)]));
  }, [servers, watches]);

  useEffect(() => {
    try { localStorage.setItem(key, JSON.stringify([...approved])); }
    catch { /* A WebView without storage keeps this setting in memory. */ }
  }, [approved]);

  useEffect(() => {
    if (!ready || !approved.size) return;
    const next = new Map(approved);
    for (const [id, hash] of approved) {
      if (manual?.[id] || !watches.some(w => w.serverId === id) ||
          (targets.has(id) && targets.get(id) !== hash)) next.delete(id);
    }
    if (next.size !== approved.size) setApproved(next);
  }, [approved, manual, ready, watches, targets]);

  // Command-only SSH sessions may have no chat workspace. Respect explicit
  // disconnects on these sessions as well as the chat's manual disconnect flag.
  useEffect(() => {
    if (!approved.size) return;
    const subscriptions = Object.values(sessions).flatMap(session => {
      const id = session.serverId;
      if (!id || !approved.has(id) || session.status !== "connected") return [];
      return [listen<string>(sshClosedEvent(session.sessionId), event => {
        if (event.payload !== "user") return;
        if (Object.values(useSessionStore.getState().sessions).some(other =>
          other.sessionId !== session.sessionId && other.serverId === id && other.status === "connected")) return;
        setApproved(old => {
          const next = new Map(old);
          next.delete(id);
          return next;
        });
      }).catch(() => null)];
    });
    return () => subscriptions.forEach(sub => void sub.then(off => off?.()));
  }, [approved, sessions]);

  function toggle(ids: string[], on: boolean) {
    setApproved(old => {
      const next = new Map(old);
      for (const id of ids) {
        const hash = targets.get(id);
        if (on && hash && !manual?.[id]) next.set(id, hash);
        else next.delete(id);
      }
      return next;
    });
  }
  return { approved, targets, toggle, manual };
}
