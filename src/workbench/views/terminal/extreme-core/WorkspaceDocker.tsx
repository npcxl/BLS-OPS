import { useLayoutEffect, useRef, useState } from "react";
import { opsApi } from "@/api/ops-api";
import type { ContainerConfig, ContainerInfo, DockerSnapshot } from "@/api/types/containers";
import { Container, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { useExtremeStore, type WorkspacePane } from "@/stores/extreme-store";
import { effectivePermission, useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { isInspectionMode, useInspectionMode } from "@/stores/inspection-store";
import { ContainerConfigDialog } from "../../project/container-config-dialog";
import { useOpsLanguage } from "./view/ops-language";

type Action = "start" | "stop" | "restart";
type Pending = { container: ContainerInfo; action: Action };

export function WorkspaceDocker({ owner, serverId, server, sessionId, tab = "docker", visible = true }: {
  tab?: WorkspacePane; visible?: boolean;
  owner: string; serverId: string | null; server: string; sessionId: string | null;
}) {
  const l = useOpsLanguage();
  const [data, setData] = useState<DockerSnapshot>();
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [config, setConfig] = useState<ContainerConfig | null>(null);
  const [logs, setLogs] = useState<{ id: string; text: string }>();
  const [pending, setPending] = useState<Pending>();
  const permission = useExtremePermissionsStore(s => effectivePermission(s, owner, serverId));
  const inspection = useInspectionMode();
  const restricted = inspection || permission === "readonly";
  const lock = useRef(false);
  const alive = useRef(true);
  const view = useRef(0);
  const verbs = { start: l("启动", "Start"), stop: l("停止", "Stop"), restart: l("重启", "Restart") };
  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);
  useLayoutEffect(() => { if (restricted) setPending(undefined); }, [restricted]);

  useLayoutEffect(() => {
    if (!visible) {
      view.current++;
      setPending(undefined);
      setConfig(null);
      setLogs(undefined);
    }
  }, [visible]);

  function sameSession() {
    const s = useExtremeStore.getState();
    return alive.current && s.workspaceId === owner && s.sessionId === sessionId && s.serverId === serverId;
  }

  function current() {
    const s = useExtremeStore.getState();
    return sameSession() && s.paneTab === tab && s.paneView !== "hidden";
  }

  async function run(work: (session: string, inView: () => boolean) => Promise<void>) {
    if (!sessionId || !current() || lock.current) return;
    lock.current = true;
    setBusy(true);
    setNotice("");
    setError("");
    const started = view.current;
    const inView = () => started === view.current && current();
    try {
      await work(sessionId, inView);
    } catch {
      if (inView()) setError(l("读取失败，请检查 SSH 连接和 Docker 权限。", "Could not read Docker data. Check SSH and Docker permissions."));
    } finally {
      lock.current = false;
      if (alive.current) setBusy(false);
    }
  }

  async function refresh(session: string) {
    setLogs(undefined);
    setData(undefined);
    const next = await opsApi.dockerSnapshot(session);
    if (sameSession()) setData(next);
  }

  function requestAction(target: Pending, approved = false) {
    const { action, container } = target;
    if (approved) setPending(undefined);
    if (lock.current || !current() || isInspectionMode() || !data?.containers.includes(container)) return;
    const mode = effectivePermission(useExtremePermissionsStore.getState(), owner, serverId);
    if (mode === "readonly") return;
    if (mode === "ask" && !approved) {
      setPending(target);
      return;
    }
    void run(async (session, inView) => {
      // The pre-action snapshot is no longer a safe basis for another action.
      setLogs(undefined);
      setData(undefined);
      try {
        await opsApi.dockerContainerAction(session, action, container.id);
      } catch {
        if (sameSession()) {
          setError(l("未确认操作结果，请刷新容器状态后再决定是否重试。", "Outcome unconfirmed. Refresh the container status before retrying."));
        }
        return;
      }
      if (!sameSession()) return;
      setNotice(container.name + " · " + verbs[action] + l("命令已完成", " command completed"));
      if (inView()) await refresh(session);
    });
  }

  const containers = data?.available ? data.containers : [];
  const matches = containers.filter(item => [item.name, item.image, item.id].join(" ").toLowerCase().includes(query.trim().toLowerCase()));
  const running = containers.filter(c => c.state === "running").length;
  if (!visible) return null;
  return <section className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3 text-13">
    <header className="flex items-center gap-2">
      <Container size={17}/><h3 className="mr-auto min-w-0 truncate font-medium">Docker · {server}</h3>
      <Button size="sm" variant="secondary" disabled={!sessionId || busy || !!pending} onClick={() => void run(refresh)}>
        <RefreshCw size={13} className={busy ? "animate-spin" : ""}/>{data ? l("刷新", "Refresh") : l("读取容器", "Load containers")}
      </Button>
    </header>
    {!sessionId ? <p>{l("请先连接当前服务器", "Connect to this server first")}</p> :
      restricted && <p className="text-12 text-fg-muted">{l("只读或巡检模式下不能更改容器状态。", "Container changes are disabled in read-only or inspection mode.")}</p>}
    {notice && <p role="status" className="break-words text-12">{notice}</p>}
    {error && <p role="alert" className="text-12 text-danger">{error}</p>}
    {busy && <p role="status" className="text-fg-muted">{l("正在处理…", "Working…")}</p>}
    {!data && !busy && !error && sessionId && <p className="py-6 text-center text-12 text-fg-muted">
      {notice ? l("请重新读取容器，核对当前状态。", "Reload containers to verify their current status.")
        : l("读取当前服务器的容器、运行状态和资源使用情况。", "Load container status and resource use on this server.")}</p>}
    {data && !data.available && <p className="break-words text-warning">{data.unavailable_reason || l("Docker 不可用", "Docker unavailable")}</p>}
    {data?.available && <>
      <div className="flex flex-wrap items-center gap-2 text-12 text-fg-muted">
        <span>{l("运行中", "Running")} {running} / {containers.length}</span>
        <input type="search" value={query} onChange={e => setQuery(e.target.value)} placeholder={l("搜索容器或镜像", "Find a container or image")}
          aria-label={l("搜索容器或镜像", "Find a container or image")} className="min-w-0 flex-1 rounded-lg bg-fg/[0.05] px-3 py-2 text-fg"/>
      </div>
      {!matches.length && <p>{containers.length ? l("没有匹配的容器", "No matches") : l("没有容器", "No containers")}</p>}
      <div className="divide-y divide-line/70">
        {matches.map(item => {
          const stats = data.stats.find(s => s.name === item.name);
          const actions: Action[] = item.state === "running" ? ["restart", "stop"]
            : ["created", "exited"].includes(item.state) ? ["start"] : [];
          return <article className="space-y-1.5 py-3" key={item.id}>
            <div className="flex items-start justify-between gap-2">
              <strong className="min-w-0 break-all font-medium">{item.name}</strong>
              <span className={item.state === "running" ? "text-12 text-success" : "text-12 text-fg-muted"}>{item.state}</span>
            </div>
            <p className="break-all text-12 text-fg-muted">{item.image} · {item.short_id}</p>
            {item.ports && <p className="break-words text-12 text-fg-muted">{item.ports}</p>}
            {stats && <p className="text-12 tabular-nums">CPU {stats.cpu_percent.toFixed(1)}% · {l("内存", "Memory")} {stats.memory_usage}</p>}
            <div className="flex flex-wrap gap-1">
              <Button size="xs" disabled={busy} onClick={() => void run(async (session, inView) => {
                const info = await opsApi.dockerInspectContainer(session, item.id);
                if (inView()) setConfig(info);
              })}>{l("配置", "Config")}</Button>
              <Button size="xs" disabled={busy} onClick={() => {
                if (logs?.id === item.id) { setLogs(undefined); return; }
                void run(async (session, inView) => {
                  const text = await opsApi.dockerLogs(session, item.id, 100);
                  if (inView()) setLogs({ id: item.id, text });
                });
              }}>{logs?.id === item.id ? l("收起日志", "Hide logs") : l("日志", "Logs")}</Button>
              {actions.map(action => <Button key={action} size="xs" variant="secondary" disabled={restricted || busy || !item.id}
                onClick={() => requestAction({ action, container: item })}>{verbs[action]}</Button>)}
            </div>
            {logs?.id === item.id && <pre className="max-h-60 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-fg/[0.04] p-2 text-11">
              {logs.text || l("暂无日志", "No logs")}</pre>}
          </article>;
        })}
      </div>
    </>}
    {config && <ContainerConfigDialog open config={config} onClose={() => setConfig(null)}/>}
    {pending && <ConfirmDialog open danger={pending.action !== "start"}
      title={verbs[pending.action] + l("容器", " container")} confirmLabel={verbs[pending.action]}
      description={<div className="space-y-2 break-all"><p>{server} · {pending.container.name} · {pending.container.short_id}</p>
        <p>{pending.action === "start" ? l("将启动该容器的进程。", "Start the processes in this container.")
          : l("此操作会中断容器提供的服务。", "This will interrupt services in this container.")}</p></div>}
      onCancel={() => setPending(undefined)} onConfirm={() => requestAction(pending, true)}/>}
  </section>;
}
