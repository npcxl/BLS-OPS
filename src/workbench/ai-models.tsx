import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronLeft, ChevronRight, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { ComboInput } from "@/components/ui/combo-input";
import { SearchField } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { opsApi, toErrorMessage } from "@/api/ops-api";
import { freeSources, freeSourceFor, useFreeIds, useFreeModels } from "@/stores/free-models";
import { FreeBadge } from "./free-model-catalog";
import { useAiProvidersVersion } from "@/stores/ai-providers-sync";
import {
  cachedModels, catalogKey, freshModels, queryingModels, savedModels, useCatalogRevision, type ModelCatalog,
} from "@/stores/ai-model-catalog";
import type { ProviderChoice } from "./views/terminal/extreme-core/model-choice";

import { AiBrand } from "./ai-brand";
import { formatModelName } from "./model-display";
import { ModelCategories, remainingPresets, type ModelCategory } from "./ai-model-categories";
import { matchesProvider, presetFor, setupFor, type ProviderSetup } from "./ai-provider-presets";

type Source = {
  updatedAt?: number;
  catalog?: ModelCatalog;
  id?: string | null;
  baseUrl: string;
  apiKey?: string;
  allowInsecureHttp?: boolean;
  saved?: string;
};

const refreshDelay = 1_200;
type ProviderSelection = { id: string; trigger?: "hover" | "select" };

function pinFirst<T>(items: readonly T[], match: (item: T) => boolean): T[] {
  const index = items.findIndex(match);
  if (index <= 0) return [...items];
  return [items[index], ...items.slice(0, index), ...items.slice(index + 1)];
}

function useModelList(
  { id, baseUrl, apiKey, allowInsecureHttp, saved, updatedAt, catalog }: Source, selection?: ProviderSelection,
) {
  const { t } = useTranslation();
  const version = useAiProvidersVersion();
  const savedConnection = apiKey === undefined || (!apiKey.trim() && updatedAt !== undefined);
  const key = id && savedConnection ? catalogKey(id, baseUrl, updatedAt ?? version) : "";
  const stored = useCatalogRevision(() => key ? cachedModels(key, catalog) : undefined);
  const [remote, setRemote] = useState<string[]>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const serial = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    setRemote(undefined);
    setLoading(false);
    setError("");
    return () => { serial.current++; };
  }, [key, id, baseUrl, apiKey, allowInsecureHttp]);

  const refresh = useCallback(async () => {
    clearTimeout(timer.current);
    const token = ++serial.current;
    setLoading(true);
    setError("");
    try {
      const ids = key && id ? await savedModels(key, id) : await opsApi.aiProviderModels({
        id, baseUrl: baseUrl.trim(), apiKey: apiKey?.trim() || undefined, allowInsecureHttp,
      });
      if (token !== serial.current) return;
      if (!ids.length) throw new Error("empty");
      if (!key) setRemote(ids);
    } catch (cause) {
      if (token !== serial.current) return;
      const code = toErrorMessage(cause);
      setError(code === "auth" ? t("密钥无效或没有查询权限")
        : code.includes("API Key") ? t("请为当前地址填写 API Key")
        : t("未获取到列表，可使用已有选项或手填模型 ID"));
    } finally {
      if (token === serial.current) setLoading(false);
    }
  }, [key, id, baseUrl, apiKey, allowInsecureHttp, t]);

  // 预览立即切换。仅在用户停留或选中已接入的服务商后查询，重复操作重新计时。
  useEffect(() => {
    if (!selection?.trigger || selection.id !== id || !key || !baseUrl.trim()) return;
    if (queryingModels(key)) {
      void refresh();
      return;
    }
    if (freshModels(key, catalog)) return;
    timer.current = setTimeout(() => {
      if (!freshModels(key, catalog)) void refresh();
    }, refreshDelay);
    return () => clearTimeout(timer.current);
  }, [selection, key, id, baseUrl, refresh, catalog]);

  const fetched = key ? stored : remote;
  const freeIds = useFreeIds(baseUrl);
  const models = fetched ?? [...new Set([saved, ...freeIds, ...(presetFor(baseUrl)?.models ?? [])].filter((v): v is string => !!v))];
  const disabled = loading || !baseUrl.trim() || !(id || apiKey?.trim());
  const form = apiKey !== undefined;
  const hint = disabled && !loading
    ? t("填写密钥后可获取服务商的模型列表")
    : t("获取模型列表");
  const refreshButton = (
    <Tooltip label={hint}>
      <span className="inline-flex shrink-0">
        <Button variant={form ? "secondary" : "ghost"} size={form ? "lg" : "xs"}
          disabled={disabled} aria-label={t("获取模型列表")} aria-busy={loading}
          onClick={() => void refresh()} className={form ? "px-3" : "px-1.5"}>
          <RefreshCw size={13} className={loading ? "motion-safe:animate-spin" : ""} />
          {loading ? t("获取中…") : t("获取列表")}
        </Button>
      </span>
    </Tooltip>
  );
  const message = error && fetched ? t("刷新失败，已保留上次获取的 {{n}} 个模型", { n: fetched.length })
    : error || (fetched ? t("接口返回 {{n}} 个模型，部分型号可能不支持对话", { n: fetched.length }) : "");
  return { models, refreshButton, message, fetched, freeIds, error };
}

