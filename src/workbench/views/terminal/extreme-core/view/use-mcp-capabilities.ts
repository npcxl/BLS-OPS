/**
 * 输入区下栏的 MCP 能力：内置技能 + 已连接 MCP。
 *
 * 内置技能的可用性来自一次只读环境探测（按服务器缓存，重连后重探）；外部
 * 连接要求"连接成功 + 绑定当前服务器/工作区 + 有已启用工具"。用户勾选
 * 按 workspaceId + serverId 存在本地，显式选择优先于默认值。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { opsApi } from "@/api/ops-api";
import type { McpServerView } from "@/api/types/mcp";
import {
  chosen,
  mcpSessionKey,
  useExtremeMcpSelection,
} from "@/stores/extreme-mcp-selection";
import { useExtremeStore } from "@/stores/extreme-store";
import {
  BUILTIN_MCP_SKILLS,
  builtinAvailable,
  MISSING_RUNTIME,
  type McpEnvProbe,
} from "../mcp-capabilities";
import { bumpMcpHealth, checkMcpServer, useMcpDataVersion } from "../mcp-events";
import { enabledMcpToolNames, toolChoice } from "../mcp-tools";

import { freshProbe, pendingProbe, useBuiltinMcpProbe } from "./use-builtin-mcp-probe";

export interface McpCapabilityRow {
  id: string;
  kind: "builtin" | "mcp";
  name: string;
  source: string;
  detail: string;
  available: boolean;
  enabled: boolean;
  /** 状态文案需要的原始信息。 */
  status: "ready" | "checking" | "probe-error" | "unavailable" | "disconnected" | "off" | "error" | "untested" | "bound-away" | "no-tools";
  toolCount?: number;
  probeHint?: string;
  /** bound-away 时具体绑在哪个服务器 / 任务。 */
  bindingTarget?: string;
  canEditBinding?: boolean;
}

export type McpSelectionResult =
  | { status: "ready"; builtins: string[]; tools: string[] }
  | { status: "loading" | "error"; message: string };

export interface McpCapabilityState {
  ready: boolean;
  probing: boolean;
  probeFailed?: boolean;
  refreshProbe?: () => void;
  serversLoading: boolean;
  serversError: string | null;
  rows: McpCapabilityRow[];
  selectedBuiltins: string[];
  selectedToolNames: string[];
  toggle: (id: string, on: boolean) => void;
  refresh: () => void;
  /** 按请求归属读取勾选；连接列表仍在加载时会短暂等待，失败返回可展示原因。 */
  ensureSelection: (
    workspaceId: string | null,
    serverId: string | null,
  ) => Promise<McpSelectionResult>;
  enabledCount: number;
  checkingMcp?: boolean;
  checkMcp?: (id?: string) => Promise<void>;
  checkErrors?: Record<string, string>;
}

/**
 * 纯函数版本的勾选计算：测试和首条消息都按传入的归属计算，不读 React 闭包。
 */
export function selectionForScope(input: {
  workspaceId: string | null;
  serverId: string | null;
  servers: McpServerView[];
  bySession: Record<string, Record<string, boolean>>;
  probe: McpEnvProbe | null;
  connected: boolean;
}): McpSelectionResult {
  const key = mcpSessionKey(input.workspaceId, input.serverId);
  const builtins = BUILTIN_MCP_SKILLS.filter((skill) => {
    const available = builtinAvailable(skill, input.probe, input.connected);
    return available && chosen({ bySession: input.bySession }, key, `builtin:${skill.id}`, true);
  }).map((skill) => skill.id);
  const selected = new Set(
    input.servers
      .filter(
        (server) =>
          server.enabled &&
          server.status === "connected" &&
          server.tools.some((tool) => tool.enabled && input.bySession[key]?.[toolChoice(server.id, tool.name)] !== false) &&
          bindingMatches(server, input.serverId, input.workspaceId),
      )
      .filter((server) =>
        chosen(
          { bySession: input.bySession },
          key,
          `mcp:${server.id}`,
          server.defaultEnabled,
        ),
      )
      .map((server) => server.id),
  );
  return {
    status: "ready",
    builtins,
    tools: enabledMcpToolNames(input.servers, selected, input.bySession[key]),
  };
}

