/**
 * 超能对话 `.blschat` 导入预览与可配置选项弹窗。
 *
 * 将置顶排序、标题区分标识、跨机主机地址匹配三项行为以带说明的开关展示给用户，
 * 在最终确认前完全透明且按次可控。
 */
import { useTranslation } from "react-i18next";
import type {
  ExtremeChatImportOptions,
  ExtremeChatImportPreview,
  ServerRecord,
} from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import { Modal } from "@/components/ui/modal";
import { Switch } from "@/workbench/settings-parts";

export type ExtremeChatImportOptionDraft = Omit<ExtremeChatImportOptions, "titleSuffix">;

export const DEFAULT_EXTREME_CHAT_IMPORT_OPTIONS: ExtremeChatImportOptionDraft = {
  pinToTop: true,
  markImportedTitle: true,
  matchServerByHost: false,
};

function OptionRow({
  label,
  description,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  description: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <div className="flex items-start justify-between gap-3 py-1.5 first:pt-0 last:pb-0">
      <div className="min-w-0 flex-1">
        <p className={disabled ? "text-11 font-medium text-fg-muted" : "text-11 font-medium text-fg"}>
          {label}
        </p>
        <p className="mt-0.5 text-10 leading-relaxed text-fg-subtle">{description}</p>
      </div>
      <div className="pt-0.5">
        <Switch label={label} checked={checked} disabled={disabled} onChange={onChange} />
      </div>
    </div>
  );
}

