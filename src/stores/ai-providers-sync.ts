import { useSyncExternalStore } from "react";

/**
 * AI 模型提供方变更版本号（轻量跨页面同步信号）。
 *
 * 设置页（超能模式设置 / 普通模式设置 / 备份导入）增删改、启停或切换默认模型后
 * 递增版本号，所有消费 `aiProviderList()` 的视图（超能对话底栏模型菜单、设置页
 * 对话默认项等）无需退出重进即可实时重新拉取。
 */
let version = 0;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getVersion(): number {
  return version;
}

export function notifyAiProvidersChanged(): void {
  version += 1;
  for (const listener of listeners) listener();
}

export function useAiProvidersVersion(): number {
  return useSyncExternalStore(subscribe, getVersion, getVersion);
}
