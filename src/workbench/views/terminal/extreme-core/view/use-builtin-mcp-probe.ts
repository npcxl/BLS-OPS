import { useCallback, useEffect, useSyncExternalStore } from "react";
import { opsApi } from "@/api/ops-api";
import { MCP_PROBE_SCRIPT, parseMcpProbe, type McpEnvProbe } from "../mcp-capabilities";

const TTL = 10 * 60_000;
type Result = {
  sessionId: string;
  probe: McpEnvProbe | null;
  pending?: Promise<void>;
  failed?: boolean;
  checkedAt: number;
};

// SSH 会话只在当前进程有效。每台服务器仅保留最后一次检测，切换任务复用进行中的请求。
const results = new Map<string, Result>();
const listeners = new Set<() => void>();
function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function publish(serverId: string, result: Result) {
  results.set(serverId, result);
  for (const listener of listeners) listener();
}

function current(serverId: string | null, sessionId: string | null) {
  if (!serverId || !sessionId) return undefined;
  const result = results.get(serverId);
  return result?.sessionId === sessionId ? result : undefined;
}

export function freshProbe(serverId: string | null, sessionId: string | null) {
  const probe = current(serverId, sessionId)?.probe;
  if (!probe) return null;
  const age = Date.now() - probe.checkedAt;
  return age >= 0 && age < TTL ? probe : null;
}

export function pendingProbe(serverId: string | null, sessionId: string | null) {
  return current(serverId, sessionId)?.pending;
}

function runProbe(serverId: string, sessionId: string) {
  if (pendingProbe(serverId, sessionId)) return;
  const request: Result = { sessionId, probe: null, checkedAt: Date.now() };
  request.pending = Promise.resolve().then(async () => {
    let probe: McpEnvProbe | null = null;
    try {
      const output = await opsApi.sshExec(sessionId, MCP_PROBE_SCRIPT, 15_000);
      if (output.exit_code === 0 && !output.truncated) {
        probe = parseMcpProbe(output.stdout, sessionId, true);
      }
    } catch {
      // 检测失败只影响依赖运行环境的技能，不能当成“未安装”。
    }
    if (results.get(serverId) === request) {
      publish(serverId, { sessionId, probe, failed: !probe, checkedAt: Date.now() });
    }
  });
  publish(serverId, request);
}

export function useBuiltinMcpProbe(
  serverId: string | null,
  sessionId: string | null,
  active: boolean,
  automatic = true,
) {
  const result = useSyncExternalStore(subscribe, () => current(serverId, sessionId));
  const refreshProbe = useCallback(() => {
    if (serverId && sessionId) runProbe(serverId, sessionId);
  }, [serverId, sessionId]);

  useEffect(() => {
    if (!active || !automatic || !serverId || !sessionId || result?.pending) return;
    let timer: number | undefined;
    const check = () => {
      window.clearTimeout(timer);
      if (document.visibilityState === "hidden") return;
      const age = result ? Date.now() - result.checkedAt : TTL;
      if (age < 0 || age >= TTL) refreshProbe();
      else timer = window.setTimeout(check, TTL - age);
    };
    check();
    document.addEventListener("visibilitychange", check);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", check);
    };
  }, [active, automatic, refreshProbe, result, serverId, sessionId]);

  return {
    probe: freshProbe(serverId, sessionId),
    probing: Boolean(result?.pending || (active && automatic && serverId && sessionId && !result)),
    probeFailed: Boolean(result?.failed),
    refreshProbe,
  };
}