export function ModelField(props: Source & {
  value: string;
  onChange: (id: string) => void;
}) {
  const { t } = useTranslation();
  const { models: rawModels, refreshButton, message, freeIds, error } = useModelList(props);
  const models = pinFirst(rawModels, (name) => name === (props.value || props.saved));
  const deepSeek = presetFor(props.baseUrl)?.id === "deepseek";
  const form = props.apiKey !== undefined;
  return (
    <div className="min-w-0 space-y-1">
      <div className="flex min-w-0 items-center gap-2">
        <ComboInput
          testId="provider-model"
          leading={props.value && <AiBrand baseUrl={props.baseUrl} model={props.value} size={20} />}
          className="min-w-0 flex-1"
          inputClassName={form ? "h-[34px] pl-2.5 pr-7 font-sans text-13" : "h-[30px] font-sans"}
          ariaLabel={t("选择具体模型")}
          placeholder={t("搜索或输入模型 ID")}
          emptyText={t("可直接使用输入的模型 ID")}
          value={props.value}
          onChange={props.onChange}
          options={models.map((model) => ({
            value: model,
            label: formatModelName(model),
            title: model,
            icon: <AiBrand model={model} baseUrl={props.baseUrl} size={22} />,
            hint: freeIds.includes(model) ? <FreeBadge />
              : deepSeek && model === "deepseek-v4-flash" ? t("旧别名") : undefined,
          }))}
        />
        {refreshButton}
      </div>
      {message && <p role="status" className={error ? "text-11 text-warning" : "text-11 text-fg-subtle"}>{message}</p>}
    </div>
  );
}

/** Connections are real saved IDs, presets are templates, and the free
 * catalog can only use IDs verified on the exact endpoint. */
type MenuConnection = Pick<ProviderChoice, "id" | "model" | "name" | "configuredModel" | "baseUrl" | "catalog"> & {
  updatedAt?: number;
  setup?: ProviderSetup["source"];
  available?: string[];
};

