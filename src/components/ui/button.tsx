import type { ButtonHTMLAttributes } from "react";
import { cn } from "@/lib/cn";

/**
 * Ops Workbench Button — spec §24.
 * Sizes: XS 24 / SM 28 / MD 30 / LG 34. Default MD.
 * Default variant is ghost (dense desktop tooling, not filled buttons everywhere).
 */

type Variant = "primary" | "secondary" | "ghost" | "outline" | "danger" | "contrast";
type Size = "xs" | "sm" | "md" | "lg";

const variantClasses: Record<Variant, string> = {
  contrast: "bg-fg text-surface-1 border-0 hover:bg-fg/90 active:bg-fg/82",
  primary: "bg-accent !text-surface-1 border-0 hover:bg-accent/90 active:bg-accent/82",
  secondary: "bg-fg/[0.06] text-fg border-0 hover:bg-fg/[0.11] active:bg-fg/[0.15]",
  ghost: "border-0 bg-transparent text-fg-muted hover:bg-fg/[0.08] hover:text-fg active:bg-fg/[0.12]",
  outline: "bg-fg/[0.04] text-fg border-0 hover:bg-fg/[0.09] active:bg-fg/[0.13]",
  danger: "bg-danger !text-white border-0 hover:bg-danger/90 active:bg-danger/82",
};

const sizeClasses: Record<Size, string> = {
  xs: "h-6 px-2 gap-1 text-11",
  sm: "h-7 px-2.5 gap-1.5 text-12",
  md: "h-[30px] px-3 gap-1.5 text-13",
  lg: "h-[34px] px-4 gap-2 text-13",
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

export function Button({ variant = "ghost", size = "md", className, type = "button", ...props }: ButtonProps) {
  return (
    <button
      type={type}
      className={cn(
        "inline-flex shrink-0 cursor-pointer items-center justify-center rounded-[8px] font-medium select-none",
        "transition-colors duration-150 ease-out",
        "disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-45",
        variantClasses[variant],
        sizeClasses[size],
        className,
      )}
      {...props}
    />
  );
}
