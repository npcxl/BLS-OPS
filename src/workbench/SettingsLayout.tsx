import { useLayoutEffect, useRef, type HTMLAttributes, type ReactNode } from "react";
import type { IconComponent } from "@/components/icons";
import { cn } from "@/lib/cn";
import { PageHeader, PageScroll, PageSurface } from "./page-layout";
import "./settings-page.css";

export interface SettingsNavItem<T extends string> {
  id: T;
  title: string;
  icon: IconComponent;
  divider?: boolean;
  badge?: ReactNode;
}

export function SettingsSidebar({ heading, className, children, ...props }: HTMLAttributes<HTMLElement> & { heading: string }) {
  return (
    <aside className={cn("settings-navigation", className)} {...props}>
      <h1 className="settings-navigation-heading">{heading}</h1>
      {children}
    </aside>
  );
}

export function SettingsLayout<T extends string>({
  heading,
  items,
  category,
  onCategoryChange,
  headerActions,
  headerDescription,
  fullWidth = false,
  detailClassName,
  children,
}: {
  heading: string;
  items: readonly SettingsNavItem<T>[];
  category: T;
  onCategoryChange: (category: T) => void;
  headerActions?: ReactNode;
  headerDescription?: string;
  fullWidth?: boolean;
  detailClassName?: string;
  children: ReactNode;
}) {
  const viewport = useRef<HTMLDivElement>(null);
  const title = items.find((item) => item.id === category)?.title ?? heading;

  useLayoutEffect(() => {
    if (viewport.current) viewport.current.scrollTop = 0;
  }, [category]);

  return (
    <PageSurface className="settings-page" data-selectable>
      <div className="settings-layout">
        <SettingsSidebar heading={heading}>
          <nav aria-label={heading}>
            {items.map(({ id, title, icon: Icon, divider, badge }) => (
              <button
                key={id}
                type="button"
                aria-current={category === id ? "page" : undefined}
                className={divider ? "settings-nav-item settings-nav-divider" : "settings-nav-item"}
                onClick={() => onCategoryChange(id)}
              >
                <Icon size={17} strokeWidth={1.65} aria-hidden="true" />
                <span>{title}</span>
                {badge}
              </button>
            ))}
          </nav>
        </SettingsSidebar>
        <section className={cn("settings-detail", detailClassName)} aria-label={title}>
          {!fullWidth && (
            <PageHeader
              title={title}
              description={headerDescription}
              actions={headerActions}
              className={headerActions ? "flex-wrap gap-x-2 gap-y-1" : undefined}
            />
          )}
          <PageScroll width={fullWidth ? "full" : "reading"} viewportRef={viewport}>
            {children}
          </PageScroll>
        </section>
      </div>
    </PageSurface>
  );
}
