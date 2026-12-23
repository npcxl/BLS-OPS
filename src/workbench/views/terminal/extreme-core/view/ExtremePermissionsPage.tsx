import { Toggle } from "@/components/ui/toggle";
/**
 * 超能模式 → 权限：操作权限（默认值 / 当前任务覆盖）与备份策略。
 *
 * 所有开关都立即落到本地配置；发起任务时随请求快照发给后端，由执行器
 * 真正校验（只读拦截 / 审批 / 备份失败取消），这里只管收集。
 */
import { useSegmentMotion } from "@/platform/macos/appearance";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Archive, Check, Layers, Plug, ShieldCheck } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Select } from "@/components/ui/select";
import { cn } from "@/lib/cn";
import {
  effectivePermission,
  useExtremePermissionsStore,
} from "@/stores/extreme-permissions-store";
import { opsApi } from "@/api/ops-api";
import type { FileChangeSummary } from "@/api/types/agent";
import type { McpServerView } from "@/api/types/mcp";
import { SettingsLayout, type SettingsNavItem } from "@/workbench/SettingsLayout";
import { bindingMatches } from "./use-mcp-capabilities";
import {
  BACKUP_RETENTION_OPTIONS,
  PERMISSION_HINT,
  type PermissionMode,
} from "../permissions";

type PermissionsCategory = "execution" | "external" | "backup" | "scope";

const PERMISSION_CATEGORIES: readonly SettingsNavItem<PermissionsCategory>[] = [
  { id: "execution", title: "执行权限", icon: ShieldCheck },
  { id: "external", title: "外部工具", icon: Plug },
  { id: "backup", title: "备份与恢复", icon: Archive },
  { id: "scope", title: "应用范围", icon: Layers },
];

const MODE_LABEL: Record<PermissionMode, string> = {
  readonly: "只读",
  ask: "按需确认",
  full: "完全访问",
};

function ModeCard({
  mode,
  selected,
  onSelect,
}: {
  mode: PermissionMode;
  selected: boolean;
  onSelect: () => void;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      role="radio"
      aria-checked={selected}
      onClick={onSelect}
      className={cn(
        "flex min-w-0 flex-1 flex-col gap-1 rounded-lg border px-3 py-2.5 text-left transition-colors duration-[120ms] ease-out focus-visible:outline-2 focus-visible:outline-accent",
        selected
          ? "border-accent/45 bg-accent/[0.07]"
          : "border-line/60 hover:bg-surface-hover",
      )}
    >
      <span className="flex items-center gap-1.5 text-12 font-medium text-fg">
        {selected && <Check size={12} className="text-accent" />}
        {t(MODE_LABEL[mode])}
      </span>
      <span className="text-10 leading-4 text-fg-subtle">{t(PERMISSION_HINT[mode])}</span>
    </button>
  );
}

function ToggleRow({
  title,
  description,
  checked,
  onChange,
}: {
  title: string;
  description: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex items-start gap-3 border-t border-line/50 py-2.5 first:border-t-0">
      <div className="min-w-0 flex-1">
        <p className="text-12 text-fg">{t(title)}</p>
        <p className="mt-0.5 text-10 leading-4 text-fg-subtle">{t(description)}</p>
      </div>
      <Toggle label={t(title)} checked={checked} onChange={onChange} className="mt-0.5" />
    </div>
  );
}

