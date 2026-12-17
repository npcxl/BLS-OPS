import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Plug } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ErrorState } from "@/components/ui/error-state";
import { Field, Modal } from "@/components/ui/modal";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { opsApi, toErrorMessage, type ServerRecord } from "@/api/ops-api";
import type { ConnectionDraft, TransientAuth } from "@/api/types/ssh";
import { useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { useSubmit } from "@/hooks/use-submit";
import { modKeyLabel } from "@/lib/platform";
import { UNGROUPED_LABEL } from "./sections";
import { PageScroll } from "@/workbench/page-layout";
import { CredentialPicker, type TemporaryCredentialDraft } from "@/workbench/credential-picker";
import {
  raiseHostKeyChallenge,
  type ConnectAttempt,
} from "@/workbench/views/terminal/extreme-core/enter-extreme";

/** 测试连接的阶段：界面必须能分清"还没测"和"测过且通过"。 */
type ProbeState =
  | { phase: "idle" }
  | { phase: "testing" }
  | { phase: "challenge" }
  | {
      phase: "success";
      /** 测试时那一份配置的摘要；表单关键字段一变就对不上。 */
      signature: string;
      host: string;
      port: number;
      fingerprint?: string;
    }
  | { phase: "failed"; message: string };

type FlowError = { stage: "save" | "connect"; message: string };

const tagsOf = (text: string) =>
  text
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);

/**
 * 连接相关字段的摘要。
 *
 * **不含密码 / 私钥 / 口令**：临时认证只用"第几次编辑"表示，内容变化即换
 * 摘要；名称、分组、标签不参与，改它们不该让测试结果作废。
 */
function signatureOf(
  server: ServerRecord,
  temporary: TemporaryCredentialDraft | null,
  revision: number,
): string {
  return JSON.stringify([
    server.host.trim(),
    Number(server.port) || 0,
    server.username.trim(),
    temporary ? ["temporary", temporary.type, revision] : ["saved", server.credential_id ?? ""],
    server.proxy_jump_id ?? "",
  ]);
}

function draftOf(
  server: ServerRecord,
  temporary: TemporaryCredentialDraft | null,
): ConnectionDraft {
  return {
    host: server.host.trim(),
    port: Number(server.port),
    username: server.username.trim(),
    credentialId: temporary ? null : server.credential_id ?? null,
    password: temporary?.type === "password" ? temporary.password : null,
    privateKey: temporary?.type === "private_key" ? temporary.privateKey : null,
    passphrase: temporary?.type === "private_key" ? temporary.passphrase : null,
    proxyJumpId: server.proxy_jump_id ?? null,
  };
}