export function bindingMatches(
  server: McpServerView,
  serverId: string | null,
  workspaceId: string | null,
): boolean {
  const binding = server.binding;
  if (!binding || ["global", "server", "workspace"].includes(binding.scope)) return true;
  if (!serverId || binding.serverId !== serverId) return false;
  return binding.scope === "onlyServer" || (binding.scope === "onlyWorkspace" &&
    Boolean(workspaceId) && binding.workspaceId === workspaceId);
}

export function useMcpCapabilities(input: {
  workspaceId: string | null;
  serverId: string | null;
  sessionId: string | null;
  connected: boolean;
  active?: boolean;
}): McpCapabilityState {
  const { workspaceId, serverId, sessionId, connected, active = true } = input;
  const version = useMcpDataVersion();
  const bySession = useExtremeMcpSelection((state) => state.bySession);
  const setChoice = useExtremeMcpSelection((state) => state.setChoice);
  const [servers, setServers] = useState<McpServerView[] | null>(null);
  const [serversLoading, setServersLoading] = useState(true);
  const [serversError, setServersError] = useState<string | null>(null);
  const [checkingMcp, setCheckingMcp] = useState(false);
  const [checkFailures, setCheckFailures] = useState<Record<string, { message: string; updatedAt: number }>>({});
  const lastHealthCheck = useRef(0);
  const checkErrors = useMemo(() => {
    const errors: Record<string, string> = {};
    for (const server of servers ?? []) {
      const failure = checkFailures[server.id];
      if (server.enabled && failure && failure.updatedAt === server.updatedAt) errors[server.id] = failure.message;
    }
    return errors;
  }, [checkFailures, servers]);
  const checkRun = useRef(false);
  const liveSession = connected ? sessionId : null;
  const { probe, probing, probeFailed, refreshProbe } = useBuiltinMcpProbe(
    serverId, liveSession, active, import.meta.env.MODE !== "test",
  );
  const serversRef = useRef<McpServerView[] | null>(null);
  const loadVersion = useRef(0);
  const loadRef = useRef<Promise<McpServerView[]> | null>(null);

  const sessionKey = mcpSessionKey(workspaceId, serverId);

  const loadServers = useCallback(async () => {
    const requestId = ++loadVersion.current;
    setServersLoading(true);
    setServersError(null);
    const request = opsApi
      .mcpServerList()
      .then((list) => {
        const next = Array.isArray(list) ? list : [];
        if (requestId !== loadVersion.current) return next;
        // 先写 ref：首条消息会在 await 之后立刻读它，不能等下一帧重渲染。
        serversRef.current = next;
        setServers(next);
        return next;
      })
      .catch((cause: unknown) => {
        if (requestId !== loadVersion.current) throw cause;
        serversRef.current = null;
        setServers(null);
        setServersError(
          cause instanceof Error ? cause.message : String(cause),
        );
        throw cause;
      })
      .finally(() => {
        if (requestId === loadVersion.current) {
          setServersLoading(false);
          loadRef.current = null;
        }
      });
    loadRef.current = request;
    return request;
  }, []);

  // 连接列表：保存/测试/启停后由 `bumpMcpData()` 触发刷新。
  useEffect(() => {
    void loadServers().catch(() => undefined);
  }, [version, loadServers]);

  const checkMcp = useCallback(async (id?: string) => {
    if (!id) {
      if (checkRun.current) return;
      checkRun.current = true;
      setCheckingMcp(true);
    }
    try {
      const list = await (loadRef.current ?? serversRef.current ?? loadServers());
      const queue = list.filter((server) => server.enabled && (!id || server.id === id));
      const worker = async () => {
        while (queue.length) {
          const next = queue.shift();
          if (!next) break;
          const server = serversRef.current?.find((item) => item.id === next.id);
          if (!server?.enabled || server.updatedAt !== next.updatedAt) continue;
          try {
            await checkMcpServer(server.id);
            setCheckFailures((current) => {
              if (!current[server.id]) return current;
              const updated = { ...current };
              delete updated[server.id];
              return updated;
            });
            // 先完成的连接立刻刷新，不必等其它服务下载完。
            bumpMcpHealth();
          } catch (cause) {
            const message = cause instanceof Error ? cause.message : String(cause);
            setCheckFailures((current) => ({
              ...current, [server.id]: { message, updatedAt: server.updatedAt },
            }));
          }
        }
      };
      await Promise.all([worker(), worker()]);
    } catch {
      // loadServers exposes the list failure separately.
    } finally {
      if (!id) {
        checkRun.current = false;
        setCheckingMcp(false);
      }
    }
  }, [loadServers]);

  useEffect(() => {
    if (!active || import.meta.env.MODE === "test") return undefined;
    const run = () => {
      if (document.visibilityState === "hidden" || Date.now() - lastHealthCheck.current < 10 * 60_000) return;
      lastHealthCheck.current = Date.now();
      void checkMcp();
    };
    run();
    const timer = window.setInterval(run, 60_000);
    window.addEventListener("focus", run);
    document.addEventListener("visibilitychange", run);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", run);
      document.removeEventListener("visibilitychange", run);
    };
  }, [active, checkMcp]);

  const targetSession = useCallback((id: string | null) => {
    if (!id) return null;
    if (id === serverId) return liveSession;
    return useExtremeStore.getState().connections[id]?.sessionId ?? null;
  }, [liveSession, serverId]);

  /**
   * 按**目标对话 / 服务器**计算勾选，而不是读当前渲染的 sessionKey。
   * 新任务首条消息、排队任务和恢复执行都靠它拿到归属正确的工具。
   */
  const selectionFor = useCallback(
    (
      targetWorkspaceId: string | null,
      targetServerId: string | null,
      list: McpServerView[],
    ): McpSelectionResult => {
      const session = targetSession(targetServerId);
      return selectionForScope({
        workspaceId: targetWorkspaceId,
        serverId: targetServerId,
        servers: list,
        bySession: useExtremeMcpSelection.getState().bySession,
        probe: freshProbe(targetServerId, session),
        connected: Boolean(session),
      });
    },
    [targetSession],
  );

  const ensureSelection = useCallback(
    async (
      targetWorkspaceId: string | null,
      targetServerId: string | null,
    ): Promise<McpSelectionResult> => {
      const pending = pendingProbe(targetServerId, targetSession(targetServerId));
      if (pending) await pending;
      if (loadRef.current || (serversRef.current === null && !serversError)) {
        try {
          await (loadRef.current ?? loadServers());
          while (loadRef.current) await loadRef.current;
        } catch (cause) {
          return {
            status: "error",
            message:
              cause instanceof Error
                ? cause.message
                : "MCP 连接列表读取失败，请稍后重试",
          };
        }
      }
      if (serversError && !serversRef.current) {
        return {
          status: "error",
          message: `MCP 连接列表读取失败：${serversError}`,
        };
      }
      const list = serversRef.current;
      if (list === null) {
        return { status: "loading", message: "正在加载 MCP 连接…" };
      }
      return selectionFor(targetWorkspaceId, targetServerId, list);
    },
    [loadServers, selectionFor, serversError, targetSession],
  );

  const rows = useMemo<McpCapabilityRow[]>(() => {
    const builtinRows: McpCapabilityRow[] = BUILTIN_MCP_SKILLS.map((skill) => {
      const available = builtinAvailable(skill, probe, Boolean(liveSession));
      const id = `builtin:${skill.id}`;
      const status: McpCapabilityRow["status"] = !liveSession
        ? "disconnected"
        : available ? "ready"
        : probing ? "checking"
        : probeFailed ? "probe-error"
        : "unavailable";
      return {
        id,
        kind: "builtin",
        name: skill.name,
        source: "技能",
        detail: skill.detail,
        // 宿主机缺少客户端不代表服务不存在，容器和自定义安装仍可通过会话排查。
        probeHint: !probe ? undefined
          : status === "unavailable" && skill.requires ? MISSING_RUNTIME[skill.requires]
          : skill.id === "nginx" && !probe.nginx ? "宿主机未检测到 Nginx，仍可排查容器和自定义安装"
          : skill.id === "database" && !probe.database ? "宿主机未检测到数据库客户端，仍可排查容器和服务状态"
          : skill.id === "docker" && probe.docker && !probe.compose ? "Docker 已检测到，Compose 版本检查未通过"
          : undefined,
        available,
        enabled: chosen({ bySession }, sessionKey, id, available),
        status,
      };
    });

    const connectionRows: McpCapabilityRow[] = (servers ?? []).map((server) => {
      const bound = bindingMatches(server, serverId, workspaceId);
      const toolCount = server.tools.filter((tool) => tool.enabled && bySession[sessionKey]?.[toolChoice(server.id, tool.name)] !== false).length;
      const available =
        server.enabled &&
        bound &&
        server.status === "connected" &&
        toolCount > 0;
      const status: McpCapabilityRow["status"] = !server.enabled
        ? "off"
        : !bound
          ? "bound-away"
          : server.status === "error" || server.status === "tools_error"
            ? "error"
            : server.status !== "connected"
              ? "untested"
              : toolCount === 0
                ? "no-tools"
                : "ready";
      const id = `mcp:${server.id}`;
      return {
        id,
        kind: "mcp",
        name: server.name,
        source: server.transport === "stdio" ? "本地进程" : "远程 HTTP",
        detail: server.error || (server.transport === "stdio" ? server.command : server.url),
        available,
        enabled: chosen({ bySession }, sessionKey, id, available && server.defaultEnabled),
        status,
        toolCount,
        canEditBinding: !bound,
        bindingTarget: !bound ? server.binding.workspaceId || server.binding.serverId || undefined : undefined,
      };
    });

    return [...builtinRows, ...connectionRows];
  }, [bySession, liveSession, probe, probing, probeFailed, servers, sessionKey, serverId, workspaceId]);

  const selectedBuiltins = useMemo(
    () =>
      rows
        // 暂不可用的技能可以保持勾选（用户回来后仍记得），但不把对应工具
        // 提供给模型；否则等于在没有 Docker 的机器上"允许" Docker 能力。
        .filter((row) => row.kind === "builtin" && row.enabled && row.available)
        .map((row) => row.id.replace(/^builtin:/, "")),
    [rows],
  );

  const selectedIds = useMemo(
    () =>
      new Set(
        rows
          .filter((row) => row.kind === "mcp" && row.enabled && row.available)
          .map((row) => row.id.replace(/^mcp:/, "")),
      ),
    [rows],
  );

  const selectedToolNames = useMemo(
    () => enabledMcpToolNames(servers ?? [], selectedIds, bySession[sessionKey]),
    [servers, selectedIds, bySession, sessionKey],
  );

  const toggle = useCallback(
    (id: string, on: boolean) => setChoice(sessionKey, id, on),
    [sessionKey, setChoice],
  );

  const refresh = useCallback(() => {
    refreshProbe();
    void loadServers().catch(() => undefined);
  }, [loadServers, refreshProbe]);

  return {
    // 列表加载完成才算 ready；加载失败仍保留错误态，不能当成“没有工具”。
    ready: servers !== null && !serversLoading && !serversError,
    probing,
    probeFailed,
    refreshProbe,
    serversLoading,
    serversError,
    rows,
    selectedBuiltins,
    selectedToolNames,
    toggle,
    refresh,
    checkingMcp,
    checkMcp,
    checkErrors,
    ensureSelection,
    enabledCount: rows.filter((row) => row.enabled && row.available).length,
  };
}