export function ChatModelMenu({ providers: saved, active, onPick, onSetup }: {
  providers: ProviderChoice[];
  active?: ProviderChoice;
  onSetup?: (item: ProviderSetup) => void;
  onPick: (providerId: string, model: string) => void;
}) {
  const { t } = useTranslation();
  const { catalogs, refreshIfStale, refresh } = useFreeModels();
  useEffect(refreshIfStale, [refreshIfStale]);
  const [category, setCategory] = useState<ModelCategory>(saved.length ? "saved" : "preset");
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<ProviderSelection>();
  const id = selection?.id;
  const listRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const hover = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const cancelHover = () => clearTimeout(hover.current);
  useEffect(() => cancelHover, []);

  const presets = remainingPresets(saved.map((p) => p.baseUrl));
  const rows: MenuConnection[] = [];
  if (category === "saved") {
    rows.push(...pinFirst(saved, (p) => p.id === active?.id));
  } else if (category === "preset" && onSetup) {
    for (const preset of presets) {
      const setup = setupFor(preset, t(preset.name));
      if (setup) rows.push({ id: "catalog:" + preset.id, name: setup.source.name,
        model: setup.model, baseUrl: preset.base_url, setup: setup.source });
    }
  } else if (category === "free") {
    for (const source of freeSources) {
      const available = catalogs[source.id].ids;
      if (!available.length) continue;
      const matches = saved.filter((p) => freeSourceFor(p.baseUrl) === source);
      if (matches.length) {
        for (const p of matches) rows.push({ ...p, available });
      } else if (onSetup) {
        rows.push({ id: "catalog:" + source.id, name: source.name, model: available[0],
          baseUrl: source.baseUrl, setup: source, available });
      }
    }
    if (active?.id) {
      const pinned = pinFirst(rows, (p) => p.id === active.id);
      rows.splice(0, rows.length, ...pinned);
    }
  }
  const version = useAiProvidersVersion();
  const providers = query.trim() ? rows.filter((p) => {
    const ids = p.available ?? cachedModels(catalogKey(p.id, p.baseUrl ?? "", p.updatedAt ?? version), p.catalog);
    return matchesProvider(p.name, p.baseUrl, query, ids) ||
      (!ids && p.model.toLowerCase().includes(query.trim().toLowerCase()));
  }) : rows;
  const provider = providers.find((p) => p.id === id) ??
    providers.find((p) => p.id === active?.id) ?? providers[0];
  const loading = Object.values(catalogs).some((c) => c.status === "loading");
  const failed = Object.values(catalogs).some((c) => c.status === "error");
  const open = (next: string, action: "hover" | "select" | "keyboard" = "select") => {
    cancelHover();
    setSelection({ id: next, trigger: action === "hover" ? "hover" : "select" });
    if (action === "keyboard") requestAnimationFrame(() => {
      const panel = panelRef.current;
      (panel?.querySelector<HTMLElement>('[aria-selected="true"]') ?? panel?.querySelector<HTMLElement>('[role="option"]'))?.focus();
    });
  };
  const back = () => {
    cancelHover();
    setSelection(undefined);
    requestAnimationFrame(() => listRef.current?.querySelector<HTMLElement>('[aria-expanded="true"]')?.focus());
  };
  const group = (p?: MenuConnection) => !p ? "" : category === "preset"
    ? presetFor(p.baseUrl)?.domestic ? t("国内服务商") : t("其他服务商") : "";
  const empty = query ? t("暂无匹配型号") : category === "saved" ? t("还没有模型")
    : category === "preset" ? t("预设服务商均已接入") : loading ? t("正在核价…") : t("暂无已核实的免费型号");

  return (
    <div className="@container flex h-[480px] min-w-0 flex-col overflow-hidden rounded-2xl border border-line/60 bg-[var(--pb-menu)] text-13 leading-5 text-fg shadow-[0_12px_44px_-10px_rgb(0_0_0/0.24)]"
      style={{ maxHeight: "inherit" }} data-model-picker
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        const inPanel = panelRef.current?.contains(event.target as Node);
        if ((id || inPanel) && (event.key === "Escape" || (event.key === "ArrowLeft" && !(event.target instanceof HTMLInputElement)))) {
          event.preventDefault();
          event.stopPropagation();
          back();
        }
      }}>
      <div className="shrink-0 p-2.5">
        <ModelCategories value={category} saved={saved.length} presets={presets.length}
          onChange={(next) => {
            cancelHover();
            setCategory(next);
            setQuery("");
            setSelection(undefined);
          }} />
      </div>
      <div className="flex min-h-0 flex-1 border-t border-line/60">
        <div className={(id && provider ? "hidden " : "flex ") + "min-h-0 w-full flex-col bg-fg/[.018] @[440px]:flex @[440px]:w-[37%] @[440px]:border-r @[440px]:border-line/60"}
          role="group" aria-label={t("选择服务商")}>
          <div className="p-2.5">
            <SearchField size="lg" value={query} aria-label={t("搜索服务商")}
              placeholder={t("搜索服务商")} onChange={(next) => {
                cancelHover();
                setSelection(undefined);
                setQuery(next);
                if (listRef.current) listRef.current.scrollTop = 0;
              }}
              onKeyDown={(event) => {
                if (event.key !== "ArrowDown" || !providers.length) return;
                event.preventDefault();
                listRef.current?.querySelector<HTMLButtonElement>("[data-provider]")?.focus();
              }} />
          </div>
          <div key={category} ref={listRef} className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-2 pb-2">
            {!providers.length && <p role="status" className="px-2 py-5 text-center text-12 text-fg-muted">{empty}</p>}
            {providers.map((p, index) => (
              <Fragment key={p.id}>
                {group(p) !== group(providers[index - 1]) && (
                  <div className="px-2.5 pb-1 pt-2 text-11 font-medium text-fg-subtle">{group(p)}</div>
                )}
                <button type="button" data-provider={p.id} title={p.name + " · " + p.model}
                  aria-expanded={p.id === provider?.id} aria-haspopup="listbox"
                  className="mb-0.5 flex min-h-[46px] w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left hover:bg-fg/5 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ai aria-expanded:bg-ai/10"
                  onPointerEnter={(event) => {
                    if (event.pointerType !== "mouse" || !panelRef.current?.offsetWidth) return;
                    cancelHover();
                    hover.current = setTimeout(() => open(p.id, "hover"), 100);
                  }}
                  onPointerLeave={() => {
                    cancelHover();
                    setSelection((current) => current?.trigger === "hover" && current.id === p.id
                      ? { id: current.id } : current);
                  }}
                  onClick={(event) => open(p.id, event.detail === 0 ? "keyboard" : "select")}
                  onKeyDown={(event) => {
                    if (event.key === "ArrowRight") {
                      event.preventDefault();
                      open(p.id, "keyboard");
                    }
                    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                      event.preventDefault();
                      const next = (index + (event.key === "ArrowDown" ? 1 : -1) + providers.length) % providers.length;
                      listRef.current?.querySelectorAll<HTMLButtonElement>("[data-provider]")[next]?.focus();
                      if (panelRef.current?.offsetWidth) open(providers[next].id);
                    }
                  }}>
                  <AiBrand baseUrl={p.baseUrl} size={29} />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-13 font-medium">{p.name}</span>
                    {p.available ? (
                      <span className="block truncate text-11 text-success">{t("{{count}} 个免费型号", { count: p.available.length })}</span>
                    ) : !p.setup && <span className="block truncate text-11 text-fg-subtle">{formatModelName(p.model)}</span>}
                  </span>
                  {active?.id === p.id && <Check size={14} className="shrink-0 text-ai" />}
                  <ChevronRight size={13} className="shrink-0 text-fg-subtle" />
                </button>
              </Fragment>
            ))}
          </div>
        </div>
        {provider ? (
          <div key={category + provider.id} ref={panelRef}
            className={(id ? "flex " : "hidden ") + "min-h-0 min-w-0 flex-1 flex-col px-3 py-2.5 @[440px]:flex motion-safe:[animation:prompt-bar-pop_130ms_ease-out_both]"}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || !["ArrowDown", "ArrowUp"].includes(event.key)) return;
              const options = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="option"]'));
              if (!options.length) return;
              event.preventDefault();
              const i = options.indexOf(event.target as HTMLButtonElement);
              options[event.key === "ArrowDown" ? (i + 1) % options.length : i <= 0 ? options.length - 1 : i - 1]?.focus();
            }}>
            <ChatModels
              provider={provider} active={active} back={back}
              selection={category === "saved" ? selection : undefined}
              onSelect={(model) => {
                if (provider.available && !provider.available.includes(model)) return;
                if (provider.setup) onSetup?.({ source: provider.setup, model });
                else onPick(provider.id, model);
              }}
            />
          </div>
        ) : (
          <div className="hidden flex-1 items-center justify-center text-fg-subtle @[440px]:flex">
            {category === "saved" && !saved.length &&
              <Button variant="secondary" onClick={() => { setCategory("preset"); setQuery(""); }}>{t("浏览预设")}</Button>}
          </div>
        )}
      </div>
      {category === "free" && (
        <div className="flex shrink-0 items-center justify-between gap-2 border-t border-line/60 px-3 py-2">
          <span className="min-w-0 truncate text-11 text-fg-subtle">{failed ? t("部分价格未核实") : t("免费型号可能限流，请确认服务商的数据使用规则。")}</span>
          <Button size="sm" disabled={loading} onClick={() => void refresh()}>
            <RefreshCw size={13} className={loading ? "motion-safe:animate-spin" : ""} />
            {loading ? t("正在核价…") : t("刷新免费模型")}
          </Button>
        </div>
      )}
    </div>
  );
}

