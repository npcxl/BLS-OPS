import { nativeReady, onMac } from "@/platform/macos/bridge";
import { useSegmentMotion } from "@/platform/macos/appearance";
import { NativeSegments } from "@/platform/macos/segments";
import { Children, isValidElement, useRef } from "react";
import type { HTMLAttributes, InputHTMLAttributes, ReactElement, ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Minus, Search, X } from "@/components/icons";
import { cn } from "@/lib/cn";
import { CONTROL_HEIGHT, CONTROL_TEXT, controlBase } from "./input";

export interface MacWindowControlsProps extends HTMLAttributes<HTMLDivElement> {
  onClose?: () => void;
  onMinimize?: () => void;
  onMaximize?: () => void;
  labels?: {
    close?: string;
    minimize?: string;
    maximize?: string;
  };
}

export function MacWindowControls({
  onClose,
  onMinimize,
  onMaximize,
  labels = {},
  className,
  ...props
}: MacWindowControlsProps) {
  const { t } = useTranslation();
  const controls = [
    { label: labels.close ?? t("Close window"), icon: X, onClick: onClose, color: "bg-[#ff5f57]" },
    { label: labels.minimize ?? t("Minimize window"), icon: Minus, onClick: onMinimize, color: "bg-[#febc2e]" },
    { label: labels.maximize ?? t("Maximize window"), icon: null, onClick: onMaximize, color: "bg-[#28c840]" },
  ];

  return (
    <div className={cn("group/window-controls flex items-center gap-2", className)} {...props}>
      {controls.map(({ label, icon: Icon, onClick, color }) => (
        <button
          key={label}
          type="button"
          aria-label={label}
          className={cn(
            "flex size-3.5 items-center justify-center rounded-full shadow-[inset_0_0_0_0.5px_rgb(0_0_0/0.16)]",
            "transition-[filter,transform] duration-150 hover:brightness-95 active:scale-90",
            "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent",
            color,
          )}
          onClick={onClick}
        >
          {Icon && <Icon className="size-2.5 opacity-0 transition-opacity group-hover/window-controls:opacity-70" strokeWidth={2.5} />}
          {!Icon && <span className="size-1.5 rounded-[1px] border-[1.5px] border-black/45 opacity-0 transition-opacity group-hover/window-controls:opacity-70" />}
        </button>
      ))}
    </div>
  );
}

// `title` is widened from the DOM's `string` to any node, so the DOM
// attribute is dropped from the inherited props.
export interface MacTitlebarProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  title?: ReactNode;
  subtitle?: ReactNode;
  leading?: ReactNode;
  trailing?: ReactNode;
  controls?: boolean;
  onClose?: () => void;
  onMinimize?: () => void;
  onMaximize?: () => void;
}

export function MacTitlebar({
  title,
  subtitle,
  leading,
  trailing,
  controls = true,
  onClose,
  onMinimize,
  onMaximize,
  className,
  ...props
}: MacTitlebarProps) {
  return (
    <header
      className={cn(
        "flex min-h-11 shrink-0 items-center gap-3 bg-surface-2/65 px-3",
        "[--titlebar-height:44px]",
        className,
      )}
      {...props}
    >
      {controls && <MacWindowControls onClose={onClose} onMinimize={onMinimize} onMaximize={onMaximize} />}
      {leading}
      <div className="min-w-0 flex-1 text-center">
        {title && <div className="truncate text-12 font-semibold text-fg">{title}</div>}
        {subtitle && <div className="truncate text-10 text-fg-subtle">{subtitle}</div>}
      </div>
      <div className="flex min-w-0 items-center justify-end gap-1">{trailing}</div>
    </header>
  );
}

export interface MacToolbarProps extends HTMLAttributes<HTMLDivElement> {
  children: ReactNode;
  divided?: boolean;
}

export function MacToolbar({ children, divided: _divided = false, className, ...props }: MacToolbarProps) {
  return (
    <div
      className={cn(
        "flex min-h-10 items-center gap-1.5 bg-surface-1/65 px-3 py-1.5",
        className,
      )}
      {...props}
    >
      {children}
    </div>
  );
}