/** Full server editor. Shared by every sidebar and the workbench home. */
export function ServerForm({
  server,
  onClose,
  onSaved,
  saveLabel,
  variant = "modal",
  requireVerifiedConnection = false,
  allowTemporaryAuth = false,
  onCreateTask,
}: {
  server: ServerRecord;
  onClose: () => void;
  onSaved?: (server: ServerRecord) => void;
  saveLabel?: string;
  variant?: "modal" | "inline";
  /**
   * 超能「添加服务器并创建任务」：必须先测试当前草稿，成功才允许保存。
   *
   * 普通模式不传，保持原来的"随时可保存、测试可选"行为。
   */
  requireVerifiedConnection?: boolean;
  /** 允许直接用本次输入（不保存凭证）测试 / 连接。 */
  allowTemporaryAuth?: boolean;
  /**
   * 保存后用**同一份认证**建立正式连接；成功由调用方进入对话。
   *
   * 返回 `challenge` 时本组件负责弹指纹确认并重试建连（不会重复保存）。
   */
  onCreateTask?: (server: ServerRecord, auth: TransientAuth) => Promise<ConnectAttempt>;
}) {
  const { t } = useTranslation();
  const groups = useDomainStore((s) => s.groups);
  const servers = useDomainStore((s) => s.servers);
  const saveServer = useDomainStore((s) => s.saveServer);

  const createTask = Boolean(onCreateTask);
  const [form, setForm] = useState<ServerRecord>(server);
  const [tagText, setTagText] = useState(server.tags.join(", "));
  const submit = useSubmit();
  const [creatingCredential, setCreatingCredential] = useState(false);
  const bodyRef = useRef<HTMLDivElement>(null);

  const [temporary, setTemporary] = useState<TemporaryCredentialDraft | null>(null);
  const [authRevision, setAuthRevision] = useState(0);
  const [probe, setProbe] = useState<ProbeState>({ phase: "idle" });
  const [flow, setFlow] = useState<{
    pending: boolean;
    stage: "saving" | "connecting" | null;
    error: FlowError | null;
  }>({ pending: false, stage: null, error: null });
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [createdCredentialName, setCreatedCredentialName] = useState<string | null>(null);

  const alive = useRef(true);
  const testSeq = useRef(0);
  /** 本表单发起过的临时 / 正式会话：关闭表单时只能清掉属于自己的指纹弹窗。 */
  const ownedSessions = useRef<Set<string>>(new Set());
  const saving = useRef(false);
  /** 这一次「保存并创建」已经写库的服务器：连接失败重试时不再重复保存。 */
  const savedRef = useRef<ServerRecord | null>(null);
  /** 最近一次正式建连的服务器 + 临时认证（指纹确认后重试用）。 */
  const attemptRef = useRef<{ server: ServerRecord; auth: TransientAuth } | null>(null);

  const isNew = !servers.some((item) => item.id === form.id);
  const signature = signatureOf(form, temporary, authRevision);
  const verified = probe.phase === "success" && probe.signature === signature;

  /** 临时认证内容一变就换修订号：旧的成功结论立刻作废。 */
  const updateTemporary = (next: TemporaryCredentialDraft | null) => {
    setTemporary(next);
    if (next) setAuthRevision((value) => value + 1);
  };

  /* 表单字段一变，之前"保存过"的记录就不再对应当前配置，下次要按新值更新。 */
  const formKey = JSON.stringify([form, tagText]);
  useEffect(() => {
    savedRef.current = null;
  }, [formKey]);

  /*
   * 关键字段变化：作废成功状态，并要求重新测试。
   *
   * 只比较摘要，不比较明文；在飞的旧请求也会被 `testSeq` 作废，晚到的
   * "成功"不能重新点亮按钮。
   */
  useEffect(() => {
    if (probe.phase === "success" && probe.signature !== signature) {
      testSeq.current += 1;
      setProbe({ phase: "idle" });
    }
  }, [probe, signature]);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // 组件关闭：作废在飞的测试；属于本表单的指纹确认也不再拦着用户。
      testSeq.current += 1;
      const challenge = useSessionStore.getState().challenge;
      if (challenge && ownedSessions.current.has(challenge.sessionId)) {
        useSessionStore.setState({ challenge: null });
      }
    };
  }, []);

  useEffect(() => {
    if (!saveMessage) return;
    const timer = window.setTimeout(() => setSaveMessage(null), 2200);
    return () => window.clearTimeout(timer);
  }, [saveMessage]);

  const savingNormal = useRef(false);
  const save = () => {
    if (savingNormal.current) return Promise.resolve(false);
    savingNormal.current = true;
    return submit
      .run(async () => {
        if (creatingCredential) throw new Error(t("Save or cancel the new credential first"));
        const saved = await saveServer({
          ...form,
          tags: tagsOf(tagText),
        });
        if (onSaved) {
          onSaved(saved);
          return;
        }
        // 存 i18n key，渲染处 t()：语言切换后残留的提示也跟随当前语言。
        setSaveMessage("Saved");
      })
      .finally(() => {
        savingNormal.current = false;
      });
  };

  /** 测试前的表单校验：与后端 `ConnectionDraft::validate` 保持一致。 */
  const validationError = (): string | null => {
    if (!form.host.trim()) return t("主机地址不能为空");
    const port = Number(form.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      return t("端口必须在 1 到 65535 之间");
    }
    if (!form.username.trim()) return t("用户名不能为空");
    if (temporary) {
      if (temporary.type === "password" && !temporary.password) {
        return t("请填写本次使用的密码");
      }
      if (temporary.type === "private_key" && !temporary.privateKey.trim()) {
        return t("请粘贴本次使用的私钥");
      }
    } else if (!form.credential_id) {
      return t("请选择凭据，或使用本次临时认证");
    }
    return null;
  };

  const runTest = async () => {
    if (probe.phase === "testing" || flow.pending) return;
    // 重新测试就把上一次"保存 / 连接失败"的结论撤掉，避免两条旧消息同时挂着。
    setFlow((current) => ({ ...current, error: null }));
    const error = validationError();
    if (error) {
      setProbe({ phase: "failed", message: error });
      return;
    }
    const snapshot: ServerRecord = { ...form };
    const temp = temporary ? { ...temporary } : null;
    const testedSignature = signatureOf(snapshot, temp, authRevision);
    const seq = ++testSeq.current;
    setProbe({ phase: "testing" });
    try {
      const result = await opsApi.testConnectionDraft(draftOf(snapshot, temp));
      // 旧请求晚返回：不能覆盖新一次测试，更不能点亮保存按钮。
      if (seq !== testSeq.current) return;
      if (result.status === "connected") {
        setProbe({
          phase: "success",
          signature: testedSignature,
          host: result.host,
          port: result.port,
          fingerprint: `${result.fingerprint_type} ${result.fingerprint}`,
        });
        return;
      }
      setProbe({ phase: "challenge" });
      ownedSessions.current.add(result.session_id);
      raiseHostKeyChallenge(result, {
        retry: () => void runTestRef.current?.(),
        cancel: () => {
          if (seq === testSeq.current) {
            setProbe({ phase: "failed", message: t("主机指纹被拒绝，连接取消") });
          }
        },
      });
    } catch (cause) {
      if (seq !== testSeq.current) return;
      setProbe({ phase: "failed", message: toErrorMessage(cause) });
    }
  };
  const runTestRef = useRef(runTest);
  runTestRef.current = runTest;

  /**
   * 正式建连（保存之后）。失败 / 等待指纹都保留在表单里：用户能看清是
   * "保存失败"还是"连接失败"，并直接重试。
   */
  const runConnect = async (target: ServerRecord, auth: TransientAuth) => {
    if (!onCreateTask) return;
    attemptRef.current = { server: target, auth };
    setFlow({ pending: true, stage: "connecting", error: null });
    let attempt: ConnectAttempt;
    try {
      attempt = await onCreateTask(target, auth);
    } catch (cause) {
      if (!alive.current) return;
      setFlow({
        pending: false,
        stage: null,
        error: { stage: "connect", message: toErrorMessage(cause) },
      });
      return;
    }
    if (!alive.current) return;
    if (attempt.kind === "connected") {
      setFlow({ pending: false, stage: null, error: null });
      return;
    }
    if (attempt.kind === "challenge") {
      setFlow({ pending: false, stage: null, error: null });
      ownedSessions.current.add(attempt.sessionId);
      raiseHostKeyChallenge(attempt.result, {
        retry: () => {
          if (attempt.sessionId) useSessionStore.getState().remove(attempt.sessionId);
          const last = attemptRef.current;
          if (last) void runConnectRef.current?.(last.server, last.auth);
        },
        cancel: () => {
          if (attempt.sessionId) useSessionStore.getState().remove(attempt.sessionId);
          setFlow({
            pending: false,
            stage: null,
            error: { stage: "connect", message: t("已取消主机指纹确认") },
          });
        },
      });
      return;
    }
    setFlow({ pending: false, stage: null, error: { stage: "connect", message: attempt.message } });
  };
  const runConnectRef = useRef(runConnect);
  runConnectRef.current = runConnect;

  const authForSave = (): TransientAuth => {
    if (!temporary) return {};
    return temporary.type === "private_key"
      ? { privateKey: temporary.privateKey, passphrase: temporary.passphrase || undefined }
      : { password: temporary.password };
  };

  const runSaveAndCreate = async () => {
    if (!onCreateTask || flow.pending || saving.current || creatingCredential) return;
    if (!verified) {
      setFlow({
        pending: false,
        stage: null,
        error: { stage: "save", message: t("先测试连接，成功后才能保存并创建任务") },
      });
      return;
    }
    if (!form.name.trim()) {
      setFlow({
        pending: false,
        stage: null,
        error: { stage: "save", message: t("请填写服务器名称") },
      });
      return;
    }
    saving.current = true;
    try {
      const auth = authForSave();
      let target = savedRef.current;
      if (!target) {
        setFlow({ pending: true, stage: "saving", error: null });
        try {
          target = await saveServer({
            ...form,
            // 临时认证不保存：不能把之前选过的凭证偷偷绑到这台服务器上。
            credential_id: temporary ? null : form.credential_id,
            tags: tagsOf(tagText),
          });
          savedRef.current = target;
        } catch (cause) {
          if (!alive.current) return;
          setFlow({
            pending: false,
            stage: null,
            error: { stage: "save", message: toErrorMessage(cause) },
          });
          return;
        }
        if (!alive.current) return;
      }
      await runConnect(target, auth);
    } finally {
      saving.current = false;
    }
  };
  const runSaveAndCreateRef = useRef(runSaveAndCreate);
  runSaveAndCreateRef.current = runSaveAndCreate;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        if (variant === "inline" && !bodyRef.current?.contains(document.activeElement)) return;
        event.preventDefault();
        if (createTask) {
          if (!flow.pending) void runSaveAndCreate();
          return;
        }
        if (!submit.pending) void save();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const footer = createTask ? (
    <>
      <Button
        variant="ghost"
        size="sm"
        disabled={flow.pending || submit.pending}
        onClick={onClose}
      >
        {t("取消")}
      </Button>
      <Button
        variant="outline"
        size="sm"
        disabled={probe.phase === "testing" || flow.pending || creatingCredential}
        onClick={() => void runTest()}
      >
        <Plug size={12} />
        {probe.phase === "testing" ? t("正在连接…") : t("测试连接")}
      </Button>
      <Button
        variant="secondary"
        size="sm"
        disabled={!verified || flow.pending || creatingCredential}
        onClick={() => void runSaveAndCreate()}
      >
        {flow.stage === "saving"
          ? t("正在保存…")
          : flow.stage === "connecting"
            ? t("正在创建任务…")
            : t("保存并创建任务")}
      </Button>
    </>
  ) : (
    <>
      {saveMessage && <span className="mr-auto text-11 text-success">{t(saveMessage)}</span>}
      <Button
        variant="ghost"
        size="sm"
        disabled={submit.pending || creatingCredential}
        onClick={onClose}
      >
        {t("Close")}
      </Button>
      <Button
        variant="secondary"
        size="sm"
        data-testid="server-save"
        disabled={submit.pending || creatingCredential}
        type={variant === "inline" ? "submit" : "button"}
        onClick={variant === "modal" ? () => void save() : undefined}
      >
        {/* 快捷键标签跟随平台：macOS 显示 ⌘S，Windows/Linux 显示 Ctrl+S。 */}
        {submit.pending ? t("Saving") : `${saveLabel ?? t("Save")} ${modKeyLabel()}S`}
      </Button>
    </>
  );

  const probeStatus = (
    <div className="flex flex-col gap-1.5">
      {probe.phase === "idle" && requireVerifiedConnection && (
        <p className="text-11 text-fg-subtle">
          {t("尚未测试：先测试当前配置，成功后才能保存并创建任务")}
        </p>
      )}
      {probe.phase === "testing" && (
        <p role="status" className="text-11 text-fg-muted">
          {t("正在连接…")}
        </p>
      )}
      {probe.phase === "challenge" && (
        <p role="status" className="text-11 text-fg-muted">
          {t("等待确认主机指纹…")}
        </p>
      )}
      {probe.phase === "success" && (
        <div role="status" className="rounded-[8px] border border-success/30 bg-success/10 px-2 py-1.5">
          <p className="text-11 text-success">
            {t("测试成功：{{target}}", { target: `${probe.host}:${probe.port}` })}
          </p>
          {probe.fingerprint && (
            <p className="break-all font-mono text-10 text-fg-subtle">{probe.fingerprint}</p>
          )}
        </div>
      )}
      {probe.phase === "failed" && (
        <ErrorState
          compact
          error={new Error(probe.message)}
          title={t("测试失败")}
          onRetry={() => void runTest()}
          retryLabel={t("重试测试")}
        />
      )}
    </div>
  );

  const flowStatus = (
    <div className="flex flex-col gap-1.5">
      {flow.stage === "saving" && (
        <p role="status" className="text-11 text-fg-muted">
          {t("正在保存…")}
        </p>
      )}
      {flow.stage === "connecting" && (
        <p role="status" className="text-11 text-fg-muted">
          {t("正在创建任务…")}
        </p>
      )}
      {flow.error && (
        <ErrorState
          compact
          error={new Error(flow.error.message)}
          title={flow.error.stage === "save" ? t("保存失败") : t("连接失败")}
          description={
            flow.error.stage === "save"
              ? t("服务器尚未保存成功，表单内容都还在。")
              : t("服务器已保存，但正式连接失败；修改后可直接重试连接。")
          }
          onRetry={() => {
            if (flow.error?.stage === "connect") {
              const last = attemptRef.current;
              if (last) void runConnect(last.server, last.auth);
              return;
            }
            void runSaveAndCreate();
          }}
          retryLabel={flow.error.stage === "save" ? t("重试保存") : t("重试连接")}
        />
      )}
    </div>
  );

  const body = (
    <div
      ref={bodyRef}
      className={variant === "inline" ? "flex flex-col gap-4 py-2" : "flex flex-col gap-2.5"}
    >
      {variant === "inline" && <div className="page-form-heading">{t("Connection details")}</div>}
      <Field label={t("Name")}>
        <Input
          autoFocus={variant === "inline"}
          value={form.name}
          placeholder={t("e.g. API-01")}
          onChange={(event) => setForm({ ...form, name: event.target.value })}
        />
      </Field>

      <div className="grid grid-cols-[minmax(0,1fr)_120px] gap-3">
        <Field label={t("Host")}>
          <Input
            value={form.host}
            placeholder={t("10.0.0.11 or example.com")}
            onChange={(event) => setForm({ ...form, host: event.target.value })}
          />
        </Field>
        <Field label={t("Port")}>
          <Input
            type="number"
            min={1}
            max={65535}
            value={form.port}
            onChange={(event) => setForm({ ...form, port: Number(event.target.value) })}
          />
        </Field>
      </div>

      {variant === "inline" && <div className="page-form-heading pt-3">{t("Authentication")}</div>}
      <Field label={t("Username")}>
        <Input
          disabled={creatingCredential}
          value={form.username}
          onChange={(event) => setForm({ ...form, username: event.target.value })}
        />
      </Field>

      <CredentialPicker
        value={form.credential_id ?? ""}
        username={form.username}
        host={form.host}
        onEditingChange={setCreatingCredential}
        onChange={(id) => setForm((current) => ({ ...current, credential_id: id || null }))}
        onCreated={(credential) => {
          setCreatedCredentialName(credential.name);
          setForm((current) => ({
            ...current,
            credential_id: credential.id,
            username: credential.username,
          }));
        }}
        allowTemporary={allowTemporaryAuth}
        temporary={temporary}
        onTemporaryChange={updateTemporary}
      />
      {createdCredentialName && (
        <p className="text-11 text-fg-subtle">
          {t("凭证「{{name}}」已单独保存；取消添加服务器不会删除它。", {
            name: createdCredentialName,
          })}
        </p>
      )}

      {variant === "inline" && <div className="page-form-heading pt-3">{t("Asset details")}</div>}
      <Field label={t("Group")}>
        <Select
          value={form.group_id ?? ""}
          placeholder={t(UNGROUPED_LABEL)}
          onChange={(value) => setForm({ ...form, group_id: value || null })}
          options={[
            { value: "", label: t(UNGROUPED_LABEL) },
            ...groups.map((group) => ({ value: group.id, label: group.name })),
          ]}
        />
      </Field>

      <Field label={t("Tags")} hint={t("Separate with commas")}>
        <Input
          value={tagText}
          placeholder="prod, api"
          onChange={(event) => setTagText(event.target.value)}
        />
      </Field>

      <Field
        label={t("Jump host (ProxyJump)")}
        hint={t("Leave empty for direct connection; the jump host itself also needs a credential")}
      >
        <Select
          value={form.proxy_jump_id ?? ""}
          placeholder={t("Direct connection")}
          onChange={(value) => setForm({ ...form, proxy_jump_id: value || null })}
          options={[
            { value: "", label: t("Direct connection") },
            ...servers
              .filter((item) => item.id !== form.id)
              .map((item) => ({ value: item.id, label: item.name, hint: item.host })),
          ]}
        />
      </Field>

      {/* 普通模式的测试按钮留在表单里；创建任务模式放在底部两个动作旁边。 */}
      {!createTask && (
        <div className="flex items-center gap-2 pt-1">
          <Button
            variant="outline"
            size="sm"
            disabled={probe.phase === "testing" || creatingCredential}
            onClick={() => void runTest()}
          >
            <Plug size={12} />
            {probe.phase === "testing" ? t("正在连接…") : t("测试连接")}
          </Button>
        </div>
      )}
      {probeStatus}
      {flowStatus}

      {submit.error ? <ErrorState error={submit.error} compact /> : null}
    </div>
  );

  if (variant === "inline") {
    return (
      <form
        className="flex min-h-0 min-w-0 flex-1 flex-col"
        onSubmit={(event) => {
          event.preventDefault();
          if (createTask) void runSaveAndCreate();
          else void save();
        }}
      >
        <PageScroll width="reading">{body}</PageScroll>
        <div className="flex shrink-0 items-center justify-end gap-2 px-4 py-3">{footer}</div>
      </form>
    );
  }

  return (
    <Modal
      open
      size="md"
      title={
        isNew
          ? t("Add server")
          : t("Edit server — {{name}}", { name: server.name || server.host })
      }
      onClose={onClose}
      footer={footer}
      busy={submit.pending || flow.pending}
    >
      {body}
    </Modal>
  );
}
