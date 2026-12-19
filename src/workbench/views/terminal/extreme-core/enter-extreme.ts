/**
 * 从超能之外进入超能模式。
 *
 * 超能的所有命令都跑在一条 SSH 连接上。首页与服务器右键菜单没有现成的终端
 * 标签，所以入口统一走这里：
 *
 * 1. 复用这台服务器上**已经连上**的会话（终端 / 监控 / 服务管理等都算）——
 *    但必须用后端真实状态确认，不能只看本地标着的 `connected`；
 * 2. 没有就建一条只跑命令的会话（无 PTY，不在服务器上占一个 shell）；
 * 3. 连上之后再 `enter`，首页指定的对话再 `openWorkspace` 切过去。
 *
 * 主机指纹照常交给全局 `useSessionStore` 的挑战流程，绝不静默信任。
 *
 * 同一台服务器上的并发入口只发起一次连接：首页连点两下不该在服务器上留
 * 两条会话。
 */
import { listen } from "@tauri-apps/api/event";
import { i18n } from "@/i18n";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import type { ServerRecord } from "@/api/types/servers";
import type { SshConnectResult, TransientAuth } from "@/api/types/ssh";
import { pushErrorToast } from "@/components/ui/toast";
import { sshClosedEvent } from "@/lib/events";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";

export type ExtremeEntryServer = Pick<
  ServerRecord,
  "id" | "name" | "host" | "port" | "username" | "credential_id"
>;

export interface EnterExtremeOptions {
  /** 直接打开这条对话（首页最近对话）。 */
  workspaceId?: string;
  /** 创建一条绑定到目标服务器的新对话。 */
  newWorkspace?: boolean;
  /**
   * 强制新建连接（超能里的「重新连接」）。
   *
   * 不复用仍标着 `connected` 的旧会话：它可能只是"还没收到断开事件"的死连接，
   * 复用它等于把新命令继续发进黑洞。
   */
  reconnect?: boolean;
  /** 连接被主机指纹确认拦住时回调，方便当前页面给出明确引导。 */
  onChallenge?: () => void;
  /** 连接失败时回调错误摘要，供调用方在断连横幅就地呈现原因。 */
  onError?: (message: string) => void;
}

/** 这台服务器上已经连上的会话（任何一个模块建的都算）。 */
export function connectedSessionFor(serverId: string): string | null {
  const sessions = useSessionStore.getState().sessions;
  for (const session of Object.values(sessions)) {
    if (session.serverId === serverId && session.status === "connected") {
      return session.sessionId;
    }
  }
  return null;
}

function openExtreme(server: ExtremeEntryServer, sessionId: string, options: EnterExtremeOptions) {
  const detail = `${server.username}@${server.host}:${server.port}`;
  const store = useExtremeStore.getState();
  // 新建任务沿用进入前的左栏开合：不要因为切到一台没有历史的服务器就把侧栏折起来。
  store.enter(server.id, server.name, sessionId, detail, { keepRail: Boolean(options.newWorkspace) });
  if (options.workspaceId) useExtremeStore.getState().openWorkspace(options.workspaceId);
  if (options.newWorkspace) useExtremeStore.getState().addWorkspace([]);
}

/** 等用户确认指纹的那条结果（目标 / 跳板机两种都算）。 */
export type HostKeyChallengeResult =
  | Extract<SshConnectResult, { status: "host_key_unknown" }>
  | Extract<SshConnectResult, { status: "host_key_changed" }>;

/**
 * 一次建连尝试的结果。
 *
 * `challenge` 不在这里弹窗：调用方决定重试逻辑（测试连接重测草稿，正式连接
 * 重新建连），本模块只负责把"哪个端点、什么指纹"原样交出去。
 */
export type ConnectAttempt =
  /** `reused`：直接复用了已有活连接（不是这次新建的）。 */
  | { kind: "connected"; sessionId: string; reused?: boolean }
  | { kind: "challenge"; sessionId: string; result: HostKeyChallengeResult }
  | { kind: "error"; message: string };

/**
 * 把主机指纹挑战交给全局确认框。
 *
 * `retry` 是"用户信任后要重跑的那次尝试"，由调用方提供；`cancel` 对应拒绝 /
 * 关闭。指纹永远保存到**挑战端点**（跳板机）名下，而不是目标服务器名下。
 */
export function raiseHostKeyChallenge(
  result: HostKeyChallengeResult,
  handlers: { retry: () => void; cancel?: () => void; onError?: (message: string) => void },
): void {
  const isJumpHop =
    `${result.challenge_host}:${result.challenge_port}` !== `${result.host}:${result.port}`;
  useSessionStore.getState().raiseChallenge({
    sessionId: result.session_id,
    kind: result.status === "host_key_changed" ? "changed" : "unknown",
    challengeHost: result.challenge_host,
    challengePort: result.challenge_port,
    targetHost: result.host,
    targetPort: result.port,
    isJumpHop,
    fingerprint: result.fingerprint,
    fingerprintType: result.fingerprint_type,
    knownFingerprint:
      result.status === "host_key_changed" ? result.known_fingerprint : undefined,
    retry: handlers.retry,
    onError: handlers.onError,
    cancel: () => handlers.cancel?.(),
  });
}