export interface MacSegmentedControlProps extends Omit<HTMLAttributes<HTMLDivElement>, "onChange"> {
  value: string;
  onChange: (value: string) => void;
  size?: "sm" | "md";
  fullWidth?: boolean;
  /** 全部禁用（例如提交中）。 */
  disabled?: boolean;
  /** "radio"（默认）使用 radiogroup/aria-checked；"button" 使用 group/aria-pressed 以兼容筛选按钮组。 */
  selectionRole?: "radio" | "button";
  options: Array<{
    value: string;
    label: ReactNode;
    /** 纯文本标签（用于 macOS 原生 AppKit NSSegmentedControl，label 为图标/徽章 JSX 时必填）。 */
    nativeLabel?: string;
    disabled?: boolean;
    /** 读屏器与自动化测试用的名字；不传则沿用可见文字。 */
    ariaLabel?: string;
    ariaDescription?: string;
    testId?: string;
    /** 悬停提示（图标型分段控件常用）。 */
    title?: string;
  }>;
}

function extractSegmentText(node: ReactNode): string {
  if (node == null || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) {
    return node.map(extractSegmentText).filter(Boolean).join(" ").replace(/\s+/g, " ").trim();
  }
  if (isValidElement(node)) {
    const props = node.props as { children?: ReactNode };
    if (props && "children" in props) return extractSegmentText(props.children);
  }
  return "";
}

type SegmentButtonProps = {
  children?: ReactNode;
  disabled?: boolean;
  onClick?: (event: React.MouseEvent<HTMLButtonElement>) => void;
  "aria-pressed"?: boolean | "true" | "false";
  "aria-selected"?: boolean | "true" | "false";
  "aria-checked"?: boolean | "true" | "false";
};

function isSelectedAttr(val: boolean | "true" | "false" | undefined) {
  return val === true || val === "true";
}

