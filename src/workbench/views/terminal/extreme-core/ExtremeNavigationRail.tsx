import type { MouseEventHandler } from "react";
import { useTranslation } from "react-i18next";
import { BrandAiStudioIcon, GearIcon, House, Plug, ShieldCheck } from "@/components/icons";
import { useIsDarkTheme } from "@/hooks/use-theme";
import { isMacOS } from "@/lib/platform";
import { useExtremeStore } from "@/stores/extreme-store";
import {
  BrandLogoMark,
  useExtremeColorCycle,
  usePrefersReducedMotion,
} from "@/workbench/brand-logo";
import { PrimaryNavigationRail, type NavigationRailItem } from "@/workbench/NavigationRail";

export type ExtremeManagementPage = "settings" | "permissions" | "mcp" | "memory";
export type ExtremeNavigationPage = "home" | ExtremeManagementPage;

const ITEMS: readonly NavigationRailItem<ExtremeNavigationPage>[] = [
  { id: "home", label: "Home", icon: House },
  { id: "memory", label: "记忆", icon: BrandAiStudioIcon },
  { id: "settings", label: "设置", icon: GearIcon },
  { id: "permissions", label: "权限", icon: ShieldCheck },
  { id: "mcp", label: "MCP", icon: Plug },
];

export function ExtremeNavigationRail({
  activePage,
  onOpenPage,
  onItemMouseDown,
}: {
  activePage: ExtremeNavigationPage;
  onOpenPage: (page: ExtremeNavigationPage) => void;
  onItemMouseDown: MouseEventHandler<HTMLButtonElement>;
}) {
  const { t } = useTranslation();
  const mac = isMacOS();
  const isDark = useIsDarkTheme();
  const prefersReducedMotion = usePrefersReducedMotion();
  const extremeActive = useExtremeStore((s) => s.active);
  const extremeColorCycle = useExtremeColorCycle(
    mac && extremeActive && !prefersReducedMotion,
    isDark,
  );

  return (
    <PrimaryNavigationRail
      items={ITEMS}
      activeId={activePage}
      label={t("管理")}
      onSelect={onOpenPage}
      onItemMouseDown={onItemMouseDown}
      footer={
        mac ? (
          <BrandLogoMark
            animated={extremeActive && !prefersReducedMotion}
            color={extremeColorCycle.logoColor}
            isDark={isDark}
          />
        ) : undefined
      }
    />
  );
}
