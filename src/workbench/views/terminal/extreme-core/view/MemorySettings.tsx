import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import type { ExtremeMemory } from "@/api/types/extreme";
import { BrandAiStudioIcon, ChevronRight, Plus, Settings } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Field, Modal, fieldClass } from "@/components/ui/modal";
import { isRecovery, RECOVERY_LIFETIME } from "../recovery-memory";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { SettingsLayout, type SettingsNavItem } from "@/workbench/SettingsLayout";
import { ListGroup, Switch } from "@/workbench/settings-parts";

type MemoryCategory = "saved" | "settings";

const MEMORY_CATEGORIES: readonly SettingsNavItem<MemoryCategory>[] = [
  { id: "saved", title: "已保存的记忆", icon: BrandAiStudioIcon },
  { id: "settings", title: "记忆设置", icon: Settings },
];

export function MemorySettings({ initialContent }: { initialContent?: string } = {}) {
  const { t } = useTranslation();
  const [category, setCategory] = useState<MemoryCategory>("saved");
  const memoryEnabled = useExtremeSettingsStore((state) => state.memoryEnabled);
  const recoveryEnabled = useExtremeSettingsStore((state) => state.recoveryMemoryEnabled);
  const servers = useDomainStore((state) => state.servers);
  const updateSettings = useExtremeSettingsStore((state) => state.update);
  const [items, setItems] = useState<ExtremeMemory[]>([]);
  const [formOpen, setFormOpen] = useState(initialContent !== undefined);
  const [text, setText] = useState(initialContent ?? "");
  const editorRef = useRef<HTMLTextAreaElement>(null);
  const [title, setTitle] = useState("");
  const [editing, setEditing] = useState<ExtremeMemory | null>(null);
  const [remove, setRemove] = useState<ExtremeMemory | null>(null);
  const [clearAll, setClearAll] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const reload = async () => setItems(await opsApi.extremeMemoryList());

  useEffect(() => {
    void reload().catch((cause) => setError(String(cause)));
  }, []);

  const openCreate = () => {
    setError("");
    setEditing(null);
    setTitle("");
    setText("");
    setFormOpen(true);
    requestAnimationFrame(() => editorRef.current?.focus({ preventScroll: true }));
  };

  const openEdit = (item: ExtremeMemory) => {
    setError("");
    setEditing(item);
    setTitle(item.title ?? "");
    setText(item.content);
    setFormOpen(true);
    requestAnimationFrame(() => editorRef.current?.focus({ preventScroll: true }));
  };

  const closeForm = () => {
    if (busy) return;
    setFormOpen(false);
    setEditing(null);
    setTitle("");
    setText("");
    setError("");
  };

  const save = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    setError("");
    try {
      await opsApi.extremeMemorySave({
        id: editing?.id ?? crypto.randomUUID(),
        scope: "global",
        serverId: null,
        workspaceId: null,
        title: title.trim(),
        content: text.trim(),
        source: "user",
        updatedAt: Date.now(),
      });
      await reload();
      setFormOpen(false);
      setText("");
      setTitle("");
      setEditing(null);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsLayout
      heading={t("记忆")}
      items={MEMORY_CATEGORIES.map((item) => ({ ...item, title: t(item.title) }))}
      category={category}
      onCategoryChange={setCategory}
      headerActions={
        category === "saved" ? (
          <Button size="sm" variant="secondary" data-testid="memory-add-button" onClick={openCreate}>
            <Plus size={13} /> {t("添加记忆")}
          </Button>
        ) : undefined
      }
    >
      {category === "saved" ? (
        <div className="space-y-3">
          {!memoryEnabled && (
            <p className="rounded-xl border border-line/60 bg-surface-2 px-3.5 py-2.5 text-12 leading-5 text-fg-muted">
              {t("已关闭自动读取和保存；已有记忆仍可在此管理，会话历史不受影响。")}
            </p>
          )}
          {error && !formOpen && !remove && !clearAll && (
            <p role="alert" className="break-words text-12 text-danger">
              {error}
            </p>
          )}
          {items.length > 0 && (
            <div className="flex items-center justify-between gap-2">
              <span className="text-12 text-fg-muted">
                {t("已保存 {{count}} 条", { count: items.length })}
              </span>
              <Button
                size="xs"
                variant="ghost"
                onClick={() => {
                  setError("");
                  setClearAll(true);
                }}
              >
                {t("清空长期记忆")}
              </Button>
            </div>
          )}
          <div className="space-y-2">
            {items.length === 0 && (
              <p className="rounded-xl border border-dashed border-line/60 px-4 py-8 text-center text-12 text-fg-subtle">
                {t("暂无长期记忆")}
              </p>
            )}
            {items.map((item) => (
              <details
                key={item.id}
                className="group rounded-xl border border-line/60 bg-surface-2"
              >
                <summary className="flex cursor-pointer list-none items-center gap-2 rounded-xl px-4 py-3 text-13 font-medium text-fg hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent [&::-webkit-details-marker]:hidden">
                  <ChevronRight
                    size={14}
                    className="shrink-0 text-fg-subtle transition-transform group-open:rotate-90"
                  />
                  <span className="min-w-0 flex-1 truncate">
                    {item.title?.trim() ||
                      item.content.trim().split(/\n|[。！？]/)[0].slice(0, 80) ||
                      t("记忆")}
                  </span>
                  {isRecovery(item) ? (
                    <span className="shrink-0 text-11 text-accent">{t("操作经验")}</span>
                  ) : item.scope !== "global" && (
                    <span className="shrink-0 text-11 text-fg-subtle">{t("旧记录")}</span>
                  )}
                </summary>
                <div className="space-y-3 px-4 pb-3 pt-1">
                  <p className="whitespace-pre-wrap break-words text-13 leading-6 text-fg-muted">
                    {isRecovery(item) ? t("失败 → 成功") + " · " : ""}{item.content}
                  </p>
                  <div className="flex flex-wrap items-center gap-2 text-11 text-fg-subtle">
                    <span>
                      {isRecovery(item)
                        ? t("仅限服务器 {{server}}", { server: servers.find((server) => server.id === item.serverId)?.name ?? item.serverId })
                        : item.scope === "global"
                          ? t("全局记忆")
                          : t("旧记录：未自动使用，编辑保存后转为全局")}
                    </span>
                    <span>
                      {isRecovery(item)
                        ? Date.now() - item.updatedAt < RECOVERY_LIFETIME ? t("30 天内可参考") : t("已过期，不再引用")
                        : item.source === "user-choice"
                        ? t("来自用户选择")
                        : item.source.startsWith("observed:")
                          ? t("服务器实测，7 天后不自动引用")
                          : t("用户保存")}{" "}
                      · {new Date(item.updatedAt).toLocaleString()}
                    </span>
                    {!isRecovery(item) && item.source.startsWith("observed:") && (
                      <span title={item.source}>
                        {t("来源记录")} · {item.source.slice(9)}
                      </span>
                    )}
                    <span className="ml-auto" />
                    {!isRecovery(item) && (
                      <Button size="xs" variant="ghost" onClick={() => openEdit(item)}>
                        {t("编辑")}
                      </Button>
                    )}
                    <Button
                      size="xs"
                      variant="ghost"
                      className="hover:bg-danger/10 hover:text-danger"
                      onClick={() => {
                        setError("");
                        setRemove(item);
                      }}
                    >
                      {t("删除")}
                    </Button>
                  </div>
                </div>
              </details>
            ))}
          </div>
        </div>
      ) : (
        <div className="space-y-3">
          <ListGroup>
            <div className="page-form-row">
              <div className="min-w-0 flex-1">
                <p className="page-form-label">{t("在对话中使用长期记忆")}</p>
                <p className="page-form-help">
                  {t(
                    "记忆保存在本机，开启后供所有对话参考。服务器状态可能变化，执行前仍会核实；请勿保存密码、密钥和令牌。",
                  )}
                </p>
              </div>
              <Switch
                label={t("在对话中使用长期记忆")}
                checked={memoryEnabled}
                onChange={(next) => updateSettings({ memoryEnabled: next })}
              />
            </div>
            <div className="page-form-row">
              <div className="min-w-0 flex-1">
                <p className="page-form-label">{t("操作自动纠错")}</p>
                <p className="page-form-help">
                  {t("命令失败后换方法成功并通过验证时，记住命令写法。30 天内同一服务器的相同任务会优先参考，执行前仍需核实权限。")}
                </p>
              </div>
              <Switch
                label={t("操作自动纠错")}
                checked={memoryEnabled && recoveryEnabled}
                disabled={!memoryEnabled}
                onChange={(next) => updateSettings({ recoveryMemoryEnabled: next })}
              />
            </div>
          </ListGroup>
          {!memoryEnabled && (
            <p className="page-form-help px-1">
              {t("已关闭自动读取和保存；已有记忆仍可在此管理，会话历史不受影响。")}
            </p>
          )}
          <div className="space-y-1.5 px-1">
            <p className="page-form-help">
              {t("可在对话中说“记住：部署前先备份”，保存后所有对话都可以参考。")}
            </p>
            <p className="page-form-help">
              {t(
                "明确表达的长期习惯和个人偏好选择可能自动保存；任务或服务器的临时选择仍只留在对话上下文中。",
              )}
            </p>
          </div>
        </div>
      )}

      <Modal
        open={formOpen}
        title={editing ? t("编辑记忆") : t("添加记忆")}
        onClose={closeForm}
        size="md"
        footer={
          <>
            <Button size="sm" variant="ghost" disabled={busy} onClick={closeForm}>
              {t("取消")}
            </Button>
            <Button size="sm" variant="secondary" disabled={!text.trim() || busy} onClick={() => void save()}>
              {editing ? t("保存修改") : t("添加记忆")}
            </Button>
          </>
        }
      >
        <div className="space-y-3">
          <Field label={t("记忆标题")}>
            <input
              value={title}
              onChange={(event) => setTitle(event.target.value)}
              maxLength={120}
              aria-label={t("记忆标题")}
              placeholder={t("记忆标题（留空时自动生成）")}
              className={fieldClass}
            />
          </Field>
          <Field label={t("记忆")}>
            <textarea
              ref={editorRef}
              value={text}
              onChange={(event) => setText(event.target.value)}
              maxLength={800}
              rows={4}
              placeholder={t("例如：部署前先检查站点目录")}
              className={`${fieldClass} h-auto resize-y py-2 leading-5`}
            />
          </Field>
          {error && (
            <p role="alert" className="break-words text-12 text-danger">
              {error}
            </p>
          )}
        </div>
      </Modal>

      <ConfirmDialog
        open={Boolean(remove)}
        title={t("删除长期记忆？")}
        description={t("删除后，后续对话将不再使用这条记忆。已有对话记录不受影响。")}
        danger
        pending={busy}
        error={error || undefined}
        onCancel={() => {
          setError("");
          setRemove(null);
        }}
        onConfirm={() => {
          if (!remove || busy) return;
          setBusy(true);
          void opsApi
            .extremeMemoryDelete(remove.id)
            .then(reload)
            .then(() => setRemove(null))
            .catch((cause) => setError(String(cause)))
            .finally(() => setBusy(false));
        }}
      />

      <ConfirmDialog
        open={clearAll}
        title={t("清空所有长期记忆？")}
        description={t("这会删除所有范围的长期记忆，已有对话历史不受影响。")}
        danger
        pending={busy}
        error={error || undefined}
        onCancel={() => {
          setError("");
          setClearAll(false);
        }}
        onConfirm={() => {
          if (busy) return;
          setBusy(true);
          void opsApi
            .extremeMemoryClear()
            .then(reload)
            .then(() => {
              setClearAll(false);
              setEditing(null);
              setTitle("");
              setText("");
            })
            .catch((cause) => setError(String(cause)))
            .finally(() => setBusy(false));
        }}
      />
    </SettingsLayout>
  );
}
