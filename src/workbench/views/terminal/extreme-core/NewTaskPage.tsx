import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { DatabaseTask } from "./DatabaseTask";
import { Database, Plus, Server, X } from "@/components/icons";
import { opsApi, type ServerRecord } from "@/api/ops-api";
import type { TransientAuth } from "@/api/types/ssh";
import { Button } from "@/components/ui/button";
import { ErrorState } from "@/components/ui/error-state";
import { Input } from "@/components/ui/input";
import { EmptyState } from "@/components/ui/empty-state";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import { PageHeader, PageScroll, PageSurface } from "@/workbench/page-layout";
import { SettingsSidebar } from "@/workbench/SettingsLayout";
import { InfoRow, ListGroup } from "@/workbench/settings-parts";
import { ServerForm } from "@/workbench/server-list/ServerForm";
import {
  connectExtremeSession,
  enterExtremeWithSession,
  raiseHostKeyChallenge,
  type ConnectAttempt,
} from "./enter-extreme";

/**
 * 「新建任务」页：左边选服务器（或添加服务器），右边确认 / 填写配置。
 *
 * 连接发生在**页面还开着**的时候：失败就留在这里改配置或重试，不会先把页面
 * 关掉、再在后台悄悄连接——那样失败时用户已经丢了上下文。
 */
