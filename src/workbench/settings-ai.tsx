/**
 * P5.5.1 —— 设置里的 **AI 模型** 管理区。
 *
 * # 密钥的边界（写进这一层的形状里）
 *
 * 前端拿到的只有 `has_api_key` 这一个布尔值：
 * * **没有**读取 API Key 的接口；
 * * 编辑时输入框**不回显**原 Key（留空 = 保留原 Key）；
 * * 新建必须填 Key，之后它只存在于系统凭据管理器；
 * * 所有错误都过 `toErrorMessage`：不显示请求头、原始响应或密钥。
 *
 * # 连接测试
 *
 * 由 Rust 侧发一次最小请求，只回状态 / 耗时 / 脱敏错误 / 真实尝试次数。
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatModelName } from "./model-display";
import { HugeiconsIcon } from "@hugeicons/react";
import { Link04Icon, StarsIcon } from "@hugeicons/core-free-icons";
import { Check, ChevronDown, ChevronRight, Eye, EyeOff, Info, Lock, PlugZap, Plus, RefreshCw, SlidersHorizontalIcon, Trash2 } from "@/components/icons";

import {
  opsApi,
  type AiProviderSaveRequest,
  type AiProviderTestResult,
  type AiProviderView,
} from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { ErrorState } from "@/components/ui/error-state";
import { Field, Modal } from "@/components/ui/modal";
import { Checkbox, Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { StatusNotice } from "@/components/ui/status";
import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { useActionError } from "@/hooks/use-action-error";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import { notifyAiProvidersChanged } from "@/stores/ai-providers-sync";
import { catalogKey, providerCatalog, savedModels, useCatalogRevision, type ModelCatalog } from "@/stores/ai-model-catalog";
import { formatTokens } from "./views/terminal/extreme-core/model-choice";

import { EmptyRow, Group, ListGroup } from "./settings-parts";
import { ModelField } from "./ai-models";
import { MODEL_PRESETS, presetFor, type ProviderSetup } from "./ai-provider-presets";
import { AiBrand } from "./ai-brand";
import { ModelCategories, remainingPresets, type ModelCategory } from "./ai-model-categories";
import { ProviderShortcuts } from "./ai-provider-shortcuts";
import { FreeBadge, FreeCatalog } from "./free-model-catalog";
import { freeSourceFor, useFreeIds } from "@/stores/free-models";

/**
 * 能力从哪来。
 *
 * * `auto` —— **自动识别**：不写显式能力，菜单与请求优先使用服务商目录；
 * * `manual` —— **手动覆盖**：只把用户勾选的档位写进配置；
 * * `provider` —— **由供应商决定**：显式声明"没有可调档位"，请求不带
 *   `reasoning_effort` / `context_budget`，句子照常发。
 *
 * 新建默认 `auto`。编辑旧配置时**保留原来的模式**：普通保存不能凭空产生
 * 覆盖值（那会把"未知模型"写成"支持四档 + 1M 预算"）。
 */
type CapabilityMode = "auto" | "manual" | "provider";

type Draft = {
  catalog?: ModelCatalog;
  updatedAt?: number;
  /** `null` = 新建。 */
  id: string | null;
  name: string;
  base_url: string;
  model: string;
  /** 空 = 保留原 Key（编辑时）／新建时必须填。 */
  api_key: string;
  enabled: boolean;
  is_default: boolean;
  allow_insecure_http: boolean;
  timeout_seconds: number;
  max_output_tokens: number;
  capabilityMode: CapabilityMode;
  /** 上下文窗口上限（token）；null = 未单独声明。 */
  contextWindow: number | null;
  /** 该模型支持的思考强度（点选，不手输）。 */
  efforts: string[];
  /** 菜单里可选的上下文档位（点选，不手输）。 */
  budgets: number[];
  /** 多模态输入声明：`null` = 自动检测，`true` = 支持，`false` = 不支持。 */
  supportsImage: boolean | null;
  supportsVideo: boolean | null;
};

/**
 * 思考强度预设。
 *
 * 后端只认这四个值（`reasoning_effort` 的协议枚举），界面上把最高档叫 MAX
 * —— 和极核输入区里的菜单同一套叫法，用户不用记协议里的英文。
 */
const EFFORT_PRESETS: { value: string; label: string }[] = [
  { value: "low", label: "低" },
  { value: "medium", label: "中" },
  { value: "high", label: "高" },
  { value: "max", label: "MAX" },
];

/**
 * 上下文档位预设：覆盖常见窗口档，用户点选即可。
 *
 * 预设会把自己用到的档位填进来；这里必须列全，否则"已选中但界面上没有
 * 对应胶囊"，用户既看不见也改不掉。
 *
 * 不提供"自己填 token 数"：填错一位（300000 而不是 307200）会让请求在窗口
 * 边缘被服务端拒绝，而且菜单上写 300K、请求里是 300000 也说不清。
 */
const BUDGET_PRESETS: { tokens: number; label: string }[] = [
  { tokens: 64 * 1024, label: "64K" },
  { tokens: 128 * 1024, label: "128K" },
  { tokens: 200 * 1024, label: "200K" },
  { tokens: 256 * 1024, label: "256K" },
  { tokens: 300 * 1024, label: "300K" },
  { tokens: 400 * 1024, label: "400K" },
  { tokens: 600 * 1024, label: "600K" },
  { tokens: 1024 * 1024, label: "1M" },
];

