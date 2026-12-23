import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import type { GitGrant, GitGrantSuggestion } from "@/api/types/git-grants";
import { GitLogoIcon, LoaderCircle, Plus, Trash2 } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Checkbox, Input } from "@/components/ui/input";
import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { Modal } from "@/components/ui/modal";
import { Select } from "@/components/ui/select";
import { useDomainStore } from "@/stores/domain-store";
import { gitGrantUrl } from "./git-grant-url";
import { EmptyRow, Group, ListGroup } from "./settings-parts";

const errors: Record<string, string> = {
  git_url: "请填写完整的 HTTPS 仓库地址，不含账号、令牌或查询参数。",
  git_input: "请检查 Git 用户名和访问令牌，令牌不能含空格或换行。",
  git_ssh_input: "请检查仓库地址和私钥路径。",
  git_ssh_check: "服务器无法读取仓库，请检查密钥路径、仓库权限和服务器已信任的 Git 主机。",
  git_trust: "请先连接这台服务器并确认 SSH 主机指纹。",
  git_duplicate: "仓库已授权或记录已变更，请刷新后选择更新密钥。",
  git_denied: "服务器身份或授权已变更，请核对后重新授权。",
  git_missing: "此授权已移除，请刷新列表。",
  git_vault: "无法访问本机凭据库，请检查权限或更新密钥。",
  git_cleanup: "新授权已保存，旧密钥清理失败。请在 Git 平台撤销旧令牌。",
  git_offline: "请先连接已授权的 SSH 账号，再测试仓库。",
  git_transport: "SSH 连接中断或超时，请重连后再试。",
  git_version: "请在服务器上安装 Git 2.31 或更新版本。",
  git_check: "服务器无法读取仓库，请检查网络、仓库地址及令牌权限。",
};

function errorText(error: unknown) {
  return (typeof error === "string" && Object.prototype.hasOwnProperty.call(errors, error) && errors[error])
    || "无法操作 Git 授权，请稍后重试。";
}

