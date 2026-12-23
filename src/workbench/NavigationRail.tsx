import { Tooltip } from "@/components/ui/tooltip";
import { onMac } from "@/platform/macos/bridge";
import type { MouseEventHandler, PointerEventHandler, ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useIsDarkTheme } from "@/hooks/use-theme";
import { useWorkbenchStore } from "@/stores/workbench-store";
import type { NavModule } from "@/workbench/types";
import { cn } from "@/lib/cn";
import { isMacOS } from "@/lib/platform";
import { hasContextSidebar } from "./module-server-sidebar";
import { BrandLogoMark } from "./brand-logo";
import {
  ChevronRight,
  PanelLeftOpen,
  Database,
  FileDescriptionIcon,
  GearIcon,
  RocketIcon,
  SparklesIcon,
  Stack3Icon,
  TerminalIcon,
  UnorderedListIcon,
  WorldIcon,
  type IconComponent,
} from "@/components/icons";

/**
 * Primary Navigation Rail — the far-left icon strip.
 * Icons only, with labels on hover and a neutral highlight for the active item.
 */

export interface NavigationRailItem<T extends string> {
  id: T;
  label: string;
  icon: IconComponent;
  divider?: boolean;
}

type NavItem = NavigationRailItem<NavModule>;

/**
 * 暂时不上的模块：**只隐藏入口**，不动类型、store 与视图。
 *
 * 「部署」和「任务」后期再上；恢复时把 id 从这张表里删掉即可，
 * 不需要改任何别的地方（后端命令与页面都还在）。
 */
const HIDDEN_MODULES: ReadonlySet<NavModule> = new Set<NavModule>(["deploy", "tasks"]);

/** 导出给测试用：确保被隐藏的模块不会悄悄回到导航里。 */
export const NAV_ITEMS: NavItem[] = (
  [
    { id: "ssh", label: "Module: Terminal", icon: TerminalIcon },
    { id: "services", label: "Module: Services", icon: WorldIcon },
    { id: "logs", label: "Module: Logs", icon: FileDescriptionIcon },
    { id: "database", label: "Module: Database", icon: Database },
    { id: "projects", label: "Module: Projects", icon: Stack3Icon },
    { id: "deploy", label: "Module: Deploy", icon: RocketIcon },
    { id: "tasks", label: "Module: Tasks", icon: UnorderedListIcon },
    { id: "ai", label: "Module: AI", icon: SparklesIcon, divider: true },
    { id: "settings", label: "Module: Settings", icon: GearIcon },
  ] satisfies NavItem[]
).filter((item) => !HIDDEN_MODULES.has(item.id));

function RailButton({
  item,
  active,
  onClick,
  onMouseDown,
  onPointerEnter,
  onPointerLeave,
  hideTooltip,
  expanded,
}: {
  item: Pick<NavigationRailItem<string>, "icon" | "label"> & { id?: string };
  active: boolean;
  onClick: () => void;
  onMouseDown?: MouseEventHandler<HTMLButtonElement>;
  onPointerEnter?: PointerEventHandler<HTMLButtonElement>;
  onPointerLeave?: PointerEventHandler<HTMLButtonElement>;
  hideTooltip?: boolean;
  expanded?: boolean;
}) {
  const { t } = useTranslation();
  const Icon = item.icon;
  const label = t(item.label);
  const mac = onMac();
  const button = (
    <button
      type="button"
      onClick={onClick}
      onMouseDown={onMouseDown}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
      data-mac-item={mac ? item.id ?? (expanded ? "collapse" : "expand") : undefined}
      aria-label={label}
      aria-current={active ? "page" : undefined}
      aria-expanded={expanded}
      className={cn(
        "group relative flex h-10 w-10 items-center justify-center rounded-card outline-none transition-colors focus-visible:outline-2 focus-visible:outline-accent",
        // 悬停轻填充、激活对齐标签与下拉控件的 9% 阶梯，层级清晰。
        active
          ? "bg-fg/[0.09] text-fg"
          : "text-fg-subtle hover:bg-fg/[0.055] hover:text-fg",
      )}
    >
      <Icon size={19} className="transition-transform duration-200 group-hover:scale-110" color="currentColor" />
      {!mac && !hideTooltip && <span aria-hidden="true" className="ops-tooltip pointer-events-none absolute left-[calc(100%+6px)] z-50 whitespace-nowrap rounded-control border border-hairline-strong bg-overlay px-2.5 py-1 text-11 text-fg opacity-0 transition-opacity duration-100 group-hover:opacity-100 group-focus-visible:opacity-100">
        {label}
      </span>}
    </button>
  );
  return mac && !hideTooltip ? <Tooltip side="right" label={label}>{button}</Tooltip> : button;
}

