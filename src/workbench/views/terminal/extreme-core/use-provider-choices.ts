import { useEffect, useMemo, useState } from "react";
import { opsApi, type AiProviderView } from "@/api/ops-api";
import { useAiProvidersVersion } from "@/stores/ai-providers-sync";
import { catalogKey, freshModels, providerCatalog, savedModels, useCatalogRevision } from "@/stores/ai-model-catalog";
import { effectiveProvider, normalizeEfforts, type ProviderChoice } from "./model-choice";

function choice(item: AiProviderView): ProviderChoice {
  return {
    id: item.id,
    name: item.name,
    baseUrl: item.base_url,
    model: item.model,
    configuredModel: item.model,
    isDefault: item.is_default,
    updatedAt: item.updated_at,
    catalog: providerCatalog(item),
    contextWindow: item.context_window ?? 0,
    budgets: item.context_budgets ?? [],
    efforts: normalizeEfforts(item.reasoning_efforts),
    capabilityKnown: item.capability_known ?? true,
    supportsReasoning: item.supports_reasoning ?? undefined,
    supportsImage: item.supports_image ?? null,
    supportsVideo: item.supports_video ?? null,
    canDiscover: item.has_api_key,
  };
}

/** 设置页只读本地配置。对话激活时只为选中的连接补充目录，沿用菜单的缓存及在途请求。 */
export function useProviderChoices(active = true, providerId?: string | null, model?: string) {
  const version = useAiProvidersVersion();
  const revision = useCatalogRevision();
  const [providers, setProviders] = useState<ProviderChoice[]>([]);
  const [variant, setVariant] = useState<ProviderChoice>();
  useEffect(() => {
    if (!active) return;
    let live = true;
    void opsApi.aiProviderList().then((items) => {
      if (live && Array.isArray(items)) setProviders(items.filter((p) => p.enabled).map(choice));
    }).catch(() => {});
    return () => { live = false; };
  }, [active, version, revision]);

  const base = providers.find((p) => p.id === providerId);
  const selected = base && model && base.model !== model ? model : undefined;
  const current = effectiveProvider(providers, providerId ?? null);
  const lookupId = current?.id;
  const lookupUrl = current?.baseUrl;
  const updatedAt = current?.updatedAt;
  const stored = current?.catalog;
  const discover = providerId !== undefined && current?.canDiscover;
  useEffect(() => {
    if (!active || !discover || !lookupId || !lookupUrl) return;
    const key = catalogKey(lookupId, lookupUrl, updatedAt ?? version);
    if (freshModels(key, stored)) return;
    const timer = setTimeout(() => {
      if (!freshModels(key, stored)) void savedModels(key, lookupId).catch(() => {});
    }, 1200);
    return () => clearTimeout(timer);
  }, [active, discover, lookupId, lookupUrl, updatedAt, stored, version, selected]);
  useEffect(() => {
    if (!active || !base || !selected) return;
    let live = true;
    void opsApi.aiProviderGet(base.id, selected).then((item) => {
      if (live && item?.enabled) setVariant(choice(item));
    }).catch(() => {});
    return () => { live = false; };
  }, [active, base, selected]);

  return useMemo(() => {
    if (!base || !selected) return providers;
    // The selected ID is immediately usable. Until Rust resolves capabilities,
    // keep the controls conservative rather than using the previous limits.
    const resolved = variant?.id === base.id && variant.model === selected &&
      variant.updatedAt === base.updatedAt ? variant : undefined;
    return providers.map((p) => p !== base ? p : {
      ...p, model: selected,
      contextWindow: resolved?.contextWindow ?? 0,
      budgets: resolved?.budgets ?? [],
      efforts: resolved?.efforts ?? [],
      capabilityKnown: resolved?.capabilityKnown ?? false,
      supportsReasoning: resolved?.supportsReasoning,
    });
  }, [base, providers, selected, variant]);
}
