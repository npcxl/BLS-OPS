import { cn } from "@/lib/cn";
import { Tooltip } from "@/components/ui/tooltip";

/** Small square icon button used in the terminal toolbar. */
export function ToolbarIcon({
  label,
  icon: Icon,
  active,
  activeTone = "accent",
  disabled,
  onClick,
}: {
  label: string;
  icon: React.ElementType;
  active?: boolean;
  activeTone?: "accent" | "neutral";
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <Tooltip label={label}>
      <button
        type="button"
        aria-label={label}
        aria-pressed={active}
        data-tauri-drag-region="false"
        disabled={disabled}
        onClick={onClick}
        className={cn(
          "flex h-7 w-7 cursor-pointer items-center justify-center rounded-[8px] text-fg-muted transition-colors duration-150 ease-out hover:bg-fg/8 hover:text-fg",
          active && (activeTone === "neutral" ? "bg-fg/10 text-fg" : "bg-fg/10 text-accent"),
          disabled && "pointer-events-none opacity-40",
        )}
      >
        <Icon size={15} strokeWidth={1.7} aria-hidden="true" />
      </button>
    </Tooltip>
  );
}