export function GrantForm({ grant, suggestion, onClose, onSaved }: {
  grant?: GitGrant;
  suggestion?: GitGrantSuggestion;
  onClose: () => void;
  onSaved: (warning?: string) => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore(s => s.servers);
  const [serverId, setServer] = useState(grant?.serverId ?? suggestion?.serverId ?? "");
  const [ssh, setSsh] = useState(suggestion?.ssh ?? !!grant?.sshKeyPath);
  const [repository, setRepository] = useState(() => grant?.repository ?? gitGrantUrl(suggestion?.repository ?? "", ssh));
  const [keyPath, setKeyPath] = useState(grant?.sshKeyPath ?? suggestion?.sshKeyPath ?? "");
  const [username, setUsername] = useState(grant?.username ?? "");
  const [allowPush, setPush] = useState(grant?.valid ? grant.allowPush : false);
  const token = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const selected = servers.find(s => s.id === serverId);
  const submit = async () => {
    if (busy || !selected || (ssh ? !keyPath.trim() : !token.current?.value)) return;
    // Existing grants are bound to the exact URL used when they were saved.
    const url = grant?.repository ?? gitGrantUrl(repository, ssh);
    setRepository(url);
    setBusy(true);
    setError("");
    try {
      await opsApi.saveGitGrant({
        id: grant?.id, repository: url, serverId, allowPush,
        ...(ssh ? { username: "git", sshKeyPath: keyPath.trim() } : { username: username.trim(), token: token.current?.value }),
      });
      onSaved();
    } catch (cause) {
      if (cause === "git_cleanup") {
        onSaved(errors.git_cleanup);
        return;
      }
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open title={t(grant ? "更新密钥" : "添加 Git 密钥")} onClose={onClose} busy={busy}
      footer={<>
        <Button disabled={busy} onClick={onClose}>{t("取消")}</Button>
        <Button type="submit" form="git-grant-form" variant="contrast" disabled={busy || !selected || !repository.trim() || !(ssh ? keyPath : username).trim()}>
          {busy && <LoaderCircle size={14} className="animate-spin" />}{t("保存授权")}
        </Button>
      </>}>
      <form id="git-grant-form" className="flex flex-col gap-4 text-13" autoComplete="off"
        onSubmit={e => { e.preventDefault(); void submit(); }}>
        {suggestion && <p className="text-12 text-fg-muted">{t("请核对当前服务器和仓库信息。保存授权不会连接仓库或修改服务器。")}</p>}
        <MacSegmentedControl
          aria-label={t("认证方式")}
          selectionRole="button"
          fullWidth
          disabled={busy || !!grant}
          value={ssh ? "ssh" : "https"}
          onChange={(next) => {
            const mode = next === "ssh";
            if (ssh === mode) return;
            setSsh(mode);
            setRepository((value) => gitGrantUrl(value, mode));
            setPush(false);
            setError("");
          }}
          options={[
            { value: "https", label: t("HTTPS 令牌") },
            { value: "ssh", label: t("服务器 SSH 密钥") },
          ]}
        />
        <div className="flex flex-col gap-1.5">
          <label htmlFor="git-server">{t("授权服务器")}</label>
          <Select id="git-server" ariaLabel={t("授权服务器")} value={serverId} onChange={id => {
            if (serverId !== id) { setKeyPath(""); setPush(false); if (token.current) token.current.value = ""; }
            setServer(id);
          }}
            placeholder={t("选择已信任的服务器")} disabled={busy || !!grant || !!suggestion}
            options={servers.map(s => ({ value: s.id, label: s.name, description: s.username + "@" + s.host + ":" + s.port }))} />
          {selected && <span className="break-all text-12 text-fg-muted">{selected.username}@{selected.host}:{selected.port}</span>}
        </div>
        <label className="flex flex-col gap-1.5">{t("仓库地址")}
          <Input required inputMode="url" maxLength={512} placeholder={ssh ? "git@github.com:team/project.git" : "https://github.com/team/project.git"} spellCheck={false}
            value={repository} onChange={e => { setRepository(e.target.value); setError(""); }}
            onBlur={() => { if (!grant) setRepository(value => gitGrantUrl(value, ssh)); }} disabled={busy || !!grant} />
        </label>
        {ssh ? <label className="flex flex-col gap-1.5">{t("服务器私钥路径")}
          <Input required value={keyPath} spellCheck={false} maxLength={512} placeholder="/home/user/.ssh/id_ed25519"
            disabled={busy} onChange={e => { setKeyPath(e.target.value); setError(""); }} />
        </label> : <><label className="flex flex-col gap-1.5">{t("Git 用户名")}
          <Input required spellCheck={false} maxLength={128} disabled={busy} value={username} onChange={e => setUsername(e.target.value)} />
        </label>
        <label className="flex flex-col gap-1.5">{t("Git 访问令牌")}
          <Input required ref={token} type="password" autoComplete="new-password" maxLength={1024}
            readOnly={busy} placeholder={t(grant ? "重新输入令牌以更新授权" : "使用仅限该仓库的访问令牌")} />
        </label></>}
        <Checkbox label={t("允许推送到同名分支")} checked={allowPush} disabled={busy} onChange={e => setPush(e.target.checked)} />
        <p className="text-12 leading-5 text-fg-muted">{ssh
          ? t("只保存服务器上的路径，不下载私钥。请确认该账号已信任 Git 主机，且密钥可免交互使用。")
          : t("令牌保存在本机凭据库。操作时会通过 SSH 临时传给所选服务器，服务器管理员可能读取它。请只授权可信服务器。")}</p>
        {error && <p role="alert" className="text-12 text-danger">{t(error)}</p>}
      </form>
    </Modal>
  );
}

export function GitKeySettings() {
  const { t } = useTranslation();
  const servers = useDomainStore(s => s.servers);
  const [rows, setRows] = useState<GitGrant[]>([]);
  const [editor, setEditor] = useState<GitGrant | "new">();
  const [removing, setRemoving] = useState<GitGrant>();
  const [busy, setBusy] = useState("loading");
  const [error, setError] = useState("");
  const [test, setTest] = useState<{ id: string; error?: string }>();
  const reload = useCallback(async (warning = "") => {
    setBusy("loading");
    setError(warning);
    setTest(undefined);
    try { setRows(await opsApi.listGitGrants()); }
    catch (cause) { setError(errorText(cause)); }
    finally { setBusy(""); }
  }, []);
  useEffect(() => { void reload(); }, [reload]);

  const check = async (id: string) => {
    setBusy(id);
    setTest(undefined);
    try { await opsApi.testGitGrant(id); setTest({ id }); }
    catch (cause) { setTest({ id, error: errorText(cause) }); }
    finally { setBusy(""); }
  };
  const remove = async () => {
    if (!removing || busy) return;
    setBusy("removing");
    try { await opsApi.deleteGitGrant(removing.id); await reload(); }
    catch (cause) { setError(errorText(cause)); }
    finally { setRemoving(undefined); setBusy(""); }
  };

  return (
    <Group title={t("Git 仓库")} hint={t("在工作模式启用 Git 技能后，可在授权服务器上查分支、克隆和拉取。推送需单独开启，写操作遵循当前权限设置。")}
      action={<Button size="sm" variant="secondary" disabled={!!busy || !servers.length} onClick={() => setEditor("new")}>
        <Plus size={14} />{t("添加 Git 密钥")}
      </Button>}>
      {error && <p role="alert" className="flex items-center justify-between text-12 text-danger">
        {t(error)}<Button onClick={() => { void reload(); }} disabled={!!busy}>{t("刷新")}</Button>
      </p>}
      <ListGroup>
        {!rows.length && !error && <EmptyRow>{t(busy ? "正在读取授权…" : servers.length ? "尚未授权 Git 仓库" : "请先添加并连接服务器")}</EmptyRow>}
        {rows.map(row => {
          const server = servers.find(s => s.id === row.serverId);
          const [host, port, login] = row.endpoint;
          return <div className="page-form-row flex-wrap gap-2" key={row.id}>
            <GitLogoIcon size={16} className="shrink-0" />
            <div className="min-w-0 flex-1 basis-52">
              <div className="break-all text-13 font-medium">{row.repository.replace(/^https:\/\//, "")}</div>
              <div className="mt-1 break-all text-12 leading-5 text-fg-muted">
                {server && server.name + " · "}{login}@{host}:{port}<br />
                {row.sshKeyPath ? "SSH · " + row.sshKeyPath : row.username} · {t(row.allowPush ? "可拉取和推送" : "仅拉取")}
              </div>
              {!row.valid && <p className="text-12 text-danger">{t(errors.git_denied)}</p>}
              {test?.id === row.id && <p role="status" className={test.error ? "text-12 text-danger" : "text-12 text-success"}>
                {t(test.error || "服务器可读取仓库。未验证推送权限。")}
              </p>}
            </div>
            <div className="flex flex-wrap items-center gap-1">
              <Button size="sm" variant="secondary" disabled={!row.valid || !!busy} onClick={() => check(row.id)}>
                {busy === row.id && <LoaderCircle size={13} className="animate-spin" />}{t("测试连接")}
              </Button>
              <Button size="sm" disabled={!!busy || !server} onClick={() => setEditor(row)}>{t("更新密钥")}</Button>
              <Button size="sm" disabled={!!busy} aria-label={t("移除授权")} title={t("移除授权")} onClick={() => setRemoving(row)}><Trash2 size={14} /></Button>
            </div>
          </div>;
        })}
      </ListGroup>
      {editor && <GrantForm grant={editor === "new" ? undefined : editor} onClose={() => setEditor(undefined)}
        onSaved={warning => { setEditor(undefined); void reload(warning); }} />}
      {removing && <Modal open title={t("移除授权")} size="md" busy={!!busy} onClose={() => setRemoving(undefined)} footer={<>
        <Button disabled={!!busy} onClick={() => setRemoving(undefined)}>{t("取消")}</Button>
        <Button variant="danger" disabled={!!busy} onClick={remove}>{t("移除授权")}</Button>
      </>}>
        <p className="break-all text-13 font-medium">{removing.repository}</p>
        <p className="mt-2 text-13 leading-5 text-fg-muted">{removing.sshKeyPath ? t("仅移除本机授权，不删除服务器上的密钥。") :
          t("将删除本机保存的令牌并停止后续授权。已启动的操作不受影响，Git 平台上的令牌需另行撤销。")}</p>
      </Modal>}
    </Group>
  );
}
