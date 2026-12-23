import { nativeReady } from "@/platform/macos/bridge";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronRight } from "@/components/icons";
import { SearchField } from "@/components/ui/input";
import type { PromptBarModel } from "@/components/ui/prompt-bar";
import { cn } from "@/lib/cn";
import { ChatModelMenu } from "@/workbench/ai-models";
import { presetFor, type ProviderSetup } from "@/workbench/ai-provider-presets";
import { formatModelName } from "@/workbench/model-display";
import { cachedModels, catalogKey } from "@/stores/ai-model-catalog";
import type { ProviderChoice } from "./model-choice";

/** 快速模型列表单次最多展示条数，避免一次铺开全部模型。 */
export const MAX_QUICK_MODELS = 10;

export interface QuickModelTarget {
  providerId: string;
  model: string;
  configuredModel?: string;
}

/** 构造快速模型列表：当前选中模型始终置顶，紧跟同一服务商其余同级模型，再接其余已保存服务商。 */
export function buildQuickModels(
  providers: ProviderChoice[],
  provider?: ProviderChoice,
): {
  models: PromptBarModel[];
  modelTargets: Map<string, QuickModelTarget>;
  activeModelKey: string;
} {
  const list: PromptBarModel[] = [];
  const targets = new Map<string, QuickModelTarget>();
  const makeKey = (id: string, model: string) => `${id}::${model}`;

  if (provider) {
    const liveCatalog = cachedModels(
      catalogKey(provider.id, provider.baseUrl ?? "", provider.updatedAt),
      provider.catalog,
    );
    const presetModels = presetFor(provider.baseUrl)?.models ?? [];
    const siblingIds = Array.from(
      new Set([
        provider.model,
        ...(provider.configuredModel ? [provider.configuredModel] : []),
        ...(liveCatalog?.length ? liveCatalog : presetModels),
      ]),
    );
    for (const modelId of siblingIds) {
      const key = makeKey(provider.id, modelId);
      targets.set(key, {
        providerId: provider.id,
        model: modelId,
        configuredModel: provider.configuredModel,
      });
      list.push({
        key,
        name: formatModelName(modelId),
        tag: provider.name,
      });
    }
  }

  const others = providers.filter((item) => item.id !== provider?.id);
  others.forEach((item, index) => {
    const key = makeKey(item.id, item.model);
    targets.set(key, {
      providerId: item.id,
      model: item.model,
      configuredModel: item.configuredModel,
    });
    list.push({
      key,
      name: formatModelName(item.model),
      tag: item.name,
      separatorBefore: list.length > 0 && index === 0,
    });
  });

  return {
    models: list,
    modelTargets: targets,
    activeModelKey: provider ? makeKey(provider.id, provider.model) : "",
  };
}

