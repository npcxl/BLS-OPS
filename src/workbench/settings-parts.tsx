/**
 * Shared building blocks of the settings page.
 *
 * 统一使用页面骨架的「设置分组」样式（`.page-form-*`）：分组标题、说明、
 * 分组列表与行高只有一处定义，新增设置项不再各写一套圆角/内边距。
 */
export { Toggle as Switch } from "@/components/ui/toggle";

export function Group({
  title,
  hint,
  action,
  children,
}: {
  title: string;
  hint?: React.ReactNode;
  action?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section className="page-form-group">
      <div className="page-form-heading">
        <span>{title}</span>
        {action}
      </div>
      {hint && <p className="page-form-help px-0.5">{hint}</p>}
      {children}
    </section>
  );
}

/** Grouped inset list — borderless soft tonal card matching Extreme Mode. */
export function ListGroup({ children }: { children: React.ReactNode }) {
  return (
    <div className="page-form-list">
      <div className="flex flex-col gap-0.5">{children}</div>
    </div>
  );
}

export function EmptyRow({ children }: { children: React.ReactNode }) {
  return <p className="page-form-row justify-center text-11 text-fg-subtle">{children}</p>;
}

/** A single `label / value` row. */
export function InfoRow({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="page-form-row">
      <span className="page-form-label shrink-0 text-fg-muted">{label}</span>
      <span className="min-w-0 flex-1 truncate text-right text-11 text-fg">{value}</span>
    </div>
  );
}
