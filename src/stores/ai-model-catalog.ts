import { create } from "zustand";
import { opsApi } from "@/api/ops-api";

// 与配置变更版本分开。刷新目录只更新能力，不使同一连接正在使用的菜单缓存失效。
export const useCatalogRevision = create<number>(() => 0);
const cache = new Map<string, { ids: string[]; expires: number }>();
const pending = new Map<string, Promise<string[]>>();

export function catalogKey(id: string, baseUrl: string, version: number) {
  return JSON.stringify([id, baseUrl, version]);
}

export function cachedModels(key: string) {
  const cached = cache.get(key);
  return cached && cached.expires > Date.now() ? cached.ids : undefined;
}

export function queryingModels(key: string) {
  return pending.has(key);
}

export function savedModels(key: string, id: string) {
  const request = pending.get(key);
  if (request) return request;
  const next = opsApi.aiProviderModels({ id }).then((ids) => {
    if (ids.length) {
      if (cache.size >= 32) cache.clear();
      cache.set(key, { ids, expires: Date.now() + 300_000 });
      useCatalogRevision.setState((revision) => revision + 1);
    }
    return ids;
  }).finally(() => pending.delete(key));
  pending.set(key, next);
  return next;
}
