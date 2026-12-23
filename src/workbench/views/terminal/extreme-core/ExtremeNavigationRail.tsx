import type { MouseEventHandler } from "react";
import { useTranslation } from "react-i18next";
import { BrandAiStudioIcon, GearIcon, House, Lock, Plug, type IconProps } from "@/components/icons";
import { useIsDarkTheme } from "@/hooks/use-theme";
import { isMacOS } from "@/lib/platform";
import { useExtremeStore } from "@/stores/extreme-store";
import {
  BrandLogoMark,
  useExtremeColorCycle,
  usePrefersReducedMotion,
} from "@/workbench/brand-logo";
import { PrimaryNavigationRail, type NavigationRailItem } from "@/workbench/NavigationRail";

export type ExtremeManagementPage = "settings" | "permissions" | "mcp" | "memory" | "automations" | "security";
export type ExtremeNavigationPage = "home" | Exclude<ExtremeManagementPage, "automations" | "security">;

function SidebarIcon({ expand, size, className, color }: IconProps & { expand: boolean }) {
  return (
    <svg
      width={size}
      height={size}
      className={className}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <rect x="2" y="3.5" width="20" height="17" rx="3" />
      {!expand && <path d="M8 4v16" />}
      <path
        d={expand ? "M10.5 8l4 4-4 4" : "M17 8l-4 4 4 4"}
        className={expand
          ? "motion-safe:transition-transform motion-safe:duration-150 motion-safe:group-hover:translate-x-px"
          : "motion-safe:transition-transform motion-safe:duration-150 motion-safe:group-hover:-translate-x-px"}
      />
    </svg>
  );
}

const ExpandSidebar = (props: IconProps) => <SidebarIcon {...props} expand />;
const CollapseSidebar = (props: IconProps) => <SidebarIcon {...props} expand={false} />;

const ITEMS: readonly NavigationRailItem<ExtremeNavigationPage>[] = [
  { id: "home", label: "Home", icon: House },
  { id: "memory", label: "记忆", icon: BrandAiStudioIcon },
  { id: "settings", label: "设置", icon: GearIcon },
  { id: "permissions", label: "权限", icon: Lock },
  { id: "mcp", label: "MCP", icon: Plug },
];

export function ExtremeNavigationRail({
  activePage,
  onOpenPage,
  onItemMouseDown,
  onHomeEnter,
  onHomeLeave,
  homePreview,
  showSidebarToggle = activePage === "home",
}: {
  activePage: ExtremeNavigationPage;
  onOpenPage: (page: ExtremeNavigationPage) => void;
  onItemMouseDown: MouseEventHandler<HTMLButtonElement>;
  onHomeEnter?: () => void;
  onHomeLeave?: () => void;
  homePreview?: boolean;
  showSidebarToggle?: boolean;
}) {
  const { t } = useTranslation();
  const mac = isMacOS();
  const isDark = useIsDarkTheme();
  const prefersReducedMotion = usePrefersReducedMotion();
  const extremeActive = useExtremeStore((s) => s.active);
  const collapsed = useExtremeStore((s) => s.railCollapsed);
  const hidden = !showSidebarToggle || collapsed;
  const setRailCollapsed = useExtremeStore((s) => s.setRailCollapsed);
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
      onItemPointerEnter={(id) => { if (id === "home") onHomeEnter?.(); }}
      onItemPointerLeave={(id) => { if (id === "home") onHomeLeave?.(); }}
      hideTooltipFor={homePreview ? "home" : null}
      bottomAction={mac || showSidebarToggle ? {
        label: hidden ? "展开会话列表" : "收起侧栏",
        icon: hidden ? ExpandSidebar : CollapseSidebar,
        expanded: !hidden,
        onClick: () => {
          if (!showSidebarToggle) onOpenPage("home");
          setRailCollapsed(!hidden);
        },
      } : undefined}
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
