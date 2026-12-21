import { useCallback, useEffect, useRef, useState } from "react";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import type { Watch } from "@/api/security-center";
import type { ServerRecord } from "@/api/types/servers";
import { i18n } from "@/i18n";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { checkTarget, delays, disconnected, networkFailure, useAutoReconnect } from "./watch-auto-reconnect";
import { connectedSessionFor, connectExtremeSession, raiseHostKeyChallenge } from "../enter-extreme";

type Phase = "queued" | "connecting" | "challenge" | "verifying" | "failed";
interface Attempt { phase: Phase; reason?: string; since: number; automatic?: number; retryAt?: number }
const serverFor = (id: string) => useDomainStore.getState().servers.find(s => s.id === id);

function matches(original: ServerRecord) {
  const current = serverFor(original.id);
  return current && current.host === original.host && current.port === original.port &&
    current.username === original.username && current.credential_id === original.credential_id &&
    current.proxy_jump_id === original.proxy_jump_id;
}

// Use the command-only SSH session. Entering a workspace here would move the
// user out of Security Center for every server in the batch.
async function connect(host: ServerRecord, signal: AbortSignal, update: (phase: Phase) => void, automatic: boolean) {
  const sessions = useSessionStore.getState;
  for (;;) {
    if (signal.aborted) return;
    if (!matches(host)) throw new Error(i18n.t("连接配置已变化，请重新连接"));
    if (sessions().challenge) throw new Error(i18n.t("请先完成其他连接的指纹确认"));
    if (Object.values(sessions().sessions).some(s => s.serverId === host.id && s.status === "connecting")) {
      throw new Error(i18n.t("已有 SSH 连接正在建立，请稍后复查。"));
    }
    update("connecting");
    if (automatic) {
      // Never replace a live session on a failed status read.
      const existing = connectedSessionFor(host.id);
      if (existing) {
        if (await opsApi.sshStatus(existing)) return;
        if (signal.aborted) return;
        sessions().remove(existing);
        continue;
      }
      if (signal.aborted || useExtremeStore.getState().manualDisconnects?.[host.id]) throw new Error(i18n.t("已取消重连"));
    }
    const attempt = await connectExtremeSession(host, { reuse: !automatic, signal });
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
      if (automatic) throw new Error(i18n.t("主机指纹需要确认，请手动重连。"));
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

export function useWatchReconnect(
  waiting: Watch[], refresh: () => Promise<boolean>, watches: Watch[], ready: boolean, chatReconnecting: string | null,
) {
  const auto = useAutoReconnect(watches, ready);
  const activeAuto = useRef<{ id: string; control: AbortController } | null>(null);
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

  const reconnect = useCallback(async (ids: string[], automatic?: number) => {
    if (lock.current) return;
    const jobs = [...new Set(ids)].filter(id =>
      latest.current.some(w => w.serverId === id) && (!attempts.has(id) || attempts.get(id)?.phase === "failed")
    ).map(id => ({ id, host: serverFor(id) }));
    if (!jobs.length) return;
    const control = new AbortController();
    lock.current = control;
    if (automatic) activeAuto.current = { id: jobs[0].id, control };
    setBusy(true);
    const update = (id: string, phase: Phase, reason?: string) => {
      if (control.signal.aborted) return;
      const since = Date.now();
      const retryAt = automatic && automatic < delays.length && phase === "failed" &&
        reason && networkFailure(reason) ? since + delays[automatic] : undefined;
      setAttempts(old => new Map(old).set(id, { phase, reason, since, automatic, retryAt }));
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
          if (automatic) {
            const hash = auto.approved.get(id);
            if (!hash || !await checkTarget(host, hash, waiting)) {
              update(id, "failed", i18n.t("值守状态已变化，请刷新后重试。"));
              continue;
            }
          }
          await connect(host, control.signal, phase => update(id, phase), !!automatic);
          update(id, "verifying");
        } catch (error) {
          update(id, "failed", toErrorMessage(error));
        }
      }
      if (!control.signal.aborted) await refresh();
    } finally {
      lock.current = null;
      activeAuto.current = null;
      setBusy(false);
    }
  }, [attempts, auto.approved, refresh, waiting]);

  // One timer for the earliest eligible server. Preserve deadlines across
  // snapshot refreshes, even when the refresh interval is shorter than backoff.
  const deadlines = useRef(new Map<string, number>());
  useEffect(() => {
    const pending = new Set(waiting.filter(disconnected).map(w => w.serverId).filter(id =>
      id !== chatReconnecting && auto.approved.has(id) && auto.approved.get(id) === auto.targets.get(id) && !auto.manual?.[id]));
    const running = activeAuto.current;
    if (running && (!pending.has(running.id) || !ready)) {
      running.control.abort();
      activeAuto.current = null;
      setAttempts(old => {
        const next = new Map(old);
        if (next.get(running.id)?.phase !== "verifying") next.delete(running.id);
        return next;
      });
    }
    for (const id of deadlines.current.keys()) if (!pending.has(id)) deadlines.current.delete(id);
    if (!ready || busy) return;
    let job: { id: string; due: number; number: number } | undefined;
    for (const id of pending) {
      const previous = attempts.get(id);
      if (previous && !previous.retryAt) continue;
      if (!deadlines.current.has(id)) deadlines.current.set(id, Date.now() + delays[0]);
      const due = previous?.retryAt ?? deadlines.current.get(id)!;
      if (!job || due < job.due) job = { id, due, number: (previous?.automatic ?? 0) + 1 };
    }
    if (!job) return;
    const { id, due, number } = job;
    const timer = window.setTimeout(() => void reconnect([id], number), Math.max(0, due - Date.now()));
    return () => window.clearTimeout(timer);
  }, [ready, busy, reconnect, waiting, attempts, auto.approved, auto.manual, auto.targets, chatReconnecting]);

  function toggle(ids: string[], on: boolean) {
    // An explicit new opt-in may follow a failed manual attempt. Do not
    // restart exhausted hosts when enabling the remaining hosts in a group.
    if (on) setAttempts(old => {
      const next = new Map(old);
      for (const id of ids) {
        if (!auto.approved.has(id) && next.get(id)?.phase === "failed") next.delete(id);
      }
      return next;
    });
    auto.toggle(ids, on);
  }
  return { attempts, reconnect, busy, auto: { ...auto, toggle } };
}