function emptyDraft(): Draft {
  return {
    id: null,
    name: "",
    base_url: "",
    model: "",
    api_key: "",
    enabled: true,
    is_default: false,
    allow_insecure_http: false,
    timeout_seconds: 30,
    max_output_tokens: 1200,
    /*
     * **新建默认自动识别**：什么都不勾，保存时也不写显式能力。
     *
     * 以前新建默认勾满四档强度 + 三个预算（含 1M）：接一个未知模型就会把
     * "我们并不知道它支持什么"写成"它支持这些"。
     */
    capabilityMode: "auto",
    contextWindow: null,
    efforts: [],
    budgets: [],
    supportsImage: null,
    supportsVideo: null,
  };
}

function draftFrom(provider: AiProviderView): Draft {
  const manual = provider.capability_override;
  const declaredEfforts = (manual ? manual.efforts : provider.reasoning_efforts) ?? [];
  // 旧配置可能带重复档位：回显时先去重，保存时也不会再写回去。
  const declaredBudgets = [...new Set((manual ? manual.budgets : provider.context_budgets) ?? [])].sort((a, b) => a - b);
  /*
   * **保留原来的模式**。
   *
   * `capability_overridden === false` = 从未声明过（新加字段的旧记录 / 内置表
   * 命中）：进"自动识别"，保存时仍然不写覆盖值。
   *
   * 声明过但两样都是空的 = 用户选了"由供应商决定"（显式空声明）。
   */
  const hasLimitsOverride =
    manual?.context_window != null || manual?.budgets != null || manual?.efforts != null;
  const overridden = provider.capability_overridden === true && hasLimitsOverride;
  const capabilityMode: CapabilityMode = !overridden
    ? "auto"
    : !manual?.context_window && declaredEfforts.length === 0 && declaredBudgets.length === 0
      ? "provider"
      : "manual";
  return {
    id: provider.id,
    name: provider.name,
    catalog: providerCatalog(provider),
    updatedAt: provider.updated_at,
    base_url: provider.base_url,
    model: provider.model,
    // 不回显原 Key；留空即保留。
    api_key: "",
    enabled: provider.enabled,
    is_default: provider.is_default,
    allow_insecure_http: provider.allow_insecure_http,
    timeout_seconds: provider.timeout_seconds,
    max_output_tokens: provider.max_output_tokens,
    capabilityMode,
    // 非手动覆盖时不回填任何档位：菜单来自内置表 / 供应商默认。
    contextWindow:
      capabilityMode === "manual"
        ? (manual ? manual.context_window : provider.context_window) ||
          (declaredBudgets.length > 0 ? Math.max(...declaredBudgets) : null)
        : null,
    efforts: capabilityMode === "manual" ? declaredEfforts : [],
    budgets: capabilityMode === "manual" ? declaredBudgets : [],
    supportsImage: manual?.supports_image ?? null,
    supportsVideo: manual?.supports_video ?? null,
  };
}

const TEST_RESULTS_KEY = "bls-ops.ai-provider-test-results.v1";