export function PrimaryNavigationRail<T extends string>({
  items,
  activeId,
  label,
  onSelect,
  onItemMouseDown,
  onItemPointerEnter,
  onItemPointerLeave,
  hideTooltipFor,
  footer,
  bottomAction,
}: {
  items: readonly NavigationRailItem<T>[];
  activeId: T | null;
  label: string;
  onSelect: (id: T) => void;
  onItemMouseDown?: MouseEventHandler<HTMLButtonElement>;
  onItemPointerEnter?: (id: T) => void;
  onItemPointerLeave?: (id: T) => void;
  hideTooltipFor?: T | null;
  footer?: ReactNode;
  bottomAction?: {
    label: string;
    icon: IconComponent;
    expanded: boolean;
    onClick: () => void;
  };
}) {
  return (
    <nav data-mac-rail={onMac() ? "" : undefined}
      className="relative z-30 flex w-[52px] shrink-0 flex-col items-center gap-1 py-2"
      aria-label={label}
    >
      {items.map((item) =>
        item.divider ? (
          <div key={item.id} className="my-1.5 h-1" />
        ) : (
          <RailButton
            key={item.id}
            item={item}
            active={activeId === item.id}
            onClick={() => onSelect(item.id)}
            onMouseDown={onItemMouseDown}
            onPointerEnter={() => onItemPointerEnter?.(item.id)}
            onPointerLeave={() => onItemPointerLeave?.(item.id)}
            hideTooltip={hideTooltipFor === item.id}
          />
        ),
      )}
      {footer && (
        <div
          data-testid="mac-rail-logo"
          className="mt-auto grid h-10 w-10 shrink-0 place-items-center"
          title="Ops Workbench"
        >
          {footer}
        </div>
      )}
      {bottomAction && (
        <div className={cn("shrink-0", !footer && "mt-auto")}>
          <RailButton
            item={bottomAction}
            active={false}
            expanded={bottomAction.expanded}
            onClick={bottomAction.onClick}
            onMouseDown={onItemMouseDown}
          />
        </div>
      )}
    </nav>
  );
}

export function NavigationRail() {
  const activeModule = useWorkbenchStore((s) => s.activeModule);
  const openModuleTab = useWorkbenchStore((s) => s.openModuleTab);
  const isDark = useIsDarkTheme();
  const mac = isMacOS();
  const collapsed = useWorkbenchStore((s) => mac && s.sidebarCollapsed);

  return (
    <PrimaryNavigationRail
      items={NAV_ITEMS}
      activeId={activeModule}
      label="Navigation"
      onSelect={openModuleTab}
      bottomAction={mac && hasContextSidebar(activeModule) ? {
        label: collapsed ? "Expand sidebar" : "Collapse sidebar",
        icon: collapsed ? ChevronRight : PanelLeftOpen,
        expanded: !collapsed,
        onClick: () => useWorkbenchStore.getState().setSidebarCollapsed(!collapsed),
      } : undefined}
      footer={mac ? <BrandLogoMark animated={false} color="" isDark={isDark} /> : undefined}
    />
  );
}
