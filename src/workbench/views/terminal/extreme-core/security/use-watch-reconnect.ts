import { useEffect, useRef, useState } from "react";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import type { Watch } from "@/api/security-center";
import type { ServerRecord } from "@/api/types/servers";
import { i18n } from "@/i18n";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { connectExtremeSession, raiseHostKeyChallenge } from "../enter-extreme";

type Phase = "queued" | "connecting" | "challenge" | "verifying" | "failed";
interface Attempt { phase: Phase; reason?: string; since: number }
const serverFor = (id: string) => useDomainStore.getState().servers.find(s => s.id === id);

function matches(original: ServerRecord) {
  const current = serverFor(original.id);
  return current && current.host === original.host && current.port === original.port &&
    current.username === original.username && current.credential_id === original.credential_id &&
    current.proxy_jump_id === original.proxy_jump_id;
}

// Use the command-only SSH session. Entering a workspace here would move the
// user out of Security Center for every server in the batch.
async function connect(host: ServerRecord, signal: AbortSignal, update: (phase: Phase) => void) {
  const sessions = useSessionStore.getState;
  for (;;) {
    if (signal.aborted) return;
    if (!matches(host)) throw new Error(i18n.t("连接配置已变化，请重新连接"));
    if (sessions().challenge) throw new Error(i18n.t("请先完成其他连接的指纹确认"));
    if (Object.values(sessions().sessions).some(s => s.serverId === host.id && s.status === "connecting")) {
      throw new Error(i18n.t("已有 SSH 连接正在建立，请稍后复查。"));
    }
    update("connecting");
    const attempt = await connectExtremeSession(host, { reuse: true, signal });
    if (attempt.kind === "error") throw new Error(attempt.message);
    if (attempt.kind === "connected") {
      if (!matches(host)) {
        if (!attempt.reused) {
          useSessionStore.getState().remove(attempt.sessionId);
          void opsApi.sshDisconnect(attempt.sessionId).catch(() => undefined);
        }
        throw new Error(i18n.t("连接配置已变化，请重新连接"));
      }
      return;
    }
    try {
      if (sessions().challenge) throw new Error(i18n.t("请先完成其他连接的指纹确认"));
      update("challenge");
      await new Promise<void>((resolve, reject) => {
        const cancel = () => reject(new Error(i18n.t("已取消重连")));
        signal.addEventListener("abort", cancel, { once: true });
        const finish = (next: () => void) => {
          signal.removeEventListener("abort", cancel);
          next();
        };
        raiseHostKeyChallenge(attempt.result, {
          retry: () => finish(resolve),
          cancel: () => finish(cancel),
          onError: message => finish(() => reject(new Error(message))),
        });
      });
    } finally {
      sessions().remove(attempt.sessionId);
    }
  }
}

export function useWatchReconnect(waiting: Watch[], refresh: () => Promise<void>) {
  const [attempts, setAttempts] = useState<Map<string, Attempt>>(new Map());
  const [busy, setBusy] = useState(false);
  const lock = useRef<AbortController | null>(null);
  const latest = useRef(waiting);
  latest.current = waiting;
  useEffect(() => () => lock.current?.abort(), []);
  useEffect(() => {
    if (!attempts.size) return;
    const next = new Map(attempts);
    for (const [id, entry] of attempts) {
      if (!waiting.some(w => w.serverId === id)) next.delete(id);
      else if (entry.phase === "verifying" && Date.now() - entry.since > 45000) {
        next.set(id, { ...entry, phase: "failed", reason: i18n.t("已建立 SSH，尚未确认恢复采集，请复查连接。") });
      }
    }
    if (next.size !== attempts.size || [...next].some(([id, value]) => value !== attempts.get(id))) {
      setAttempts(next);
    }
  }, [waiting, attempts]);

  async function reconnect(ids: string[]) {
    if (lock.current) return;
    const jobs = [...new Set(ids)].filter(id =>
      latest.current.some(w => w.serverId === id) && (!attempts.has(id) || attempts.get(id)?.phase === "failed")
    ).map(id => ({ id, host: serverFor(id) }));
    if (!jobs.length) return;
    const control = new AbortController();
    lock.current = control;
    setBusy(true);
    const update = (id: string, phase: Phase, reason?: string) => {
      if (control.signal.aborted) return;
      setAttempts(old => new Map(old).set(id, { phase, reason, since: Date.now() }));
    };
    setAttempts(old => {
      const next = new Map(old);
      for (const { id } of jobs) next.set(id, { phase: "queued", since: Date.now() });
      return next;
    });
    try {
      // Only one trust prompt can be active. A rejected host must not stop
      // subsequent servers or silently authorize a different endpoint.
      for (const { id, host } of jobs) {
        if (control.signal.aborted) break;
        if (!latest.current.some(w => w.serverId === id)) continue;
        try {
          if (!host) throw new Error(i18n.t("服务器配置已移除，请检查值守绑定。"));
          await connect(host, control.signal, phase => update(id, phase));
          update(id, "verifying");
        } catch (error) {
          update(id, "failed", toErrorMessage(error));
        }
      }
      if (!control.signal.aborted) await refresh();
    } finally {
      lock.current = null;
      if (!control.signal.aborted) setBusy(false);
    }
  }
  return { attempts, reconnect, busy };
}