export function NewTaskPage({
  initialForm,
  currentServerId,
  onEntered,
  onCancel,
}: {
  currentServerId: string | null;
  initialForm?: "server" | "create" | "list";
  /** 已经进入对话，父级可以关闭本页。 */
  onEntered?: () => void;
  onCancel?: () => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((state) => state.servers);
  const [sshEngine, setSshEngine] = useState("");
  const [database, setDatabase] = useState<"create" | "list" | null>(initialForm === "server" ? null : initialForm ?? null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState(currentServerId);
  const [draft, setDraft] = useState<ServerRecord | null>(() => initialForm === "server" ? emptyServer() : null);
  const [enter, setEnter] = useState<{
    phase: "idle" | "connecting" | "challenge" | "error";
    message?: string;
  }>({ phase: "idle" });
  const entering = useRef(false);
  const enterRef = useRef<((server: ServerRecord) => Promise<void>) | null>(null);
  /** 本页发起过的会话：页面关闭时只清掉属于自己的指纹确认弹窗。 */
  const ownedSessions = useRef<Set<string>>(new Set());
  const selectedIdRef = useRef(selectedId);
  selectedIdRef.current = selectedId;
  const draftRef = useRef(draft);
  draftRef.current = draft;
  /** 页面已关闭：晚到的连接结果只能被回收，不能把界面带到别处。 */
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      const challenge = useSessionStore.getState().challenge;
      if (challenge && ownedSessions.current.has(challenge.sessionId)) {
        useSessionStore.setState({ challenge: null });
      }
    };
  }, []);

  const needle = query.trim().toLowerCase();
  /*
   * 搜索只过滤左侧列表，**不能**拿过滤结果找当前选择：输入一个不匹配的词
   * 就会让右侧已选服务器的详情凭空消失。
   */
  const visible = servers.filter((server) =>
    [server.name, server.host, server.username].join(" ").toLowerCase().includes(needle),
  );
  const selected = servers.find((server) => server.id === selectedId) ?? null;

  // 选中的服务器被删掉：明确回到"未选择"，而不是停在一个空详情上。
  useEffect(() => {
    if (selectedId && !servers.some((server) => server.id === selectedId)) {
      setSelectedId(null);
      setEnter({ phase: "idle" });
    }
  }, [servers, selectedId]);

  // Esc 返回原对话（编辑新增服务器表单时留给表单自己处理）。
  useEffect(() => {
    if (!onCancel || draft || database) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      onCancel();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [draft, onCancel, database]);

  const dropSession = (sessionId?: string) => {
    if (sessionId) useSessionStore.getState().remove(sessionId);
  };

  /** 用户已经改选 / 关闭草稿：这次连接的结果不能套到新界面上。 */
  const discardNewSession = (attempt: Extract<ConnectAttempt, { kind: "connected" }>) => {
    if (attempt.reused) return;
    void opsApi.sshDisconnect(attempt.sessionId).catch(() => undefined);
    dropSession(attempt.sessionId);
  };

  function enterTask(server: ServerRecord, sessionId: string) {
    enterExtremeWithSession(server, sessionId, { newWorkspace: true });
    if (sshEngine) {
      useExtremeStore.getState().setDraftText(t("请只读检查这台服务器上的 {{engine}} 服务和可用客户端，确认实例、版本及运行状态。不要输出凭据或修改数据。", { engine: sshEngine }));
    }
    onEntered?.();
  }

  /** 连上之后再进入对话；连接期间页面保持原样。 */
  const enterSelected = async (server: ServerRecord) => {
    if (entering.current) return;
    entering.current = true;
    setEnter({ phase: "connecting" });
    try {
      const attempt: ConnectAttempt = await connectExtremeSession(server, { reuse: true });
      if (!alive.current) {
        // 页面已经关了：新建的会话要回收，绝不进对话。
        if (attempt.kind === "connected") discardNewSession(attempt);
        return;
      }
      if (attempt.kind === "connected") {
        // 连接期间用户改选了别的服务器：不要把结果套到新选择上。
        if (selectedIdRef.current !== server.id) {
          discardNewSession(attempt);
          return;
        }
        enterTask(server, attempt.sessionId);
        return;
      }
      if (attempt.kind === "challenge") {
        setEnter({ phase: "challenge" });
        ownedSessions.current.add(attempt.sessionId);
        raiseHostKeyChallenge(attempt.result, {
          retry: () => {
            dropSession(attempt.sessionId);
            void enterRef.current?.(server);
          },
          cancel: () => {
            dropSession(attempt.sessionId);
            setEnter({ phase: "error", message: t("已取消主机指纹确认，未进入对话") });
          },
        });
        return;
      }
      setEnter({ phase: "error", message: attempt.message });
    } finally {
      entering.current = false;
    }
  };
  enterRef.current = enterSelected;

  /** 保存后的正式连接（临时认证只用于这一次，不落库）。 */
  const createTaskFromDraft = async (
    saved: ServerRecord,
    auth: TransientAuth,
  ): Promise<ConnectAttempt> => {
    // 表单已被关闭 / 用户改选了别的服务器：不替一个已离开的流程建连。
    if (!alive.current || !draftRef.current || draftRef.current.id !== saved.id) {
      return { kind: "error", message: t("已取消添加服务器") };
    }
    const attempt = await connectExtremeSession(saved, { reuse: true, transient: auth });
    if (attempt.kind === "connected") {
      if (!alive.current || !draftRef.current || draftRef.current.id !== saved.id) {
        discardNewSession(attempt);
        return { kind: "error", message: t("已取消添加服务器") };
      }
      enterTask(saved, attempt.sessionId);
    }
    return attempt;
  };

  if (database) return <DatabaseTask create={database === "create"} onStart={profile => {
    useExtremeStore.getState().addDatabaseWorkspace(profile.id, profile.name);
    onEntered?.();
  }} back={engine => {
    setDatabase(null);
    setSshEngine(engine ?? "");
  }} />;

  return (
    <PageSurface className="settings-page" role="region" aria-label={t("新建任务")}>
      <div className="settings-layout">
        <SettingsSidebar heading={t("选择服务器")} className="settings-navigation--picker" aria-label={t("选择服务器")}>
          <Input
            autoFocus
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && visible[0]) {
                event.preventDefault();
                setSelectedId(visible[0].id);
                setDraft(null);
                setEnter({ phase: "idle" });
              }
            }}
            placeholder={t("Search servers…")}
            aria-label={t("Search servers…")}
          />
          <ul className="ops-scroll mt-2 min-h-0 flex-1 space-y-0.5 overflow-auto">
            {visible.map((server) => (
              <li key={server.id}>
                <button
                  type="button"
                  aria-current={!draft && selectedId === server.id ? "page" : undefined}
                  onClick={() => {
                    setSelectedId(server.id);
                    setDraft(null);
                    setEnter({ phase: "idle" });
                  }}
                  className="settings-nav-item"
                >
                  <Server size={14} className="shrink-0 text-fg-muted" aria-hidden="true" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate">{server.name || server.host}</span>
                    <span className="block truncate font-mono text-[11px] font-normal text-fg-subtle" title={`${server.username}@${server.host}:${server.port}`}>{server.username}@{server.host}:{server.port}</span>
                  </span>
                </button>
              </li>
            ))}
            {visible.length === 0 && <li className="px-2 py-3 text-12 text-fg-subtle">{t("No matching servers")}</li>}
          </ul>
          <button type="button" className="settings-nav-item mt-2 shrink-0" aria-current={draft ? "page" : undefined} onClick={() => { setDraft((current) => current ?? emptyServer()); setEnter({ phase: "idle" }); }}>
            <Plus size={17} aria-hidden="true" />
            {t("Add server")}
          </button>
          <button type="button" className="settings-nav-item shrink-0" disabled={!!draft || enter.phase === "connecting" || enter.phase === "challenge"}
            onClick={() => setDatabase("create")}>
            <Plus size={17} aria-hidden="true" />
            {t("添加数据库")}
          </button>
          <button type="button" className="settings-nav-item shrink-0" disabled={!!draft || enter.phase === "connecting" || enter.phase === "challenge"}
            onClick={() => setDatabase("list")}>
            <Database size={17} aria-hidden="true" />
            {t("选择数据库")}
          </button>
        </SettingsSidebar>
        <section className="settings-detail">
          <PageHeader
            title={draft ? t("Add server") : t("新建任务")}
            actions={
              onCancel && !draft ? (
                <Button variant="ghost" size="sm" onClick={onCancel} aria-label={t("取消")}>
                  <X size={14} aria-hidden="true" />
                  {t("取消")}
                </Button>
              ) : undefined
            }
          />
          {sshEngine && <div className="flex items-center justify-between gap-2 px-5 py-2 text-13">
            <span>{t("数据库运维")} · {sshEngine} (SSH)</span>
            <Button size="sm" onClick={() => setSshEngine("")}>{t("取消")}</Button>
          </div>}
          {draft ? (
            <ServerForm
              server={draft}
              variant="inline"
              /* 超能新建任务：测试当前草稿通过后才允许保存并创建。 */
              requireVerifiedConnection
              allowTemporaryAuth
              onClose={() => setDraft(null)}
              onCreateTask={createTaskFromDraft}
            />
          ) : selected ? (
            <PageScroll width="reading">
              <h2 className="text-14 font-medium text-fg">{selected.name || selected.host}</h2>
              <ListGroup>
                <InfoRow label={t("Host")} value={selected.host} />
                <InfoRow label={t("Port")} value={selected.port} />
                <InfoRow label={t("Username")} value={selected.username} />
              </ListGroup>
              {enter.phase === "connecting" && (
                <p role="status" className="text-12 text-fg-muted">
                  {t("正在连接 {{name}}…", { name: selected.name || selected.host })}
                </p>
              )}
              {enter.phase === "challenge" && (
                <p role="status" className="text-12 text-fg-muted">
                  {t("等待确认主机指纹：确认后会自动重试连接。")}
                </p>
              )}
              {enter.phase === "error" && (
                <ErrorState
                  compact
                  error={new Error(enter.message ?? t("连接失败"))}
                  title={t("连接失败")}
                  description={t("服务器与当前选择都还在：修正后可直接重试。")}
                  onRetry={() => void enterSelected(selected)}
                  retryLabel={t("重试连接")}
                />
              )}
              <div className="flex items-center justify-end gap-2 pt-1">
                {onCancel && (
                  <Button variant="secondary" size="sm" onClick={onCancel}>
                    {t("取消")}
                  </Button>
                )}
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={enter.phase === "connecting"}
                  aria-busy={enter.phase === "connecting"}
                  onClick={() => void enterSelected(selected)}
                >
                  {enter.phase === "connecting" ? t("正在连接…") : t("新建任务")}
                </Button>
              </div>
            </PageScroll>
          ) : (
            <EmptyState
              className="m-auto px-4"
              icon={<Server size={18} />}
              title={t("选择服务器")}
              action={
                onCancel ? (
                  <Button variant="secondary" size="sm" onClick={onCancel}>
                    {t("取消")}
                  </Button>
                ) : undefined
              }
            />
          )}
        </section>
      </div>
    </PageSurface>
  );
}
