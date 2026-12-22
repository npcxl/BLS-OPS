import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { StatusBadge } from "@/components/ui/status";
import { AiBrand } from "./ai-brand";
import { formatModelName } from "./model-display";
import { Button } from "@/components/ui/button";
import { RefreshCw } from "@/components/icons";
import { freeSources, useFreeModels, type FreeSelection } from "@/stores/free-models";

export function FreeBadge() {
  const { t } = useTranslation();
  return (
    <StatusBadge tone="success" dot={false} className="shrink-0 whitespace-nowrap">
      {t("当前免费")}
    </StatusBadge>
  );
}

export function FreeCatalog({ onPick }: { onPick: (selection: FreeSelection) => void }) {
  const { t } = useTranslation();
  const { catalogs, refresh, refreshIfStale } = useFreeModels();
  useEffect(refreshIfStale, [refreshIfStale]);
  const count = freeSources.reduce((sum, s) => sum + catalogs[s.id].ids.length, 0);
  const busy = Object.values(catalogs).some((c) => c.status === "loading");
  const failed = freeSources.filter((s) => catalogs[s.id].status === "error");
  return (
    <div className="mb-2 min-w-0 text-11">
      <div className="flex items-center justify-between gap-2">
        <span className="text-12 font-medium text-fg">{t("免费模型发现")} · {count}</span>
        <Button variant="secondary" size="md"
          disabled={busy} onClick={() => void refresh()}>
          <RefreshCw size={12} className={busy ? "motion-safe:animate-spin" : ""} />
          {busy ? t("正在核价…") : t("刷新免费模型")}
        </Button>
      </div>
      <p className="mt-1 text-fg-subtle">
        {t("启动时查询公开价格。使用需对应密钥，可能限流，工具支持和数据保留规则由服务商决定。")}
      </p>
      {failed.length > 0 && <p role="status" className="mt-1 text-warning">
        {t("未能核实 {{sources}} 的价格，已隐藏免费标签", { sources: failed.map((s) => s.name).join("、") })}
      </p>}
      {!busy && !failed.length && count === 0 && <p role="status" className="py-5 text-center text-fg-muted">{t("暂无已核实的免费型号")}</p>}
      {freeSources.map((source) => {
        const { ids, checkedAt, status } = catalogs[source.id];
        if (status !== "ready" || !ids.length) return null;
        return (
          <details key={source.id} open className="mt-3 rounded-xl border border-line/70 bg-surface-1 p-2">
            <summary className="flex cursor-pointer items-center gap-2.5 rounded-lg px-2 py-2 text-12 font-medium text-fg hover:bg-fg/5">
              <AiBrand baseUrl={source.baseUrl} size={32} />
              {source.name} · {ids.length}
              {checkedAt && <span className="ml-2 text-10 text-fg-subtle">
                {t("核价时间 {{time}}", { time: new Date(checkedAt).toLocaleTimeString() })}
              </span>}
            </summary>
            <div className="grid min-w-0 gap-1 [grid-template-columns:repeat(auto-fit,minmax(min(100%,275px),1fr))]">
              {ids.map((model) => (
                <Button key={model} title={model} onClick={() => onPick({ source, model })}
                  className="min-h-[46px] min-w-0 justify-start gap-2.5 px-2 py-2 text-left text-fg hover:bg-fg/5">
                  <AiBrand model={model} baseUrl={source.baseUrl} size={26} />
                  <span className="min-w-0 flex-1 truncate">{formatModelName(model)}</span>
                  <FreeBadge />
                </Button>
              ))}
            </div>
          </details>
        );
      })}
    </div>
  );
}