export function QuickModelPicker({
  models,
  activeKey,
  onPickModel,
  providers,
  active,
  onSetup,
  onPickProvider,
  onClose,
}: {
  models: PromptBarModel[];
  activeKey: string;
  onPickModel: (item: PromptBarModel) => void;
  providers: ProviderChoice[];
  active?: ProviderChoice;
  onSetup?: (item: ProviderSetup) => void;
  onPickProvider: (providerId: string, model: string) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [mode, setMode] = useState<"quick" | "all">(() => nativeReady() ? "all" : "quick");
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  const searchWrapRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (mode !== "quick") return;
    const frame = requestAnimationFrame(() =>
      searchWrapRef.current?.querySelector("input")?.focus({ preventScroll: true }),
    );
    return () => cancelAnimationFrame(frame);
  }, [mode]);

  const trimmed = query.trim().toLowerCase();
  const filtered = useMemo(() => {
    if (!trimmed) return models;
    return models.filter((item) => {
      const rawId = item.key.includes("::") ? item.key.slice(item.key.indexOf("::") + 2) : item.key;
      return (
        item.name.toLowerCase().includes(trimmed) ||
        rawId.toLowerCase().includes(trimmed) ||
        (item.tag ?? "").toLowerCase().includes(trimmed)
      );
    });
  }, [models, trimmed]);

  const visible = useMemo(() => filtered.slice(0, MAX_QUICK_MODELS), [filtered]);
  const overflowCount = filtered.length - visible.length;

  useEffect(() => {
    setHighlight(0);
    if (listRef.current) listRef.current.scrollTop = 0;
  }, [trimmed]);

  if (mode === "all") {
    return (
      <div className="w-[688px] max-w-full" style={{ maxHeight: "inherit" }}>
        <ChatModelMenu
          providers={providers}
          active={active}
          onSetup={onSetup}
          onPick={onPickProvider}
        />
      </div>
    );
  }

  return (
    <div
      data-quick-model-picker=""
      className="flex w-[280px] max-w-full flex-col overflow-hidden rounded-2xl border border-line/60 bg-[var(--pb-menu)] text-13 leading-5 text-fg shadow-[0_12px_44px_-10px_rgb(0_0_0/0.24)]"
      style={{ maxHeight: "inherit" }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "ArrowDown" && visible.length) {
          event.preventDefault();
          setHighlight((index) => (index + 1) % visible.length);
        } else if (event.key === "ArrowUp" && visible.length) {
          event.preventDefault();
          setHighlight((index) => (index <= 0 ? visible.length - 1 : index - 1));
        } else if (event.key === "Enter" && visible[highlight]) {
          event.preventDefault();
          onPickModel(visible[highlight]);
        } else if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (query) setQuery("");
          else onClose();
        }
      }}
    >
      {/* 顶部固定搜索框 */}
      <div ref={searchWrapRef} className="shrink-0 border-b border-line/60 p-2">
        <SearchField
          size="md"
          value={query}
          aria-label={t("搜索模型")}
          placeholder={t("搜索模型…")}
          onChange={setQuery}
        />
      </div>

      {/* 中间滚动列表：默认最多展示 10 条，当前选中项始终在首行 */}
      <div
        ref={listRef}
        role="listbox"
        aria-label={t("选择模型")}
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1"
      >
        {visible.length === 0 ? (
          <div className="px-2.5 py-5 text-center text-12 text-fg-subtle">
            {t("暂无匹配型号")}
          </div>
        ) : (
          visible.map((item, index) => {
            const selected = item.key === activeKey;
            const activeRow = index === highlight;
            return (
              <div key={item.key}>
                {!trimmed && item.separatorBefore && index > 0 && (
                  <div className="my-1 border-t border-line/60" role="separator" />
                )}
                <button
                  type="button"
                  role="option"
                  aria-selected={selected}
                  className={cn(
                    "flex w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 py-1.5 text-left transition-colors outline-none",
                    activeRow ? "bg-fg/[0.08]" : "hover:bg-fg/[0.05]",
                    selected && "text-fg",
                  )}
                  onMouseEnter={() => setHighlight(index)}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => onPickModel(item)}
                >
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-12 font-medium text-fg">
                      {item.name}
                    </span>
                    {item.tag && (
                      <span className="block truncate text-10 text-fg-subtle">
                        {item.tag}
                      </span>
                    )}
                  </span>
                  {selected && (
                    <Check size={14} className="shrink-0 text-accent" aria-hidden="true" />
                  )}
                </button>
              </div>
            );
          })
        )}
        {overflowCount > 0 && (
          <p className="px-2.5 py-1.5 text-center text-10 text-fg-subtle">
            {t("仅显示前 {{shown}} / 共 {{total}} 个，请输入关键词筛选", {
              shown: visible.length,
              total: filtered.length,
            })}
          </p>
        )}
      </div>

      {/* 底部固定入口：不随列表滚动 */}
      <div className="shrink-0 border-t border-line/60 p-1">
        <button
          type="button"
          className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-12 font-medium text-fg-muted transition-colors hover:bg-fg/[0.06] hover:text-fg"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => setMode("all")}
        >
          <span>{t("全部模型与配置…")}</span>
          <ChevronRight size={14} className="shrink-0 text-fg-subtle" aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
