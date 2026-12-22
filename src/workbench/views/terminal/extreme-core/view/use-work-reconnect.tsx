import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useSessionStore } from "@/stores/session-store";
import { CredentialForm } from "@/workbench/credential-form";
import { ServerForm } from "@/workbench/server-list/ServerForm";
import { connectExtremeSession, raiseHostKeyChallenge } from "../enter-extreme";

const delays = [1000, 2000, 4000, 8000, 12000];
export function authenticationProblem(message: string) {
  return /认证|密码|凭据|密钥|私钥|口令|authenticat|permission denied|credential|passphrase|password|publickey|private key|keyring/i.test(
    message,
  );
}
function transientFailure(message: string) {
  return (
    !authenticationProblem(message) &&
    /超时|网络|拒绝连接|连接被拒绝|无法连接|连接重置|连接断开|不可达|解析失败|timed? ?out|network|connection (refused|reset|closed|aborted)|unreachable|dns|broken pipe|eof|disconnect|broken|socket|pipe|channel|reset|abort|os error 1006/i.test(
      message,
    )
  );
}

type RunState = { id: string; attempt: number; remaining: number; waitingKey?: boolean };
type Stop = { error?: string; cancelled?: boolean };
export function useWorkReconnect(
  visible: boolean,
  retrying: React.RefObject<Set<string>>,
) {
  const { t } = useTranslation();
  const serverId = useExtremeStore((s) => s.serverId);
  const sessionId = useExtremeStore((s) => s.sessionId);
  const workspaceId = useExtremeStore((s) => s.workspaceId);
  const manual = useExtremeStore((s) => !!serverId && !!s.manualDisconnects?.[serverId]);
  const target = useDomainStore((s) => s.servers.find((server) => server.id === serverId));
  const credential = useDomainStore((s) => s.credentials.find((c) => c.id === target?.credential_id));
  const shared = useDomainStore(
    (s) =>
      s.servers.filter((server) => server.credential_id && server.credential_id === target?.credential_id)
        .length,
  );
  const auto = useExtremeSettingsStore((s) => s.autoReconnect);
  const stops = useRef(new Map<string, Stop>());
  const [state, setState] = useState<RunState>();
  const [success, setSuccess] = useState<{ id: string; name: string }>();
  const [edit, setEdit] = useState<{ id: string; kind: "server" | "credential" }>();
  const controller = useRef<AbortController | null>(null);
  const [request, setRequest] = useState<{ id: string }>();
  const [revision, bump] = useState(0);
  const stopped = serverId ? stops.current.get(serverId) : undefined;
  const running = serverId && !sessionId && state?.id === serverId ? state : undefined;
  const other = useSessionStore(
    (s) =>
      !!serverId &&
      !sessionId &&
      Object.values(s.sessions).some((item) => item.serverId === serverId && item.status === "connecting"),
  );
  const editing = !!edit && edit.id === serverId && !sessionId && visible;

  const cancel = useCallback(() => {
    if (!serverId) return;
    stops.current.set(serverId, { cancelled: true });
    controller.current?.abort();
    setState(undefined);
    setRequest(undefined);
    bump((v) => v + 1);
  }, [serverId]);
  const reconnect = useCallback(() => {
    const store = useExtremeStore.getState();
    if (!serverId || store.serverId !== serverId || store.sessionId || controller.current || other) return;
    stops.current.delete(serverId);
    setRequest({ id: serverId });
  }, [serverId, other]);

  useEffect(() => {
    if (!success) return;
    const timer = window.setTimeout(() => setSuccess(undefined), 2000);
    return () => window.clearTimeout(timer);
  }, [success]);

  // Non-PTY sessions don't have a terminal reader to report an unexpected close.
  useEffect(() => {
    if (!visible || !serverId || !sessionId) return;
    let checking = false,
      disposed = false;
    const check = async () => {
      if (checking) return;
      checking = true;
      try {
        const alive = await opsApi.sshStatus(sessionId);
        const store = useExtremeStore.getState();
        if (!disposed && alive === false && store.connections[serverId]?.sessionId === sessionId) {
          useSessionStore.getState().remove(sessionId);
          store.markDisconnected(serverId);
        }
      } catch {
        /* An IPC error alone does not establish that SSH closed. */
      } finally {
        checking = false;
      }
    };
    const timer = window.setInterval(() => void check(), 6000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [visible, serverId, sessionId]);

  const id = target?.id;
  const signature =
    target &&
    JSON.stringify([target.host, target.port, target.username, target.credential_id, target.proxy_jump_id]);
  useEffect(() => {
    setState(undefined);
    if (sessionId && serverId) stops.current.delete(serverId);
    if (!visible || sessionId || !id || editing || (!workspaceId && request?.id !== id)) {
      setRequest(undefined);
      return;
    }
    const explicit = request?.id === id;
    if (stops.current.has(id) || (!explicit && (!auto || manual))) return;
    const control = new AbortController();
    controller.current = control;
    let timer: number | undefined;
    let challengeId: string | undefined;
    const current = () => {
      const work = useExtremeStore.getState();
      return (
        !control.signal.aborted &&
        work.active &&
        work.serverId === id &&
        !work.sessionId &&
        (!!work.workspaceId || explicit)
      );
    };
    function stop(error?: string) {
      if (!id || !current()) return;
      stops.current.set(id, error ? { error } : { cancelled: true });
      controller.current = null;
      setState(undefined);
      setRequest(undefined);
      bump((v) => v + 1);
    }
    function schedule(index: number, delay: number) {
      const deadline = Date.now() + delay;
      function tick() {
        if (!current()) return;
        const left = Math.max(0, deadline - Date.now());
        setState({ id: id!, attempt: index + 1, remaining: Math.ceil(left / 1000) });
        if (left > 0) timer = window.setTimeout(tick, Math.min(1000, left));
        else void run(index).catch((err) => stop(toErrorMessage(err)));
      }
      tick();
    }
    async function run(index: number) {
      if (!id || !current()) return;
      const work = useExtremeStore.getState();
      const sessions = useSessionStore.getState();
      if (
        (work.workspaceId && retrying.current.has(work.workspaceId)) ||
        Object.values(sessions.sessions).some((s) => s.serverId === id && s.status === "connecting")
      ) {
        schedule(index, 1000);
        return;
      }
      const record = useDomainStore.getState().servers.find((s) => s.id === id);
      if (!record) return stop(t("原服务器不可用"));
      const attempt = await connectExtremeSession(record, { reuse: false, signal: control.signal });
      if (!current()) {
        if (attempt.kind !== "error") {
          useSessionStore.getState().remove(attempt.sessionId);
          if (attempt.kind === "connected")
            void opsApi.sshDisconnect(attempt.sessionId).catch(() => undefined);
        }
        return;
      }
      if (attempt.kind === "error") {
        if (auto && index + 1 < delays.length && transientFailure(attempt.message))
          schedule(index + 1, delays[index + 1]);
        else stop(attempt.message);
        return;
      }
      if (attempt.kind === "challenge") {
        if (useSessionStore.getState().challenge) {
          useSessionStore.getState().remove(attempt.sessionId);
          return stop(t("请先完成其他连接的指纹确认"));
        }
        challengeId = attempt.sessionId;
        setState({ id, attempt: index + 1, remaining: 0, waitingKey: true });
        const clear = () => {
          useSessionStore.getState().remove(attempt.sessionId);
          challengeId = undefined;
        };
        raiseHostKeyChallenge(attempt.result, {
          retry: () => {
            clear();
            if (current()) schedule(index, 0);
          },
          cancel: () => {
            clear();
            stop();
          },
          onError: (error) => {
            clear();
            stop(error);
          },
        });
        return;
      }
      const latest = useDomainStore.getState().servers.find((s) => s.id === id);
      if (
        !latest ||
        latest.host !== record.host ||
        latest.port !== record.port ||
        latest.username !== record.username ||
        latest.credential_id !== record.credential_id ||
        latest.proxy_jump_id !== record.proxy_jump_id
      ) {
        useSessionStore.getState().remove(attempt.sessionId);
        void opsApi.sshDisconnect(attempt.sessionId).catch(() => undefined);
        return stop(t("连接配置已变化，请重新连接"));
      }
      // Bind to the currently visible conversation on this server, never reopen an old tab.
      useExtremeStore
        .getState()
        .enter(id, latest.name, attempt.sessionId, latest.username + "@" + latest.host + ":" + latest.port);
      void opsApi
        .aiAgentRebindSession?.({ server: latest.name, serverId: id, sessionId: attempt.sessionId })
        ?.catch(() => undefined);
      setSuccess({ id, name: latest.name });
    }
    schedule(0, explicit ? 0 : delays[0]);
    return () => {
      control.abort();
      if (controller.current === control) controller.current = null;
      window.clearTimeout(timer);
      if (challengeId) {
        if (useSessionStore.getState().challenge?.sessionId === challengeId)
          useSessionStore.setState({ challenge: null });
        useSessionStore.getState().remove(challengeId);
      }
    };
  }, [
    visible,
    id,
    signature,
    serverId,
    sessionId,
    Boolean(workspaceId),
    manual,
    auto,
    request,
    editing,
    revision,
    retrying,
    t,
  ]);

  const close = () => setEdit(undefined);
  const saved = () => {
    close();
    if (useExtremeStore.getState().serverId === serverId) reconnect();
  };
  const editor =
    editing &&
    target &&
    (edit?.kind === "credential" && credential ? (
      <CredentialForm
        key={credential.id}
        credential={credential}
        onSaved={saved}
        onClose={close}
        saveLabel={t("保存并重连")}
        sharedCount={shared}
      />
    ) : (
      <ServerForm
        key={target.id}
        server={target}
        onSaved={saved}
        onClose={close}
        saveLabel={t("保存并重连")}
      />
    ));
  return {
    reconnect,
    cancel,
    editor,
    running,
    reconnecting: !!running || other,
    error: !sessionId && !running ? stopped?.error : undefined,
    cancelled: !sessionId && !running && (stopped?.cancelled || manual),
    success: sessionId && success?.id === serverId ? success?.name : undefined,
    onEdit: target ? () => setEdit({ id: target.id, kind: "server" }) : undefined,
    onCredential: target && credential ? () => setEdit({ id: target.id, kind: "credential" }) : undefined,
  };
}