/** Share the segment track with filters that own their buttons, counters and events. */
export function MacSegmentGroup({ value, children, fullWidth = false }: {
  value: string;
  children: ReactNode;
  fullWidth?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useSegmentMotion(ref, value);
  if (!onMac()) return <>{children}</>;
  const fallback = (
    <div ref={ref} data-mac-segmented="sm"
      className={cn("mac-segments inline-flex max-w-full flex-wrap items-center", fullWidth && "w-full")}>
      {children}
    </div>
  );
  if (!nativeReady()) return fallback;
  const items = Children.toArray(children).filter(
    (child): child is ReactElement<SegmentButtonProps> => isValidElement(child),
  );
  const labels = items.map((child) => extractSegmentText(child.props.children));
  const selectedIndex = items.findIndex((child) =>
    isSelectedAttr(child.props["aria-pressed"]) ||
    isSelectedAttr(child.props["aria-selected"]) ||
    isSelectedAttr(child.props["aria-checked"]),
  );
  const canUseAppKit =
    items.length >= 2 &&
    items.length <= 6 &&
    selectedIndex >= 0 &&
    labels.every(Boolean);
  if (!canUseAppKit) return fallback;
  return (
    <NativeSegments
      labels={labels}
      selected={selectedIndex}
      small={!fullWidth}
      fullWidth={fullWidth}
      disabled={items.map((child) => Boolean(child.props.disabled))}
      reserveSpace
      onSelect={(index) => {
        const target = items[index];
        if (target && !target.props.disabled) {
          target.props.onClick?.({ preventDefault() {}, stopPropagation() {} } as React.MouseEvent<HTMLButtonElement>);
        }
      }}
    >
      {fallback}
    </NativeSegments>
  );
}

export function MacSegmentedControl({
  value,
  onChange,
  options,
  size = "md",
  fullWidth = false,
  disabled = false,
  selectionRole = "radio",
  className,
  ...props
}: MacSegmentedControlProps) {
  const ref = useRef<HTMLDivElement>(null);
  useSegmentMotion(ref, value);
  const isRadio = selectionRole === "radio";
  const selectedIndex = options.findIndex((o) => o.value === value);
  const nativeLabels = options.map((o) =>
    o.nativeLabel ?? (typeof o.label === "string" ? o.label : extractSegmentText(o.label)),
  );
  const canUseAppKit =
    nativeReady() &&
    selectedIndex >= 0 &&
    options.length >= 2 &&
    options.length <= 6 &&
    nativeLabels.every(Boolean);

  const fallback = (
    <div
      ref={ref}
      role={isRadio ? "radiogroup" : "group"}
      data-mac-segmented={size}
      className={cn(
        "mac-segments inline-flex shrink-0 items-center gap-[2px] rounded-full border border-fg/[0.06] bg-fg/[0.06] p-[2px]",
        size === "sm" ? "min-h-6" : "min-h-7",
        fullWidth && "flex w-full",
        className,
      )}
      {...props}
    >
      {options.map((option) => {
        const selected = option.value === value;
        const isDisabled = disabled || option.disabled;
        return (
          <button
            key={option.value}
            type="button"
            role={isRadio ? "radio" : undefined}
            aria-checked={isRadio ? selected : undefined}
            aria-pressed={!isRadio ? selected : undefined}
            aria-label={option.ariaLabel}
            aria-description={option.ariaDescription}
            data-testid={option.testId}
            title={option.title}
            disabled={isDisabled}
            className={cn(
              "inline-flex cursor-pointer items-center justify-center gap-1 whitespace-nowrap rounded-full font-medium transition-[background-color,box-shadow,color] duration-150 outline-none focus-visible:ring-2 focus-visible:ring-accent/50",
              "disabled:pointer-events-none disabled:opacity-45",
              size === "sm" ? "h-5 px-2 text-10 leading-none" : "h-6 px-2.5 text-11 leading-none",
              fullWidth && "flex-1",
              selected
                ? "bg-surface-1 text-fg shadow-[0_1px_2.5px_rgb(0_0_0/0.14),0_0_0_0.5px_rgb(0_0_0/0.04)]"
                : "text-fg-muted hover:text-fg",
            )}
            onClick={() => onChange(option.value)}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );

  if (!canUseAppKit) return fallback;

  return (
    <NativeSegments
      label={props["aria-label"]}
      labels={nativeLabels}
      selected={selectedIndex}
      small={size === "sm"}
      fullWidth={fullWidth}
      disabled={options.map((o) => Boolean(disabled || o.disabled))}
      reserveSpace
      onSelect={(index) => {
        const option = options[index];
        if (option && !disabled && !option.disabled) onChange(option.value);
      }}
    >
      {fallback}
    </NativeSegments>
  );
}

export interface MacSearchFieldProps extends InputHTMLAttributes<HTMLInputElement> {
  onClear?: () => void;
}

/**
 * 兼容出口：外观与 `SearchField` 完全一致（同一 `controlBase` + 同一档位），
 * 保留 `onChange` 事件式 API 供历史调用点使用。
 *
 * 新代码请用 `<SearchField value onChange />`：它的 `onChange` 直接给字符串，
 * 少一层 `event.target.value`，也不容易写错受控/非受控。
 */
export function MacSearchField({ onClear, className, ...props }: MacSearchFieldProps) {
  const { t } = useTranslation();
  return (
    <div className="relative flex min-w-0 items-center">
      <Search
        size={13}
        className="pointer-events-none absolute left-2 shrink-0 text-fg-subtle"
        aria-hidden="true"
      />
      <input
        type="search"
        className={cn(
          controlBase,
          CONTROL_HEIGHT.sm,
          CONTROL_TEXT.sm,
          "pl-7 pr-7",
          "[&::-webkit-search-cancel-button]:hidden",
          className,
        )}
        {...props}
      />
      {onClear && props.value && (
        <button
          type="button"
          aria-label={t("Clear search")}
          className="absolute right-1 flex cursor-pointer items-center rounded-full p-0.5 text-fg-subtle hover:bg-fg/8 hover:text-fg"
          onClick={onClear}
        >
          <X size={11} />
        </button>
      )}
    </div>
  );
}

export function MacSelectChevron() {
  return <ChevronDown className="pointer-events-none size-3.5 text-fg-subtle" aria-hidden="true" />;
}