/**
 * 以**真实状态**复用一个已连接会话；死连接会被清掉并返回 `null`。
 *
 * 只信本地 store 的 `status === "connected"` 会踩到"断开事件还没到"的空档：
 * 界面以为还连着，命令全进了黑洞。
 */
export async function liveSessionFor(serverId: string): Promise<string | null> {
  const ready = connectedSessionFor(serverId);
  if (!ready) return null;
  const alive = await opsApi.sshStatus(ready).catch(() => false);
  if (alive) return ready;
  useSessionStore.getState().remove(ready);
  return null;
}

/**
 * 建立一条只跑命令的会话（无 PTY），**不**切换界面。
 *
 * 新建任务页用它保持页面、先连接、成功后再进入对话；失败时页面还在，能改
 * 配置或重试。`transient` 只用于这一次连接，不保存。
 */
export async function connectExtremeSession(
  server: ExtremeEntryServer,
  options: {
    /** 默认 true：已有活连接直接复用。 */
    reuse?: boolean;
    reconnect?: boolean;
    transient?: TransientAuth;
    signal?: AbortSignal;
  } = {},
): Promise<ConnectAttempt> {
  if (options.reconnect) {
    const ready = connectedSessionFor(server.id);
    if (ready) {
      void opsApi.sshDisconnect(ready).catch(() => undefined);
      useSessionStore.getState().remove(ready);
    }
  } else if (options.reuse !== false) {
    const ready = await liveSessionFor(server.id);
    if (ready) return { kind: "connected", sessionId: ready, reused: true };
  }

  if (options.signal?.aborted) return { kind: "error", message: i18n.t("已取消重连") };
  const sessionId = crypto.randomUUID();
  const auth = options.transient ?? {};
  useSessionStore.getState().register({
    sessionId,
    tabId: `extreme:${server.id}`,
    title: server.name,
    subtitle: `${server.host}:${server.port}`,
    serverId: server.id,
  });

  const cancel = () => {
    useSessionStore.getState().remove(sessionId);
    void opsApi.sshDisconnect(sessionId).catch(() => undefined);
  };
  options.signal?.addEventListener("abort", cancel, { once: true });
  try {
    const result = await opsApi.sshConnectMonitor({
      sessionId,
      serverId: server.id,
      credentialId: server.credential_id ?? undefined,
      password: auth.password,
      privateKey: auth.privateKey,
      passphrase: auth.passphrase,
    });

    if (options.signal?.aborted) {
      // The IPC result can already be queued when cancellation arrives.
      if (result.status === "connected") cancel();
      return { kind: "error", message: i18n.t("已取消重连") };
    }
    if (result.status === "connected") {
      /*
       * 确认实际连到的就是这台服务器：配置被改过 / 会话串线时，宁可断开报错，
       * 也不要把命令发到另一台机器上。
       */
      const expectedHost = server.host.trim().toLowerCase();
      const actualHost = result.host.trim().toLowerCase();
      if (actualHost !== expectedHost || result.port !== Number(server.port)) {
        void opsApi.sshDisconnect(sessionId).catch(() => undefined);
        useSessionStore.getState().remove(sessionId);
        return {
          kind: "error",
          message: i18n.t("连接到的目标与所选服务器不一致（{{actual}}），已断开", {
            actual: `${result.host}:${result.port}`,
          }),
        };
      }
      useSessionStore.getState().setStatus(sessionId, "connected", { connectedAt: Date.now() });
      watchClose(sessionId, server.id);
      return { kind: "connected", sessionId };
    }

    useSessionStore.getState().setStatus(sessionId, "error", {
      error: i18n.t("等待确认主机指纹"),
    });
    return { kind: "challenge", sessionId, result };
  } catch (cause) {
    const message = toErrorMessage(cause);
    useSessionStore.getState().setStatus(sessionId, "error", { error: message });
    if (options.signal) useSessionStore.getState().remove(sessionId);
    return { kind: "error", message };
  } finally {
    options.signal?.removeEventListener("abort", cancel);
  }
}

/** 用一条**已经建立**的会话进入超能（不重复连接）。 */
export function enterExtremeWithSession(
  server: ExtremeEntryServer,
  sessionId: string,
  options: EnterExtremeOptions = {},
): void {
  openExtreme(server, sessionId, options);
}

/** 同一台服务器的并发进入共用一个连接过程。 */
const inflight = new Map<string, Promise<boolean>>();

/** 自建会话的断开监听：没有视图组件替它收尾，必须自己把状态清干净。 */
const closedWatchers = new Map<string, () => void>();

