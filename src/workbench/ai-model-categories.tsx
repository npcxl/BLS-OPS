import { useTranslation } from "react-i18next";
import { HugeiconsIcon } from "@hugeicons/react";
import { GiftIcon, GridViewIcon, PlugSocketIcon } from "@hugeicons/core-free-icons";
import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { useFreeModels } from "@/stores/free-models";
import { MODEL_PRESETS, presetFor } from "./ai-provider-presets";

export type ModelCategory = "saved" | "preset" | "free";

export function remainingPresets(urls: (string | undefined)[]) {
  const existing = new Set(urls.map((url) => presetFor(url)?.id));
  // Sources that publish only ephemeral free offers belong in Free.
  return MODEL_PRESETS.filter((p) => p.models.length > 0 && !existing.has(p.id));
}

export function ModelCategories({ value, onChange, saved, presets }: {
  value: ModelCategory; onChange: (category: ModelCategory) => void; saved: number; presets: number;
}) {
  const { t } = useTranslation();
  const free = useFreeModels((s) => s.catalogs.openrouter.ids.length + s.catalogs.opencode.ids.length);
  const groups = [
    { id: "saved", label: t("已接入"), count: saved, icon: PlugSocketIcon },
    { id: "preset", label: t("预设"), count: presets, icon: GridViewIcon },
    { id: "free", label: t("当前免费"), count: free, icon: GiftIcon },
  ] as const;
  return (
    <MacSegmentedControl value={value} aria-label={t("模型分类")}
      fullWidth
      onChange={(next) => onChange(next as ModelCategory)}
      className="@container flex w-full gap-1 p-1 [&>button]:min-w-0 [&>button]:flex-1 [&>button]:px-1"
      options={groups.map((g) => ({
        value: g.id, ariaLabel: g.label, nativeLabel: `${g.label} ${g.count}`,
        label: (
          <span className="flex h-9 items-center justify-center gap-1.5 whitespace-nowrap text-13">
            <HugeiconsIcon icon={g.icon} size={16} strokeWidth={1.8}
              className={"hidden shrink-0 @[350px]:block " + (g.id === "free" ? "text-success" : value === g.id ? "text-ai" : "")} />
            <span className="truncate">{g.label}</span>
            <span className="hidden rounded-md bg-fg/[.06] px-1.5 text-11 font-medium tabular-nums leading-5 text-fg-muted @[394px]:block">{g.count}</span>
          </span>
        ),
      }))}
    />
  );
}