function ChatModels({ provider, active, onSelect, back, selection }: {
  selection?: ProviderSelection;
  back: () => void;
  provider: MenuConnection;
  active?: ProviderChoice;
  onSelect: (model: string) => void;
}) {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const saved = provider.configuredModel ?? provider.model;
  const { models, refreshButton, message, fetched, freeIds } = useModelList({
    id: provider.setup ? undefined : provider.id, baseUrl: provider.baseUrl ?? "", saved,
    updatedAt: provider.updatedAt, catalog: provider.catalog,
  }, selection);
  const deepSeek = presetFor(provider.baseUrl ?? "")?.id === "deepseek";
  const query = search.trim();
  const choices = provider.available ?? fetched ?? [...new Set([provider.model, ...models])].filter(
    (name) => !freeIds.includes(name) || name === saved || name === provider.model,
  );
  const catalogOnly = !!provider.setup || !!provider.available;
  const selectedModel = active?.id === provider.id
    ? active.model
    : !provider.setup ? provider.model : undefined;
  const matches = pinFirst(
    choices.filter((name) => name.toLowerCase().includes(query.toLowerCase())),
    (name) => name === selectedModel,
  );
  return (
    <>
      <div className="mb-2.5 flex shrink-0 items-center gap-2">
        <Button className="w-7 p-0 @[440px]:hidden" aria-label={t("返回服务商")} onClick={back}><ChevronLeft size={15} /></Button>
        <AiBrand baseUrl={provider.baseUrl} size={32} />
        <span className="min-w-0 flex-1 truncate text-14 font-semibold">{provider.name}</span>
        {provider.setup ? (
          <Button size="sm" variant="secondary" className="bg-ai/10 text-ai"
            title={provider.model} onClick={() => onSelect(provider.model)}>{t("配置 API Key")}</Button>
        ) : provider.available ? <span className="text-11 text-fg-muted">{t("已接入")}</span> : refreshButton}
      </div>
      <SearchField size="lg" containerClassName="mb-2 shrink-0" aria-label={t("搜索模型")}
        placeholder={catalogOnly ? t("搜索模型") : t("搜索或输入模型 ID")} value={search} onChange={setSearch}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing && query) {
            event.preventDefault();
            if (matches.length === 1 || matches.includes(query)) onSelect(matches.includes(query) ? query : matches[0]);
            else if (!catalogOnly && !matches.length) onSelect(query);
          }
        }} />
      {!catalogOnly && message && <p role="status" className="mb-1 px-1 text-11 text-fg-subtle">{message}</p>}
      <div role="listbox" aria-label={t("选择具体模型")} className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        {matches.map((name) => {
          const selected = active?.id === provider.id && active.model === name;
          return (
            <button key={name} type="button" role="option" aria-selected={selected} title={name}
              onClick={() => onSelect(name)}
              className="mb-0.5 flex min-h-[44px] w-full items-center gap-2.5 rounded-[10px] px-2 py-2 text-left text-13 hover:bg-fg/5 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ai/50 aria-selected:bg-accent/10 aria-selected:text-accent">
              <AiBrand model={name} baseUrl={provider.baseUrl} size={25} />
              <span className="min-w-0 flex-1 truncate">{formatModelName(name)}</span>
              {freeIds.includes(name) ? <FreeBadge /> : <span className="shrink-0 text-10 text-fg-subtle">
                {deepSeek && name === "deepseek-v4-flash" ? t("旧别名")
                  : name === saved ? (provider.setup ? t("推荐") : t("配置默认"))
                  : provider.setup || fetched ? "" : name === provider.model ? t("当前") : t("预设")}
              </span>}
              {selected && <Check size={13} />}
            </button>
          );
        })}
        {catalogOnly && !matches.length && <p className="p-2 text-11 text-fg-muted">{t("暂无匹配型号")}</p>}
        {!catalogOnly && query && !matches.length && (
          <button type="button" className="w-full truncate rounded-md px-2 py-2 text-left text-accent hover:bg-surface-hover"
            onClick={() => onSelect(query)}>{t("使用模型 ID {{id}}", { id: query })}</button>
        )}
      </div>
    </>
  );
}