function watchClose(sessionId: string, serverId: string) {
  let closed = false;
  void listen<string>(sshClosedEvent(sessionId), (event) => {
    closed = true;
    closedWatchers.get(sessionId)?.();
    closedWatchers.delete(sessionId);
    useSessionStore.getState().remove(sessionId);
    const store = useExtremeStore.getState();
    // 晚到的旧连接关闭事件不能清掉同一台服务器的新连接。
    if (store.connections[serverId]?.sessionId === sessionId) {
      store.markDisconnected(serverId, event?.payload === "user");
    }
  }).then((unlisten) => {
    // 极快断开：listen 还没落定时事件已经来过，直接注销。
    if (closed) unlisten();
    else closedWatchers.set(sessionId, unlisten);
  });
}

async function connectAndEnter(
  server: ExtremeEntryServer,
  options: EnterExtremeOptions,
): Promise<boolean> {
  const attempt = await connectExtremeSession(server, { reconnect: options.reconnect });

  if (attempt.kind === "connected") {
    openExtreme(server, attempt.sessionId, options);
    return true;
  }

  if (attempt.kind === "challenge") {
    options.onChallenge?.();
    raiseHostKeyChallenge(attempt.result, {
      retry: () => {
        // 确认指纹后这一条旧记录没有价值了，避免会话列表里多一条 error。
        useSessionStore.getState().remove(attempt.sessionId);
        void enterExtremeForServer(server, options);
      },
      cancel: () => {
        useSessionStore.getState().setStatus(attempt.sessionId, "closed");
        useSessionStore.getState().remove(attempt.sessionId);
      },
    });
    return false;
  }

  options.onError?.(attempt.message);
  pushErrorToast(new Error(attempt.message), {
    title: options.reconnect
      ? i18n.t("重新连接 {{name}} 失败", { name: server.name })
      : i18n.t("无法连接到 {{name}}，超能模式打不开", { name: server.name }),
  });
  return false;
}

/**
 * 进入超能并绑到这台服务器；有 `workspaceId` 时直接打开那条对话。
 *
 * 连接失败 / 等指纹确认时返回 `false`，界面保持原样（不会出现一个没有连接的
 * 超能空壳）。
 */
export async function enterExtremeForServer(
  server: ExtremeEntryServer,
  options: EnterExtremeOptions = {},
): Promise<boolean> {
  if (options.reconnect) {
    const ready = connectedSessionFor(server.id);
    if (ready) {
      // 主动丢弃旧连接：它的状态可能已经过期，重连必须真的重新握手。
      void opsApi.sshDisconnect(ready).catch(() => undefined);
      useSessionStore.getState().remove(ready);
    }
  } else {
    // 复用前先用后端状态确认真的还连着：本地 `connected` 可能只是断开事件没到。
    const ready = await liveSessionFor(server.id);
    if (ready) {
      openExtreme(server, ready, options);
      return true;
    }
  }

  const pending = inflight.get(server.id);
  if (pending) {
    return pending.then((ok) => {
      if (!ok) return false;
      const sessionId = connectedSessionFor(server.id);
      if (!sessionId) return false;
      openExtreme(server, sessionId, options);
      return true;
    });
  }

  const task = connectAndEnter(server, options).finally(() => {
    inflight.delete(server.id);
  });
  inflight.set(server.id, task);
  return task;
}

/**
 * 首页「最近对话」：按对话自己的服务器进入。
 *
 * 服务器配置已经被删 / 旧记录没有归属时**只读打开**，不猜一台服务器绑上去
 * 继续执行（那等于把命令打到错的机器上）。
 */
export function openExtremeWorkspace(workspaceId: string): boolean {
  const entry = useExtremeStore.getState().workspaces.find((item) => item.id === workspaceId);
  if (!entry) return false;
  if (entry.databaseProfileId) {
    const state = useExtremeStore.getState();
    state.openWorkspace(workspaceId);
    state.openExtremeMode();
    return true;
  }
  const server = entry.serverId
    ? useDomainStore.getState().servers.find((item) => item.id === entry.serverId)
    : undefined;
  if (server && !connectedSessionFor(server.id)) {
    // Show history immediately. The Work setting governs whether to start SSH.
    const state = useExtremeStore.getState();
    state.openWorkspace(workspaceId);
    state.openExtremeMode();
    return true;
  }
  if (server) {
    void enterExtremeForServer(server, { workspaceId });
    return true;
  }
  const store = useExtremeStore.getState();
  // 不传 host：`enter` 的"同目标接管"会按 host 去认领记录，这里没有真实
  // 服务器可绑，传了反而会把一条未关联的历史改写成伪服务器。
  store.enter(entry.serverId ?? `history:${entry.id}`, entry.server, "", null);
  useExtremeStore.getState().openWorkspace(workspaceId);
  return true;
}