export function ExtremePermissionsPage({
  initialCategory,
  workspaceId,
  workspaceTitle,
  serverId,
  serverName,
  onManageMcp,
  onRestoreBackup,
}: {
  workspaceId: string | null;
  initialCategory?: PermissionsCategory;
  workspaceTitle?: string;
  serverId: string | null;
  serverName?: string;
  onManageMcp: () => void;
  /** 还原交给 Agent 走同一套权限 / 审批 / 备份与变更登记。 */
  onRestoreBackup: (backupPath: string, originalPath: string) => void;
}) {
  const { t } = useTranslation();
  const [category, setCategory] = useState<PermissionsCategory>(initialCategory ?? "execution");
  const defaultMode = useExtremePermissionsStore((state) => state.defaultMode);
  const byServer = useExtremePermissionsStore((state) => state.byServer);
  const byWorkspace = useExtremePermissionsStore((state) => state.byWorkspace);
  const backup = useExtremePermissionsStore((state) => state.backup);
  const allowSudo = useExtremePermissionsStore((state) => state.allowSudo);
  const protectedPaths = useExtremePermissionsStore((state) => state.protectedPaths);
  const setDefaultMode = useExtremePermissionsStore((state) => state.setDefaultMode);
  const setServerMode = useExtremePermissionsStore((state) => state.setServerMode);
  const resetServerMode = useExtremePermissionsStore((state) => state.resetServerMode);
  const setWorkspaceMode = useExtremePermissionsStore((state) => state.setWorkspaceMode);
  const resetWorkspaceMode = useExtremePermissionsStore((state) => state.resetWorkspaceMode);
  const setBackup = useExtremePermissionsStore((state) => state.setBackup);
  const setAllowSudo = useExtremePermissionsStore((state) => state.setAllowSudo);
  const addProtectedPath = useExtremePermissionsStore((state) => state.addProtectedPath);
  const removeProtectedPath = useExtremePermissionsStore((state) => state.removeProtectedPath);
  const [pathDraft, setPathDraft] = useState("");
  const [pathError, setPathError] = useState("");
  const [servers, setServers] = useState<McpServerView[] | null>(null);
  const [backups, setBackups] = useState<FileChangeSummary[] | null>(null);
  const [backupTick, setBackupTick] = useState(0);
  const [restore, setRestore] = useState<FileChangeSummary | null>(null);

  const serverOverridden = Boolean(serverId && byServer[serverId]);
  const serverEffective = serverId && byServer[serverId] ? byServer[serverId] : defaultMode;
  const overridden = Boolean(workspaceId && byWorkspace[workspaceId]);
  const current = effectivePermission({ defaultMode, byServer, byWorkspace }, workspaceId, serverId);
  const defaultsRef = useRef<HTMLDivElement>(null);
  const serverRef = useRef<HTMLDivElement>(null);
  const workspaceRef = useRef<HTMLDivElement>(null);
  useSegmentMotion(defaultsRef, defaultMode);
  useSegmentMotion(serverRef, serverEffective);
  useSegmentMotion(workspaceRef, current);
  const retention = backup.retentionDays;

  const submitProtectedPath = () => {
    if (!pathDraft.trim()) return;
    if (!addProtectedPath(pathDraft)) {
      setPathError(t("请输入以 / 开头的绝对路径"));
      return;
    }
    setPathDraft("");
    setPathError("");
  };

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const list = await opsApi.mcpServerList();
        if (live) setServers(Array.isArray(list) ? list : []);
      } catch {
        if (live) setServers([]);
      }
    })();
    return () => {
      live = false;
    };
  }, [workspaceId, serverId]);

  useEffect(() => {
    if (!workspaceId) {
      setBackups([]);
      return undefined;
    }
    let live = true;
    void (async () => {
      try {
        /*
         * 先看本对话正在跑 / 刚跑完的内存记录，再按任务历史把落库的摘要补回来
         * （应用重启后内存为空，但 `changes_json` 里的备份信息还在）。
         */
        const current = await opsApi
          .aiAgentFileChanges(workspaceId, null)
          .catch(() => []);
        const tasks = await opsApi
          .extremeTaskList({ workspaceId, limit: 30 })
          .catch(() => []);
        const relevant = tasks
          .filter((task) => !serverId || !task.serverId || task.serverId === serverId)
          .slice(0, 20);
        const lists = await Promise.all(
          relevant.map((task) =>
            opsApi.aiAgentFileChanges(workspaceId, task.id).catch(() => []),
          ),
        );
        const merged = new Map<string, FileChangeSummary>();
        for (const change of [current, ...lists].flat()) {
          if (change?.id) merged.set(change.id, change);
        }
        if (live) setBackups([...merged.values()]);
      } catch {
        if (live) setBackups([]);
      }
    })();
    return () => {
      live = false;
    };
  }, [workspaceId, serverId, backupTick]);

  const external = (servers ?? []).filter(
    (server) =>
      server.enabled &&
      bindingMatches(server, serverId, workspaceId) &&
      server.status === "connected",
  );
  const verifiedBackups = (backups ?? []).filter(
    (change) => change.backupVerified && change.backupPath,
  );

  return (
    <SettingsLayout
      heading={t("权限")}
      items={PERMISSION_CATEGORIES.map((item) => ({ ...item, title: t(item.title) }))}
      category={category}
      onCategoryChange={setCategory}
      headerActions={
        category === "external" ? (
          <Button variant="ghost" size="sm" onClick={onManageMcp}>
            <Plug size={13} /> {t("管理 MCP")}
          </Button>
        ) : undefined
      }
    >
      <div className="flex flex-col gap-3">
        {category === "execution" && (
          <>
            <section className="rounded-card bg-fg/[0.028] px-3 py-3">
              <p className="mb-3 text-10 leading-4 text-fg-subtle">
                {t("只读禁止写入。按需确认逐项询问。完全访问直接执行日常写入、发布、目录替换、Docker 重启和脚本。删除重要配置、关机、破坏磁盘或可能导致 SSH 失联的操作仍需确认。受保护路径和第三方工具另按安全设置处理。")}
              </p>

              <p className="text-11 text-fg-muted">{t("新任务默认值")}</p>
              <div
                ref={defaultsRef} className="mac-segments mt-1.5 flex flex-col gap-1.5 sm:flex-row"
                role="radiogroup"
                aria-label={t("新任务默认值")}
              >
                {(["readonly", "ask", "full"] as PermissionMode[]).map((mode) => (
                  <ModeCard
                    key={mode}
                    mode={mode}
                    selected={defaultMode === mode}
                    onSelect={() => setDefaultMode(mode)}
                  />
                ))}
              </div>

              {serverId && (
                <div className="mt-4 border-t border-line/50 pt-3">
                  <div className="flex items-center gap-2">
                    <p className="min-w-0 flex-1 truncate text-11 text-fg-muted">
                      {t("当前服务器默认")}
                      {serverName ? ` · ${serverName}` : ""}
                    </p>
                    {serverOverridden && (
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => resetServerMode(serverId)}
                      >
                        {t("跟随全局")}
                      </Button>
                    )}
                  </div>
                  <div
                    ref={serverRef} className="mac-segments mt-1.5 flex flex-col gap-1.5 sm:flex-row"
                    role="radiogroup"
                    aria-label={t("当前服务器默认")}
                  >
                    {(["readonly", "ask", "full"] as PermissionMode[]).map((mode) => (
                      <ModeCard
                        key={mode}
                        mode={mode}
                        selected={serverEffective === mode}
                        onSelect={() => setServerMode(serverId, mode)}
                      />
                    ))}
                  </div>
                  <p className="mt-2 text-10 leading-4 text-fg-subtle">
                    {serverOverridden
                      ? t("这台服务器的新任务默认使用上面的权限；生产环境建议设为只读或按需确认。")
                      : t("这台服务器当前跟随全局默认；改这里会为它单独记住。")}
                  </p>
                </div>
              )}

              <div className="mt-4 border-t border-line/50 pt-3">
                <div className="flex items-center gap-2">
                  <p className="min-w-0 flex-1 truncate text-11 text-fg-muted">
                    {t("当前任务覆盖")}
                    {workspaceTitle ? ` · ${workspaceTitle}` : ""}
                  </p>
                  {overridden && (
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() => workspaceId && resetWorkspaceMode(workspaceId)}
                    >
                      {t("跟随默认")}
                    </Button>
                  )}
                </div>
                <div
                  ref={workspaceRef} className="mac-segments mt-1.5 flex flex-col gap-1.5 sm:flex-row"
                  role="radiogroup"
                  aria-label={t("当前任务覆盖")}
                >
                  {(["readonly", "ask", "full"] as PermissionMode[]).map((mode) => (
                    <ModeCard
                      key={mode}
                      mode={mode}
                      selected={current === mode}
                      onSelect={() => workspaceId && setWorkspaceMode(workspaceId, mode)}
                    />
                  ))}
                </div>
                <p className="mt-2 text-10 leading-4 text-fg-subtle">
                  {overridden
                    ? t("这条对话使用上面的覆盖值；新任务仍使用默认值。")
                    : t("这条对话当前跟随默认值；改这里会为它单独记住。")}
                </p>
              </div>

              <div className="mt-3 border-t border-line/50 pt-1">
                <ToggleRow
                  title={t("允许提权")}
                  description={t("允许 Agent 执行 sudo；只读模式仍禁用。需要提权的操作按实际影响确认。")}
                  checked={allowSudo}
                  onChange={setAllowSudo}
                />
              </div>

              <div className="mt-3 border-t border-line/50 pt-3">
                <p className="text-11 text-fg-muted">{t("受保护路径")}</p>
                <p className="mt-1 text-10 leading-4 text-fg-subtle">
                  {t("写入、修改或删除这些路径及其子目录时，即使在完全访问模式下也会强制二次确认。")}
                </p>
                <div className="mt-2 flex items-center gap-1.5">
                  <input
                    type="text"
                    value={pathDraft}
                    onChange={(event) => {
                      setPathDraft(event.target.value);
                      if (pathError) setPathError("");
                    }}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        submitProtectedPath();
                      }
                    }}
                    placeholder={t("输入绝对路径，例如 /etc/nginx 或 /srv/prod")}
                    data-testid="protected-path-input"
                    className="h-7 min-w-0 flex-1 rounded-input border border-line/80 bg-surface-1 px-2 text-11 font-mono text-fg outline-none focus:border-accent/60"
                  />
                  <Button
                    variant="ghost"
                    size="xs"
                    data-testid="protected-path-add"
                    onClick={submitProtectedPath}
                  >
                    {t("添加")}
                  </Button>
                </div>
                {pathError && (
                  <p className="mt-1 text-10 text-danger">{pathError}</p>
                )}
                {protectedPaths.length > 0 ? (
                  <ul className="mt-2 flex flex-wrap gap-1.5">
                    {protectedPaths.map((path) => (
                      <li
                        key={path}
                        className="inline-flex items-center gap-1 rounded-chip border border-line/70 bg-surface-1 px-2 py-0.5 text-10 font-mono text-fg-muted"
                      >
                        <span>{path}</span>
                        <button
                          type="button"
                          onClick={() => removeProtectedPath(path)}
                          aria-label={t("移除受保护路径 {{path}}", { path })}
                          className="ml-0.5 text-fg-subtle hover:text-fg"
                        >
                          ×
                        </button>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="mt-2 text-10 text-fg-subtle">
                    {t("暂无自定义受保护路径。")}
                  </p>
                )}
              </div>
            </section>
            <p className="px-1 text-10 leading-4 text-fg-subtle">
              {t("权限只决定要不要确认，不改变“只查询”任务的只读边界；列出计划本身不授予执行权限。")}
            </p>
          </>
        )}

        {category === "external" && (
          <section className="rounded-card bg-fg/[0.028] px-3 py-3">
            <header className="mb-2">
              <p className="text-10 leading-4 text-fg-subtle">
                {t("当前会话已启用、已连接且绑定到这台服务器 / 工作区的 MCP 连接。调用仍受上面的权限与审批约束。")}
              </p>
              <p className="mt-0.5 text-10 leading-4 text-fg-subtle">
                {t("可调用范围：{{mode}}。只读模式下写入型工具会被拦截。", {
                  mode: t(MODE_LABEL[current]),
                })}
              </p>
            </header>
            {servers === null ? (
              <p className="text-11 text-fg-subtle">{t("正在加载…")}</p>
            ) : external.length === 0 ? (
              <p className="text-10 leading-4 text-fg-subtle">
                {t("当前会话没有可用的外部 MCP 连接。")}
              </p>
            ) : (
              <ul className="flex flex-col gap-1">
                {external.map((server) => {
                  const tools = server.tools.filter((tool) => tool.enabled);
                  const readOnly = tools.filter((tool) => tool.readOnly).length;
                  return (
                    <li
                      key={server.id}
                      className="flex flex-wrap items-center gap-1.5 rounded border border-line/50 px-2 py-1.5"
                    >
                      <span className="min-w-0 flex-1 truncate text-11 text-fg">
                        {server.name}
                      </span>
                      <span className="text-10 text-fg-subtle">
                        {t("{{n}} 个工具（{{read}} 只读）", {
                          n: tools.length,
                          read: readOnly,
                        })}
                      </span>
                      <span className="rounded bg-surface-active px-1 text-9 text-fg-muted">
                        {server.binding?.scope === "server"
                          ? t("当前服务器")
                          : server.binding?.scope === "global"
                            ? t("全局")
                            : t("当前工作区")}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
        )}

        {category === "backup" && (
          <section className="rounded-card bg-fg/[0.028] px-3 py-3">
            <p className="mb-2 text-10 leading-4 text-fg-subtle">
              {t("覆盖超能 Agent 的文件修改与删除；新建文件无需备份。备份失败会取消本次改动并在步骤里说明原因。")}
            </p>

            <ToggleRow
              title={t("修改或覆盖前备份")}
              description={t("只保护本次会被覆盖 / 修改的文件，在同目录留旧版本（.bls-bak. 标记）；新建文件显示「无需备份」。")}
              checked={backup.beforeWrite}
              onChange={(next) => setBackup({ beforeWrite: next })}
            />
            <ToggleRow
              title={t("删除前备份")}
              description={t("删除文件时保护该文件，删除目录时保护整个目标目录；目录同步只保护本次会被覆盖 / 删除的具体文件。")}
              checked={backup.beforeDelete}
              onChange={(next) => setBackup({ beforeDelete: next })}
            />

            <div className="flex items-center gap-3 border-t border-line/50 pt-2.5">
              <div className="min-w-0 flex-1">
                <p className="text-12 text-fg">{t("备份保留期限")}</p>
                <p className="mt-0.5 text-10 leading-4 text-fg-subtle">
                  {retention > 0
                    ? t("当前生效：{{n}} 天，下次备份时清理同目录下过期的本应用备份。", { n: retention })
                    : t("当前生效：永久保留，不会自动清理。")}
                </p>
              </div>
              <Select
                variant="menu"
                className="w-[104px] shrink-0"
                ariaLabel={t("备份保留期限")}
                value={String(retention)}
                onChange={(value) => setBackup({ retentionDays: Number(value) })}
                options={BACKUP_RETENTION_OPTIONS.map((days) => ({
                  value: String(days),
                  label: days === 0 ? t("永久") : t("{{n}} 天", { n: days }),
                }))}
              />
            </div>

            <div className="mt-3 border-t border-line/50 pt-2.5">
              <div className="flex items-center gap-2">
                <p className="min-w-0 flex-1 text-12 text-fg">{t("查看已有备份")}</p>
                <span className="text-10 text-fg-subtle">
                  {t("{{n}} 份已验证", { n: verifiedBackups.length })}
                </span>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => setBackupTick((value) => value + 1)}
                >
                  {t("刷新")}
                </Button>
              </div>
              <p className="mt-0.5 text-10 leading-4 text-fg-subtle">
                {t("只列出当前会话里已确认存在的备份；还原会走 Agent 的权限、审批与变更登记。")}
              </p>
              {backups === null ? (
                <p className="mt-1 text-11 text-fg-subtle">{t("正在加载…")}</p>
              ) : verifiedBackups.length === 0 ? (
                <p className="mt-1 text-10 text-fg-subtle">{t("当前会话还没有已登记的备份。")}</p>
              ) : (
                <ul className="mt-1.5 flex flex-col gap-1">
                  {verifiedBackups.map((change) => (
                    <li
                      key={change.id}
                      className="flex items-start gap-2 rounded border border-line/50 px-2 py-1.5"
                    >
                      <span className="min-w-0 flex-1">
                        <span className="block break-all font-mono text-10 text-fg">
                          {change.path}
                        </span>
                        <span className="mt-0.5 block break-all text-9 text-fg-subtle">
                          {t("备份：{{path}}", { path: change.backupPath ?? "" })}
                        </span>
                        <span className="mt-0.5 block text-9 text-fg-subtle">
                          {[change.server, change.taskId, new Date(change.createdAt).toLocaleString()]
                            .filter(Boolean)
                            .join(" · ")}
                        </span>
                      </span>
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => setRestore(change)}
                      >
                        {t("还原")}
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </section>
        )}

        {category === "scope" && (
          <>
            <section className="rounded-card bg-fg/[0.028] px-3 py-3">
              <p className="mb-2 text-10 leading-4 text-fg-subtle">
                {t("这一页的权限与备份由 Rust 执行器裁决；未接入的入口保留各自原有确认。")}
              </p>
              <ul className="flex flex-col gap-1.5 text-11">
                {[
                  [t("Agent 工具 / 写文件 / 删除 / 服务重启"), t("已覆盖")],
                  [t("MCP 工具调用"), t("已覆盖")],
                  [t("右栏远程编辑保存 / 删除"), t("保留原有确认")],
                  [t("标准模式手工文件操作"), t("保留原有确认与备份")],
                  [t("部署执行器"), t("使用部署自己的确认")],
                ].map(([label, status]) => (
                  <li key={label} className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 text-fg-muted">{label}</span>
                    <span
                      className={cn(
                        "shrink-0 rounded px-1 text-9",
                        status === t("已覆盖")
                          ? "bg-accent/10 text-accent"
                          : "bg-surface-active text-fg-subtle",
                      )}
                    >
                      {status}
                    </span>
                  </li>
                ))}
              </ul>
            </section>
            <p className="px-1 text-10 leading-4 text-fg-subtle">
              {t("权限只决定要不要确认，不改变“只查询”任务的只读边界；列出计划本身不授予执行权限。")}
            </p>
          </>
        )}
      </div>

      {restore && (
        <ConfirmDialog
          open
          title={t("还原备份")}
          description={t(
            "将用备份覆盖 {{target}}：\n{{backup}}\n\n执行前会按当前权限重新核对版本与目标，成功后记为一条真实文件变更。",
            {
              target: restore.path,
              backup: restore.backupPath ?? "",
            },
          )}
          confirmLabel={t("还原")}
          cancelLabel={t("取消")}
          risk="irreversible"
          onCancel={() => setRestore(null)}
          onConfirm={() => {
            const change = restore;
            setRestore(null);
            if (change.backupPath) onRestoreBackup(change.backupPath, change.path);
          }}
        />
      )}
    </SettingsLayout>
  );
}