function readTestResults(): Record<string, AiProviderTestResult> {
  try {
    const raw = localStorage.getItem(TEST_RESULTS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    return parsed && typeof parsed === "object"
      ? (parsed as Record<string, AiProviderTestResult>)
      : {};
  } catch {
    return {};
  }
}

function writeTestResults(results: Record<string, AiProviderTestResult>) {
  try {
    localStorage.setItem(TEST_RESULTS_KEY, JSON.stringify(results));
  } catch {
    // 存不了就只在本次会话里显示。
  }
}

function ConnectionResult({ result }: { result: AiProviderTestResult }) {
  const { t } = useTranslation();
  if (!result.ok) return <>{result.message}</>;
  const stats = { ms: result.latency_ms, attempts: result.attempts };
  return result.message?.includes("GET /models")
    ? <>{t("已获取模型列表，尚未验证对话权限（{{ms}} 毫秒，{{attempts}} 次尝试）", stats)}</>
    : <>{t("连接成功（{{ms}} 毫秒，{{attempts}} 次尝试）", stats)}</>;
}

function presetDraft({ source, model }: ProviderSetup): Draft {
  return { ...emptyDraft(), name: source.name, base_url: source.baseUrl, model, enabled: true };
}

function FreeModelLabel({ baseUrl, model }: { baseUrl: string; model: string }) {
  const ids = useFreeIds(baseUrl);
  return ids.includes(model) ? <FreeBadge /> : null;
}

export function ConnectPreset({ item, onConnected, onClose }: {
  item: ProviderSetup;
  onConnected: (id: string) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(() => presetDraft(item));
  return <AiProviderForm quick draft={draft} onChange={setDraft} onClose={onClose} onSaved={(saved) => {
    notifyAiProvidersChanged();
    if (saved.enabled) onConnected(saved.id);
    onClose();
  }} />;
}

export function AiProviderSettings({ initialCreate = false, providerHint }: { initialCreate?: boolean; providerHint?: string } = {}) {
  const { t } = useTranslation();
  const [providers, setProviders] = useState<AiProviderView[] | null>(null);
  const revision = useCatalogRevision();
  const [selectedCategory, setCategory] = useState<ModelCategory | null>(null);
  const category = selectedCategory ?? (providers?.length ? "saved" : "preset");
  const [draft, setDraft] = useState<Draft | null>(() => {
    if (!initialCreate) return null;
    const hint = providerHint?.toLowerCase() ?? "";
    const matches = MODEL_PRESETS.filter(p => [p.id, p.name, ...(p.keywords?.split(" ") ?? [])]
      .some(name => name && hint.includes(name.toLowerCase())));
    if (matches.length !== 1) return emptyDraft();
    const p = matches[0];
    const matchesModel = p.models.filter(name => hint.includes(name.toLowerCase()));
    return { ...emptyDraft(), name: p.name, base_url: p.base_url,
      model: matchesModel.length === 1 ? matchesModel[0] : p.models[0] ?? "" };
  });
  const [setup, setSetup] = useState<ProviderSetup | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<AiProviderView | null>(null);
  const [deleteSecret, setDeleteSecret] = useState(false);
  const [busy, setBusy] = useState(false);
  // 原始异常 + 可重试：模型连通性失败要能看清是网络、鉴权还是地址写错。
  const { error, fail, clear, retry } = useActionError();
  // 最近一次连接测试结果：持久化，重开设置仍能看到，不必再测一次才知道上次结论。
  const [results, setResults] = useState<Record<string, AiProviderTestResult>>(readTestResults);

  const load = useCallback(async () => {
    const list = await opsApi.aiProviderList();
    setProviders(list);
    return list;
  }, []);

  useEffect(() => {
    void load().catch((cause) => fail(cause, () => void load()));
  }, [load, fail, revision]);

  const test = async (provider: AiProviderView) => {
    setBusy(true);
    clear();
    try {
      const result = await opsApi.aiProviderTest(provider.id);
      setResults((current) => {
        const next = { ...current, [provider.id]: result };
        writeTestResults(next);
        return next;
      });
    } catch (cause) {
      fail(cause, () => void test(provider));
    } finally {
      setBusy(false);
    }
  };

  const makeDefault = async (provider: AiProviderView) => {
    setBusy(true);
    clear();
    try {
      await opsApi.aiProviderSetDefault(provider.id);
      await load();
      notifyAiProvidersChanged();
    } catch (cause) {
      fail(cause, () => void makeDefault(provider));
    } finally {
      setBusy(false);
    }
  };

  /**
   * 快速启停：走同一份保存接口。
   *
   * 停用默认模型时顺手取消默认，避免"默认指向一个已停用的模型"。
   * 能力声明只在原来就覆盖过时回传，别把自动识别改写成显式覆盖。
   */
  const toggleEnabled = async (provider: AiProviderView) => {
    setBusy(true);
    clear();
    const overridden = provider.capability_overridden === true;
    const manual = provider.capability_override;
    try {
      await opsApi.aiProviderSave({
        id: provider.id,
        name: provider.name,
        provider_kind: provider.provider_kind,
        base_url: provider.base_url,
        model: provider.model,
        api_key: null,
        enabled: !provider.enabled,
        is_default: provider.enabled ? false : provider.is_default,
        allow_insecure_http: provider.allow_insecure_http,
        timeout_seconds: provider.timeout_seconds,
        max_output_tokens: provider.max_output_tokens,
        context_window: manual ? manual.context_window : overridden ? provider.context_window || null : null,
        context_budgets: manual ? manual.budgets : overridden ? provider.context_budgets : null,
        reasoning_efforts: manual ? manual.efforts : overridden ? provider.reasoning_efforts : null,
      });
      await load();
      notifyAiProvidersChanged();
    } catch (cause) {
      fail(cause, () => void toggleEnabled(provider));
    } finally {
      setBusy(false);
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setBusy(true);
    clear();
    try {
      await opsApi.aiProviderDelete(deleteTarget.id, deleteSecret);
      setDeleteTarget(null);
      setDeleteSecret(false);
      await load();
      notifyAiProvidersChanged();
    } catch (cause) {
      fail(cause, () => void confirmDelete());
    } finally {
      setBusy(false);
    }
  };

  return (
    <Group
      title={t("AI 模型")}
      action={
        <Tooltip label={t("添加模型")}>
          <Button
            variant="secondary"
            size="sm"
            aria-label={t("添加模型")}
            onClick={() => setDraft(emptyDraft())}
          >
            <Plus size={13} aria-hidden="true" />
            {t("添加模型")}
          </Button>
        </Tooltip>
      }
    >
      {error ? <ErrorState error={error} compact onRetry={retry} className="px-3 pb-1" /> : null}
      {providers && (
        <div className="mb-4">
          <ModelCategories value={category} onChange={setCategory} saved={providers.length}
            presets={remainingPresets(providers.map((p) => p.base_url)).length} />
        </div>
      )}
      {providers && category === "preset" && <ProviderShortcuts saved={providers} onSetup={setSetup} />}
      {setup && <ConnectPreset item={setup} onConnected={() => {
        setCategory("saved");
        void load().catch((cause) => fail(cause, () => void load()));
      }} onClose={() => setSetup(null)} />}
      {category === "free" && <FreeCatalog onPick={(item) => {
        const matches = providers?.filter((p) => freeSourceFor(p.base_url) === item.source) ?? [];
        const existing = matches.find((p) => p.model === item.model) ?? matches.find((p) => p.enabled);
        if (!existing) setDraft(presetDraft(item));
        else if (existing.model === item.model) setDraft(draftFrom(existing));
        else setDraft({ ...draftFrom(existing), model: item.model, capabilityMode: "auto",
          efforts: [], budgets: [], contextWindow: null });
      }} />}
      {(category === "saved" || providers === null) && <ListGroup>
        {providers === null ? (
          <EmptyRow>{t("加载中")}</EmptyRow>
        ) : providers.length === 0 ? (
          <EmptyRow>{t("还没有模型")}</EmptyRow>
        ) : (
          providers.map((provider) => (
            <div
              key={provider.id}
              className="group flex flex-col gap-1 rounded-xl px-3 py-3.5 transition-colors hover:bg-fg/[0.045]"
            >
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  data-testid={`ai-edit-${provider.id}`}
                  className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                  onClick={() => setDraft(draftFrom(provider))}
                >
                  <AiBrand baseUrl={provider.base_url} size={40} />
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-1.5">
                      <span className="truncate text-12 text-fg">{provider.name}</span>
                      <FreeModelLabel baseUrl={provider.base_url} model={provider.model} />
                      {provider.supports_image ? (
                        <span className="shrink-0 rounded bg-fg/[0.065] px-1.5 text-9 text-fg-muted">
                          {t("图片")}
                        </span>
                      ) : null}
                      {provider.supports_video ? (
                        <span className="shrink-0 rounded bg-fg/[0.065] px-1.5 text-9 text-fg-muted">
                          {t("视频")}
                        </span>
                      ) : null}
                      {provider.is_default ? (
                        <span className="shrink-0 rounded bg-fg/[0.065] px-1.5 text-9 text-fg-muted">
                          {t("默认")}
                        </span>
                      ) : null}
                      {!provider.enabled ? (
                        <span className="shrink-0 text-9 text-fg-subtle">{t("已停用")}</span>
                      ) : null}
                    </span>
                    <span className="block truncate text-11 text-fg-subtle">
                      {formatModelName(provider.model)} · {provider.base_url} ·{" "}
                      {provider.has_api_key ? t("密钥已保存") : t("密钥未保存")}
                    </span>
                    <span className="block truncate text-10 text-fg-subtle">
                      {t("上下文 {{window}} · Work 输出由模型决定", {
                        window: provider.context_window
                          ? formatTokens(provider.context_window)
                          : t("自动"),
                      })}
                    </span>
                  </span>
                  <ChevronRight size={13} className="shrink-0 text-fg-subtle" />
                </button>

                <Tooltip
                  label={provider.enabled ? t("停用") : t("启用")}
                  side="left"
                >
                  <Button
                    variant="ghost"
                    size="xs"
                    aria-label={provider.enabled ? t("停用") : t("启用")}
                    data-testid={`ai-toggle-${provider.id}`}
                    disabled={busy}
                    onClick={() => void toggleEnabled(provider)}
                  >
                    {provider.enabled ? t("停用") : t("启用")}
                  </Button>
                </Tooltip>

                <Tooltip label={t("测试连接")} side="left">
                  <Button
                    variant="ghost"
                    size="xs"
                    className="w-6 px-0"
                    aria-label={t("测试连接")}
                    data-testid={`ai-test-${provider.id}`}
                    disabled={busy}
                    onClick={() => void test(provider)}
                  >
                    <PlugZap size={12} />
                  </Button>
                </Tooltip>

                {!provider.is_default && provider.enabled ? (
                  <Tooltip label={t("设为默认")} side="left">
                    <Button
                      variant="ghost"
                      size="xs"
                      className="w-6 px-0"
                      aria-label={t("设为默认")}
                      data-testid={`ai-default-${provider.id}`}
                      disabled={busy}
                      onClick={() => void makeDefault(provider)}
                    >
                      <Check size={12} />
                    </Button>
                  </Tooltip>
                ) : null}

                <Tooltip label={t("删除模型提供方")} side="left">
                  <Button
                    variant="ghost"
                    size="xs"
                    className="w-6 px-0 opacity-0 hover:bg-danger/10 hover:text-danger group-hover:opacity-100 group-focus-within:opacity-100"
                    aria-label={t("删除模型提供方")}
                    data-testid={`ai-delete-${provider.id}`}
                    onClick={() => {
                      setDeleteTarget(provider);
                      setDeleteSecret(false);
                    }}
                  >
                    <Trash2 size={12} />
                  </Button>
                </Tooltip>
              </div>

              {results[provider.id] ? (
                <p
                  className={cn(
                    "pl-9 text-10",
                    results[provider.id].ok ? "text-fg-muted" : "text-danger",
                  )}
                >
                  <ConnectionResult result={results[provider.id]} />
                </p>
              ) : null}
            </div>
          ))
        )}
      </ListGroup>}

      {draft ? (
        <AiProviderForm
          draft={draft}
          onChange={setDraft}
          onClose={() => setDraft(null)}
          onSaved={async () => {
            setDraft(null);
            setCategory("saved");
            await load();
            notifyAiProvidersChanged();
          }}
        />
      ) : null}

      {deleteTarget ? (
        <ConfirmDialog
          open
          danger
          title={t("删除模型提供方")}
          description={t('Delete "{{name}}"? The saved configuration is removed.', {
            name: deleteTarget.name,
          })}
          confirmLabel={t("删除")}
          pending={busy}
          onCancel={() => {
            setDeleteTarget(null);
            setDeleteSecret(false);
          }}
          onConfirm={() => void confirmDelete()}
        >
          <label className="mt-3 flex items-center gap-2 text-11 text-fg-muted">
            <input
              type="checkbox"
              data-testid="delete-secret"
              checked={deleteSecret}
              onChange={(event) => setDeleteSecret(event.target.checked)}
            />
            {t("同时从系统凭据管理器中删除 API Key")}
          </label>
        </ConfirmDialog>
      ) : null}
    </Group>
  );
}

function AiProviderForm({
  quick = false,
  draft,
  onChange,
  onClose,
  onSaved,
}: {
  quick?: boolean;
  draft: Draft;
  onChange: (draft: Draft) => void;
  onClose: () => void;
  onSaved: (saved: AiProviderView) => Promise<void> | void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<AiProviderTestResult | null>(null);
  // 保存失败留在弹窗里（表单数据不丢），错误带阶段与恢复建议。
  const { error, fail, clear } = useActionError();
  const editing = draft.id !== null;
  const [compact, setCompact] = useState(quick);
  const [advanced, setAdvanced] = useState(
    draft.allow_insecure_http ||
      draft.capabilityMode === "manual" ||
      draft.supportsImage !== null ||
      draft.supportsVideo !== null,
  );
  const [revealed, setRevealed] = useState(false);
  const apiKeyRef = useRef<HTMLInputElement | null>(null);
  // 地址 / 模型 / Key 一变，上次测试结论就不再代表当前配置。
  useEffect(() => {
    setTestResult(null);
  }, [draft.base_url, draft.model, draft.api_key, draft.allow_insecure_http]);
  const original = useRef(draft).current;
  const activePreset = presetFor(draft.base_url)?.id ?? "custom";
  const applyPreset = (preset: typeof MODEL_PRESETS[number]) => {
    if (activePreset === preset.id) return;
    setRevealed(false);
    onChange({
      ...draft, name: t(preset.name), base_url: preset.base_url, model: preset.models[0] ?? "",
      api_key: draft.base_url && draft.base_url !== preset.base_url ? "" : draft.api_key,
      capabilityMode: "auto", efforts: [], budgets: [], contextWindow: null,
    });
    requestAnimationFrame(() => apiKeyRef.current?.focus({ preventScroll: true }));
  };

  const changeModel = (model: string) => {
    if (model === draft.model) return;
    const restore = original.model === model && original.base_url === draft.base_url ? original : emptyDraft();
    onChange({ ...draft, model, capabilityMode: restore.capabilityMode, efforts: restore.efforts,
      budgets: restore.budgets, contextWindow: restore.contextWindow,
      supportsImage: restore.supportsImage, supportsVideo: restore.supportsVideo });
  };

  const useCustom = () => {
    setRevealed(false);
    // 切换到自定义地址时不携带其他服务商的密钥。
    onChange({
      ...emptyDraft(),
      enabled: draft.enabled,
      is_default: draft.is_default,
    });
  };

  /** 保存与"先测一次"共用同一份请求体，避免两处校验漂移。 */
  const buildRequest = (): AiProviderSaveRequest => ({
    id: draft.id,
    name: draft.name.trim(),
    provider_kind: "openai_compatible",
    base_url: draft.base_url.trim(),
    model: draft.model.trim(),
    // 空 = 保留原 Key（前端不回显，也不会读）。
    api_key: draft.api_key.trim() ? draft.api_key : null,
    enabled: draft.enabled,
    is_default: draft.is_default,
    allow_insecure_http: draft.allow_insecure_http,
    timeout_seconds: draft.timeout_seconds,
    max_output_tokens: draft.max_output_tokens,
    /*
     * 能力声明**只按当前模式**写：
     * * 自动识别 —— 一律 `null`，交给服务商目录和已有兼容规则；
     * * 手动覆盖 —— 只写用户勾选的档位；窗口取所选预算的最大档；
     * * 由供应商决定 —— 显式空数组（等于"没有可调档位"），请求不带参数。
     *
     * 这条边界是"普通保存不能凭空产生覆盖值"的落点。
     */
    /*
     * 手动覆盖可以单独写「窗口上限」；旧记录没有这一项时仍回退到最大预算档，
     * 避免升级后把原有配置读成"未知窗口"。
     */
    context_window:
      draft.capabilityMode === "manual"
        ? draft.contextWindow ??
          (draft.budgets.length > 0 ? Math.max(...draft.budgets) : null)
        : null,
    context_budgets:
      draft.capabilityMode === "manual"
        ? [...new Set(draft.budgets)].sort((a, b) => a - b)
        : draft.capabilityMode === "provider"
          ? []
          : null,
    // 按预设顺序输出（后端也按升序用），避免点击顺序影响能力表。
    reasoning_efforts:
      draft.capabilityMode === "manual"
        ? EFFORT_PRESETS.filter((item) => draft.efforts.includes(item.value)).map(
            (item) => item.value,
          )
        : draft.capabilityMode === "provider"
          ? []
          : null,
    supports_image: draft.supportsImage,
    supports_video: draft.supportsVideo,
  });

  const submit = async () => {
    setBusy(true);
    clear();
    try {
      const saved = await opsApi.aiProviderSave(buildRequest());
      // 草稿查询不入库。新密钥保存成功后，用已保存的连接同步目录，不阻塞关闭弹窗。
      if (saved?.enabled && saved.has_api_key && draft.api_key.trim() && !saved.model_ids?.length) {
        const key = catalogKey(saved.id, saved.base_url, saved.updated_at);
        void savedModels(key, saved.id).catch(() => {});
      }
      await onSaved(saved);
    } catch (cause) {
      fail(cause, () => void submit());
    } finally {
      setBusy(false);
    }
  };

  /**
   * 先测连通性，不保存。
   *
   * 新建时必须有 Key；编辑时留空则后端临时读一次已保存的 Key。测试用的
   * 明文 Key 只在这次请求的内存里，不落库、不写钥匙串。
   */
  const testDraft = async () => {
    setTesting(true);
    clear();
    setTestResult(null);
    try {
      const result = await opsApi.aiProviderTestDraft(buildRequest());
      setTestResult(result);
    } catch (cause) {
      fail(cause, () => void testDraft());
    } finally {
      setTesting(false);
    }
  };

  const canTest =
    Boolean(draft.base_url.trim() && draft.model.trim()) &&
    (editing || Boolean(draft.api_key.trim()));

  const modes: { value: CapabilityMode; label: string }[] = [
    { value: "auto", label: t("自动识别") },
    { value: "manual", label: t("手动覆盖") },
    { value: "provider", label: t("由供应商决定") },
  ];
  const saving = busy || testing;
  const endpoint = draft.base_url.trim().replace(/\/+$/, "");
  const useResponses = endpoint.toLowerCase() === "https://api.openai.com/v1";
  const modelIsFree = useFreeIds(draft.base_url).includes(draft.model);
  const modelHint = editing ? t("留空表示沿用已保存的密钥") : t("粘贴服务商提供的 API Key");
  const showKey = revealed && Boolean(draft.api_key);

  return (
    <Modal
      open
      width={compact ? 520 : 610}
      busy={busy}
      className="settings-ai-modal"
      headerPrefix={activePreset !== "custom" ? <AiBrand providerId={activePreset} size={36} /> : (
        <span className="flex size-9 items-center justify-center rounded-[9px] bg-ai/10 text-ai">
          <HugeiconsIcon icon={StarsIcon} size={20} strokeWidth={1.8} aria-hidden="true" />
        </span>
      )}
      title={<span className="flex min-h-9 items-center">{compact ? t("接入 {{provider}}", { provider: draft.name }) : editing ? t("编辑模型") : t("添加模型")}</span>}
      onClose={onClose}
      footer={
        <div className="flex min-w-0 flex-1 flex-col gap-2 border-t border-line/60 pt-3">
          {error ? <div className="max-h-[18vh] overflow-auto"><ErrorState error={error} compact /></div> : null}
          {testResult && (
            <StatusNotice tone={testResult.ok ? "success" : "danger"} className="max-h-[15vh] overflow-auto break-words">
              <ConnectionResult result={testResult} />
            </StatusNotice>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <Tooltip label={canTest ? t("测试连接") : t("先填好 Base URL、模型和 API Key")}>
              <span className="mr-auto inline-flex">
                <Button variant="secondary" size="lg" className="px-3" disabled={saving || !canTest}
                  aria-busy={testing} onClick={() => void testDraft()} data-testid="provider-test-draft">
                  {testing ? <RefreshCw size={14} className="motion-safe:animate-spin" /> : <PlugZap size={14} />}
                  {testing ? t("测试中…") : t("测试连接")}
                </Button>
              </span>
            </Tooltip>
            <Button size="lg" className="px-3" disabled={saving} onClick={onClose}>{t("取消")}</Button>
            <Button variant="primary" size="lg" className="min-w-16" disabled={saving || !canTest || !draft.name.trim()}
              onClick={() => void submit()} data-testid="provider-save">
              {busy ? t("保存中") : t("保存")}
            </Button>
          </div>
        </div>
      }
    >
      <fieldset className="settings-ai-form m-0 flex min-w-0 flex-col gap-3.5 border-0 p-0" disabled={saving}>
        {compact ? (
          <div className="space-y-1.5 rounded-[10px] bg-fg/[0.035] p-3">
            <div className="flex items-center gap-2">
              <AiBrand model={draft.model} baseUrl={draft.base_url} size={26} />
              <span className="min-w-0 flex-1 truncate text-14 font-medium text-fg" title={draft.model}>
                {formatModelName(draft.model)}
              </span>
              {modelIsFree && <FreeBadge />}
              <Button size="xs" className="text-fg-muted" onClick={() => setCompact(false)}>
                {t("更改设置")} <ChevronRight size={12} />
              </Button>
            </div>
            <p className="break-all text-11 text-fg-subtle">{draft.base_url}</p>
          </div>
        ) : (
        <>
        <div className={cn("grid min-w-0 gap-3", !editing && "min-[480px]:grid-cols-2")}>
          {!editing && (
            <Field label={t("选择服务商")}>
              <Select size="lg" ariaLabel={t("选择服务商")} testId="provider-preset"
                value={activePreset} menuMinWidth={320}
                options={[
                  ...MODEL_PRESETS.map((p) => ({ value: p.id, label: t(p.name), icon: <AiBrand providerId={p.id} size={23} />, hint: new URL(p.base_url).hostname })),
                  { value: "custom", label: t("自定义"), icon: <AiBrand size={23} />, separatorBefore: true },
                ]}
                onChange={(id) => {
                  const preset = MODEL_PRESETS.find((p) => p.id === id);
                  if (preset) applyPreset(preset);
                  else useCustom();
                }} />
            </Field>
          )}
          <Field label={t("连接名称")}>
            <Input size="lg" data-testid="provider-name" placeholder={t("为这条连接命名")} value={draft.name}
              onChange={(event) => onChange({ ...draft, name: event.target.value })} />
          </Field>
        </div>
        <div className="min-w-0 space-y-1">
          <div className="flex items-center gap-1.5 text-11 font-medium text-fg-muted">
            <label htmlFor="ai-provider-url">{t("Base URL")}</label>
            <Tooltip label={
              <span className="block max-w-80 break-all">
                {useResponses
                  ? t("Work 对话通过 Responses API 调用工具，模型列表通过 /models 获取。")
                  : t("Format: https://<host>/v1. Keep the provider’s API prefix. The app adds /chat/completions or /models automatically.")}
                {endpoint && <span className="mt-1 block">{t("实际请求：{{endpoint}}", { endpoint: endpoint + (useResponses ? "/responses" : "/chat/completions") })}</span>}
              </span>
            }>
              <Button size="xs" className="size-4 p-0 text-fg-subtle" aria-label={t("查看请求地址")}><Info size={13} /></Button>
            </Tooltip>
          </div>
          <Input size="lg" id="ai-provider-url" data-testid="provider-base-url" value={draft.base_url}
            leading={<HugeiconsIcon icon={Link04Icon} size={16} strokeWidth={1.8} aria-hidden="true" />}
            className="pl-8" placeholder="https://api.example.com/v1"
            autoComplete="off" spellCheck={false}
            onChange={(event) => onChange({ ...draft, base_url: event.target.value })} />
        </div>
        </>
        )}
        <div className="min-w-0 space-y-1">
          <label className="block text-11 font-medium text-fg-muted" htmlFor="ai-provider-key">{t("API Key")}</label>
          <Input ref={apiKeyRef} id="ai-provider-key" size="lg" data-testid="provider-api-key"
            data-autofocus={!editing && original.model && original.base_url ? true : undefined}
            className="pl-8 pr-9"
            type={showKey ? "text" : "password"} autoComplete="off" spellCheck={false}
            leading={<Lock size={14} />} placeholder={modelHint}
            trailing={
              <Button size="xs" className="w-6 p-0" aria-label={showKey ? t("隐藏密钥") : t("显示密钥")}
                disabled={!draft.api_key} aria-pressed={showKey} onClick={() => setRevealed(!showKey)}>
                {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
              </Button>
            }
            value={draft.api_key}
            onChange={(event) => {
              if (!event.target.value) setRevealed(false);
              onChange({ ...draft, api_key: event.target.value });
            }} />
          {activePreset === "qwen" && (
            <p className="text-10 leading-4 text-fg-muted">{t("使用百炼北京地域的普通 API Key，按量计费。套餐密钥需使用专属地址。")}</p>
          )}
          <p className="text-10 leading-4 text-fg-subtle">{t("密钥仅保存在本机的系统凭据管理器中。")}</p>
        </div>
        {!compact && (<>
        <div className="min-w-0 space-y-1">
          <div className="flex min-h-5 items-center gap-2 text-11 font-medium text-fg-muted">
            {t("默认模型")} {modelIsFree && <FreeBadge />}
          </div>
          <ModelField key={activePreset} id={draft.id} baseUrl={draft.base_url} apiKey={draft.api_key}
            catalog={original.base_url === draft.base_url ? original.catalog : undefined}
            updatedAt={original.base_url === draft.base_url ? original.updatedAt : undefined}
            allowInsecureHttp={draft.allow_insecure_http}
            saved={original.base_url === draft.base_url ? original.model : undefined}
            value={draft.model} onChange={changeModel} />
        </div>
        <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
          <Checkbox data-testid="provider-enabled" label={t("启用")} checked={draft.enabled}
            onChange={(event) => onChange({ ...draft, enabled: event.target.checked })} />
          <Checkbox data-testid="provider-default" label={t("设为默认模型")} checked={draft.is_default}
            onChange={(event) => onChange({ ...draft, is_default: event.target.checked })} />
        </div>
        <div className="min-w-0 rounded-[10px] bg-fg/[0.03]">
          <Button className="h-10 w-full justify-start px-3 text-12" data-testid="provider-advanced"
            aria-expanded={advanced} onClick={(event) => {
              const section = event.currentTarget.parentElement;
              setAdvanced(!advanced);
              if (!advanced) requestAnimationFrame(() => section?.scrollIntoView({ block: "nearest" }));
            }}>
            <SlidersHorizontalIcon size={14} />
            <span className="shrink-0">{t("高级设置")}</span>
            <span className="ml-auto min-w-0 truncate text-11 font-normal text-fg-subtle">
              {!advanced && [t("{{n}} 秒", { n: draft.timeout_seconds }),
                modes.find((mode) => mode.value === draft.capabilityMode)?.label].join(" · ")}
            </span>
            <ChevronDown size={14} className={cn("shrink-0 motion-safe:transition-transform", advanced && "rotate-180")} />
          </Button>
          {advanced && (
            <div className="space-y-3 px-3 pb-3 pt-1">
              <div className="grid grid-cols-2 gap-3">
                <Field label={t("超时（秒）")}>
                  <Input type="number" min={5} max={180} data-testid="provider-timeout"
                    value={draft.timeout_seconds}
                    onChange={(event) => onChange({ ...draft, timeout_seconds: Number(event.target.value) })} />
                </Field>
                <Field label={t("最大输出 Token（不含 Work 对话）")}>
                  <Input type="number" min={128} max={8000} data-testid="provider-max-tokens"
                    value={draft.max_output_tokens}
                    onChange={(event) => onChange({ ...draft, max_output_tokens: Number(event.target.value) })} />
                </Field>
              </div>
              <div className="space-y-1.5">
                <p className="text-11 font-medium text-fg-muted">{t("能力来源")}</p>
                <MacSegmentedControl data-testid="provider-capability-mode" aria-label={t("能力来源")}
                  className="w-full flex-wrap [&>button]:min-h-7 [&>button]:flex-auto"
                  options={modes} value={draft.capabilityMode}
                  onChange={(mode) => onChange({ ...draft, capabilityMode: mode as CapabilityMode })} />
                <p className="text-10 leading-4 text-fg-subtle">
                  {draft.capabilityMode === "auto" ? t("从服务商目录读取上下文和思考档位。未提供档位时使用服务商默认值。")
                    : draft.capabilityMode === "provider" ? t("请求中省略思考强度和上下文预算。")
                    : t("只勾选模型支持的档位，预算不能超过上下文窗口。")}
                </p>
              </div>
              {draft.capabilityMode === "manual" && (
                <>
                  <Field label={t("上下文窗口上限（Token）")}>
                    <Input type="number" min={4096} step={1} data-testid="provider-context-window"
                      value={draft.contextWindow ?? ""}
                      onChange={(event) => onChange({ ...draft, contextWindow: event.target.value ? Number(event.target.value) : null })} />
                  </Field>
                  <div className="space-y-1.5">
                    <p className="text-11 font-medium text-fg-muted">{t("思考强度")}</p>
                    <div className="grid grid-cols-2 gap-2 min-[460px]:grid-cols-4" data-testid="provider-efforts">
                      {EFFORT_PRESETS.map(({ value, label }) => (
                        <Checkbox key={value} label={t(label)} checked={draft.efforts.includes(value)}
                          onChange={(event) => onChange({ ...draft, efforts: event.target.checked
                            ? [...draft.efforts, value] : draft.efforts.filter((entry) => entry !== value) })} />
                      ))}
                    </div>
                  </div>
                  <div className="space-y-1.5">
                    <p className="text-11 font-medium text-fg-muted">{t("可选上下文预算")}</p>
                    <div className="grid grid-cols-2 gap-2 min-[460px]:grid-cols-4" data-testid="provider-context-budgets">
                      {BUDGET_PRESETS.map(({ tokens, label }) => (
                        <Checkbox key={tokens} label={label} checked={draft.budgets.includes(tokens)}
                          onChange={(event) => onChange({ ...draft, budgets: event.target.checked
                            ? [...draft.budgets, tokens] : draft.budgets.filter((entry) => entry !== tokens) })} />
                      ))}
                    </div>
                  </div>
                </>
              )}
              <div className="space-y-2 border-t border-line/60 pt-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="text-11 font-medium text-fg-muted">{t("多模态能力（图片 / 视频）")}</p>
                  <span className="text-10 text-fg-subtle">
                    {t("不支持视频时会自动抽取关键帧给视觉模型；可按实际模型手动填写")}
                  </span>
                </div>
                <div className="grid grid-cols-1 gap-2 min-[460px]:grid-cols-2">
                  {([
                    {
                      key: "image",
                      label: t("图片输入"),
                      value: draft.supportsImage,
                      testId: "provider-supports-image",
                      onSelect: (next: boolean | null) => onChange({ ...draft, supportsImage: next }),
                    },
                    {
                      key: "video",
                      label: t("视频输入"),
                      value: draft.supportsVideo,
                      testId: "provider-supports-video",
                      onSelect: (next: boolean | null) => onChange({ ...draft, supportsVideo: next }),
                    },
                  ] as const).map((item) => {
                    const encoded = item.value === null ? "auto" : item.value ? "yes" : "no";
                    return (
                      <div key={item.key} className="space-y-1">
                        <span className="block text-10 text-fg-subtle">{item.label}</span>
                        <MacSegmentedControl
                          data-testid={item.testId}
                          aria-label={item.label}
                          className="w-full [&>button]:min-h-7 [&>button]:flex-1"
                          options={[
                            { value: "auto", label: t("自动") },
                            { value: "yes", label: t("支持") },
                            { value: "no", label: t("不支持") },
                          ]}
                          value={encoded}
                          onChange={(next) =>
                            item.onSelect(next === "auto" ? null : next === "yes")
                          }
                        />
                      </div>
                    );
                  })}
                </div>
              </div>
              <div className="space-y-1 border-t border-line/60 pt-3">
                <Checkbox data-testid="provider-insecure" label={t("允许非本机地址使用明文 HTTP")}
                  checked={draft.allow_insecure_http}
                  onChange={(event) => onChange({ ...draft, allow_insecure_http: event.target.checked })} />
                <p className={cn("pl-5 text-10", draft.allow_insecure_http ? "text-warning" : "text-fg-subtle")}>
                  {t("仅在完全信任的自建网关上开启。")}
                </p>
              </div>
            </div>
          )}
        </div>
        </>)}
      </fieldset>
    </Modal>
  );
}
