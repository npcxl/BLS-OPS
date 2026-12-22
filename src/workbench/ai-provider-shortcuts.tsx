import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { SearchField } from "@/components/ui/input";
import type { AiProviderView } from "@/api/ops-api";
import { matchesProvider, setupFor, type ProviderSetup } from "./ai-provider-presets";
import { remainingPresets } from "./ai-model-categories";
import { AiBrand } from "./ai-brand";
import { formatModelName } from "./model-display";

/** A preset is a local suggestion, never a stored connection. */
export function ProviderShortcuts({ saved, onSetup }: {
  saved: AiProviderView[];
  onSetup: (item: ProviderSetup) => void;
}) {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const presets = remainingPresets(saved.map((p) => p.base_url));
  const visible = presets.filter((p) => matchesProvider(t(p.name), p.base_url, search));
  return (
    <section className="min-w-0" aria-label={t("快速接入")}>
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <span className="text-11 text-fg-muted">{t("选择服务商，只需填写 API Key")}</span>
        <SearchField value={search} onChange={setSearch} containerClassName="ml-auto min-w-0 w-[226px] max-w-full"
          size="lg" placeholder={t("搜索服务商或型号")} aria-label={t("搜索服务商或型号")} />
      </div>
      {[true, false].map((domestic) => {
        const items = visible.filter((p) => !!p.domestic === domestic);
        if (!items.length) return null;
        return (
          <div key={String(domestic)} className="mb-5">
            <h3 className="mb-2 text-11 font-medium text-fg-muted">{domestic ? t("国内服务商") : t("其他服务商")}</h3>
            <div className="grid gap-2.5 [grid-template-columns:repeat(auto-fill,minmax(min(100%,216px),1fr))]">
              {items.map((p) => {
                const setup = setupFor(p, t(p.name));
                if (!setup) return null;
                return (
                  <Button key={p.id} data-testid={"quick-provider-" + p.id} variant="ghost"
                    className="h-auto min-h-[76px] min-w-0 justify-start gap-3 rounded-xl border border-line/70 bg-surface-1 px-3 py-3 text-left hover:border-ai/40 hover:bg-ai/5"
                    title={setup.source.name + " · " + setup.model} onClick={() => onSetup(setup)}>
                    <AiBrand providerId={p.id} size={40} />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-12 font-medium text-fg">{setup.source.name}</span>
                      <span className="mt-1 block truncate text-10 font-normal text-fg-subtle">{formatModelName(setup.model)}</span>
                    </span>
                    <ChevronRight size={14} className="shrink-0 text-fg-subtle" />
                  </Button>
                );
              })}
            </div>
          </div>
        );
      })}
      {!visible.length && <p className="py-5 text-center text-12 text-fg-subtle">{search ? t("暂无匹配型号") : t("预设服务商均已接入")}</p>}
    </section>
  );
}
