import { create } from "zustand";
import { opsApi, type AiProviderView } from "@/api/ops-api";

// 与配置变更版本分开。刷新目录只更新能力，不使同一连接正在使用的菜单缓存失效。
export const useCatalogRevision = create<number>(() => 0);
export type ModelCatalog = { ids: string[]; fetchedAt: number };
const cache = new Map<string, ModelCatalog>();
const pending = new Map<string, Promise<string[]>>();

export function providerCatalog(view: AiProviderView): ModelCatalog | undefined {
  if (view.model_ids?.length) return { ids: view.model_ids, fetchedAt: view.catalog_fetched_at ?? 0 };
}

export function catalogKey(id: string, baseUrl: string, version: number) {
  return JSON.stringify([id, baseUrl, version]);
}

function latest(key: string, stored?: ModelCatalog) {
  const recent = cache.get(key);
  return recent && (!stored || recent.fetchedAt >= stored.fetchedAt) ? recent : stored;
}

// Expiration controls network refresh only. Never replace a known catalog with presets.
export function cachedModels(key: string, stored?: ModelCatalog) {
  return latest(key, stored)?.ids;
}

export function freshModels(key: string, stored?: ModelCatalog) {
  const at = latest(key, stored)?.fetchedAt;
  return !!at && Date.now() - at < 300_000;
}

export function queryingModels(key: string) {
  return pending.has(key);
}

export function savedModels(key: string, id: string) {
  const request = pending.get(key);
  if (request) return request;
  const next = opsApi.aiProviderModels({ id }).then((ids) => {
    if (ids.length) {
      if (cache.size >= 32 && !cache.has(key)) {
        const oldest = cache.keys().next().value;
        if (oldest !== undefined) cache.delete(oldest);
      }
      const before = cache.get(key)?.ids;
      const same = before?.length === ids.length && ids.every((item, index) => item === before[index]);
      cache.set(key, { ids: same ? before : ids, fetchedAt: Date.now() });
      useCatalogRevision.setState((revision) => revision + 1);
    }
    return ids;
  }).finally(() => pending.delete(key));
  pending.set(key, next);
  return next;
}
