import { create } from "zustand";
import { opsApi } from "@/api/ops-api";

export const freeSources = [
  { id: "openrouter", name: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1" },
  { id: "opencode", name: "OpenCode", baseUrl: "https://opencode.ai/inference/openai/v1" },
] as const;
export type FreeSource = typeof freeSources[number];
export type FreeSelection = { source: FreeSource; model: string };

export function freeSourceFor(baseUrl?: string) {
  // A matching model name on another gateway says nothing about its price.
  const url = baseUrl?.trim().replace(/\/+$/, "");
  return freeSources.find((s) => s.baseUrl === url);
}

interface Catalog {
  ids: string[];
  status: "idle" | "loading" | "ready" | "error" | "expired";
  checkedAt?: number;
}
type SourceId = FreeSource["id"];
interface State {
  catalogs: Record<SourceId, Catalog>;
  refresh: () => Promise<void>;
  refreshIfStale: () => void;
}

const lifetime = 30 * 60_000;
const initial: Catalog = { status: "idle", ids: [] };
let pending: Promise<void> | undefined;
let expireTimer: ReturnType<typeof setTimeout> | undefined;

export const useFreeModels = create<State>((set, get) => ({
  catalogs: { openrouter: initial, opencode: initial },
  refreshIfStale: () => {
    if (Object.values(get().catalogs).some((c) =>
      c.status === "expired" || (c.checkedAt && Date.now() - c.checkedAt >= (c.status === "error" ? 60_000 : lifetime)),
    )) void get().refresh();
  },
  refresh: () => {
    if (pending) return pending;
    clearTimeout(expireTimer);
    const loading: Catalog = { status: "loading", ids: [] };
    set({ catalogs: { openrouter: loading, opencode: loading } });
    const start = Date.now();
    pending = Promise.all(freeSources.map(async ({ id }) => {
      let result: Catalog;
      try {
        const ids = await opsApi.aiFreeModels(id);
        result = { ids: [...new Set(ids)], status: "ready", checkedAt: Date.now() };
      } catch {
        result = { ids: [], status: "error", checkedAt: Date.now() };
      }
      set((state) => ({ catalogs: { ...state.catalogs, [id]: result } }));
    })).then(() => {
      // No persisted price claims. Remove the badges even if the app stays
      // open overnight. The next menu opening rechecks the public sources.
      expireTimer = setTimeout(() => {
        const expired: Catalog = { status: "expired", ids: [] };
        set({ catalogs: { openrouter: expired, opencode: expired } });
      }, Math.max(0, lifetime - (Date.now() - start)));
    }).finally(() => { pending = undefined; });
    return pending;
  },
}));

const empty: string[] = [];
export function useFreeIds(baseUrl?: string) {
  const source = freeSourceFor(baseUrl);
  return useFreeModels((state) => source ? state.catalogs[source.id].ids : empty);
}