export function ExtremeChatImportModal({
  pendingImport,
  busy,
  errorText,
  servers,
  assignments,
  onAssignmentsChange,
  options,
  onOptionsChange,
  formatSize,
  onClose,
  onConfirm,
}: {
  pendingImport: { path: string; preview: ExtremeChatImportPreview } | null;
  busy: boolean;
  errorText: string | null;
  servers: ServerRecord[];
  assignments: Record<string, string>;
  onAssignmentsChange: (next: Record<string, string>) => void;
  options: ExtremeChatImportOptionDraft;
  onOptionsChange: (next: ExtremeChatImportOptionDraft) => void;
  formatSize: (bytes: number) => string;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  const serverMode = pendingImport?.preview.serverMode ?? null;
  const isAssignMode = serverMode === "assign";
  const isIncludedMode = serverMode === "included";

  const hostMatchDescription = isAssignMode
    ? t("当前备份需为每条对话手动选择服务器，此项不适用。")
    : isIncludedMode
      ? t(
          "本机已有同地址、同端口且无跳板机的唯一服务器时直接复用（保留原凭据，不新建重复配置）；存在多台或关闭时按备份新建。",
        )
      : t(
          "原服务器 ID 在本机不存在时，仅当本机恰好有一台同地址服务器才自动绑定；存在多台或关闭时保持「未关联服务器」，避免误绑。",
        );

  return (
    <Modal
      open={pendingImport !== null}
      width={500}
      title={t("导入对话")}
      description={
        pendingImport
          ? t("来自 {{path}} · 版本 {{version}} · {{size}}", {
              path: pendingImport.path,
              version: pendingImport.preview.appVersion || "—",
              size: formatSize(pendingImport.preview.bytes),
            })
          : undefined
      }
      onClose={() => {
        if (!busy) onClose();
      }}
    >
      {pendingImport && (
        <div data-testid="extreme-chat-import-modal" className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2 rounded-[10px] bg-fg/[0.04] px-3 py-2 text-11 text-fg">
            <span>
              {t("{{workspaces}} 条对话 · {{messages}} 条消息 · {{tasks}} 条任务", {
                workspaces: pendingImport.preview.workspaces,
                messages: pendingImport.preview.messages,
                tasks: pendingImport.preview.tasks,
              })}
            </span>
          </div>

          {isIncludedMode && (
            <p className="text-11 text-fg-muted">
              {t(
                "将匹配或创建 {{n}} 个服务器配置并关联对话；密码和私钥不会导入，新建的服务器需重新配置凭据。",
                { n: pendingImport.preview.servers ?? 0 },
              )}
            </p>
          )}
          {isAssignMode && (
            <div className="space-y-1 text-11 text-fg-muted">
              <p>{t("请为每条对话选择已有服务器。历史服务记录仅供参考，需要重新检查。")}</p>
              {servers.length === 0 && (
                <p className="text-warning">{t("当前没有服务器，请先添加服务器后再导入。")}</p>
              )}
            </div>
          )}
          {errorText && (
            <p role="alert" className="text-11 text-danger">
              {errorText}
            </p>
          )}

          {pendingImport.preview.items.length > 0 && (
            <div className="max-h-44 overflow-y-auto rounded-[10px] bg-fg/[0.03] p-1">
              {pendingImport.preview.items.map((item, idx) => (
                <div
                  key={item.id || `${item.title}-${idx}`}
                  className="flex flex-wrap items-center gap-2 rounded-[8px] px-2.5 py-2 text-11"
                >
                  <span className="min-w-[120px] flex-1 break-words text-fg">
                    {item.title || t("未命名对话")}
                  </span>
                  {isAssignMode ? (
                    <select
                      aria-label={t("为 {{title}} 选择服务器", {
                        title: item.title || t("未命名对话"),
                      })}
                      value={assignments[item.id] ?? ""}
                      onChange={(event) =>
                        onAssignmentsChange({ ...assignments, [item.id]: event.target.value })
                      }
                      className="max-w-full rounded-md border border-line bg-surface-1 px-2 py-1 text-fg"
                    >
                      <option value="">{t("选择服务器")}</option>
                      {servers.map((server) => (
                        <option key={server.id} value={server.id}>
                          {server.name} · {server.username}@{server.host}:{server.port}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <span className="max-w-[45%] truncate text-10 text-fg-subtle">
                      {item.server}
                    </span>
                  )}
                </div>
              ))}
            </div>
          )}

          <div
            data-testid="extreme-chat-import-options"
            className="divide-y divide-line/50 rounded-[10px] bg-fg/[0.03] px-3 py-2.5"
          >
            <p className="pb-2 text-11 font-medium text-fg">{t("导入选项与说明")}</p>
            <div className="divide-y divide-line/40 pt-2">
              <OptionRow
                label={t("导入后置顶显示")}
                description={t(
                  "开启后将导入对话的活跃时间设为当前时刻，直接显示在左栏顶部；关闭则保留原记录时间。",
                )}
                checked={options.pinToTop}
                disabled={busy}
                onChange={(pinToTop) => onOptionsChange({ ...options, pinToTop })}
              />
              <OptionRow
                label={t("标题追加「（导入）」标识")}
                description={t(
                  "便于区分本机原有对话与重复导入的副本（已有标识不重复追加）；关闭则保持原标题不变。",
                )}
                checked={options.markImportedTitle}
                disabled={busy}
                onChange={(markImportedTitle) =>
                  onOptionsChange({ ...options, markImportedTitle })
                }
              />
              <OptionRow
                label={t("跨机按主机地址自动关联服务器")}
                description={hostMatchDescription}
                checked={!isAssignMode && options.matchServerByHost}
                disabled={busy || isAssignMode}
                onChange={(matchServerByHost) =>
                  onOptionsChange({ ...options, matchServerByHost })
                }
              />
            </div>
          </div>

          <p className="text-11 leading-relaxed text-fg-muted">
            {t(
              "导入将以新增方式保存，所有对话与关联任务均会重新分配全新 ID，不会覆盖或影响现有记录。",
            )}
          </p>

          <div className="mt-1 flex items-center justify-end gap-2">
            <Button variant="ghost" size="xs" disabled={busy} onClick={onClose}>
              {t("取消")}
            </Button>
            <Button
              variant="secondary"
              size="xs"
              data-testid="extreme-chat-import-confirm"
              disabled={
                busy ||
                (isAssignMode &&
                  pendingImport.preview.items.some((item) => !item.id || !assignments[item.id]))
              }
              onClick={onConfirm}
            >
              {busy ? t("导入中…") : t("确认导入（新增）")}
            </Button>
          </div>
        </div>
      )}
    </Modal>
  );
}
