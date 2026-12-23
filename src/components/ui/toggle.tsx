import { Toggle as KonstaToggle } from "konsta/react";
import { cn } from "@/lib/cn";
import { nativeReady } from "@/platform/macos/bridge";

const supportsNativeSwitch = () =>
  nativeReady() && typeof HTMLInputElement !== "undefined" && "switch" in HTMLInputElement.prototype;

/** Shared switch: real native WebKit/AppKit switch on macOS 14.4+, Konsta Toggle elsewhere. */
export function Toggle({ checked, onChange, label, disabled, className }: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
  className?: string;
}) {
  if (supportsNativeSwitch()) {
    return (
      <input
        type="checkbox"
        {...({ switch: "" } as Record<string, string>)}
        aria-label={label}
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.currentTarget.checked)}
        className={cn("m-0 shrink-0", className)}
      />
    );
  }
  return (
    <KonstaToggle
      {...{ ios: true }}
      role="switch"
      aria-label={label}
      aria-checked={checked}
      checked={checked}
      disabled={disabled}
      onChange={(event) => onChange(event.currentTarget.checked)}
      className={`konsta-toggle-sm shrink-0 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-accent ${disabled ? "pointer-events-none opacity-50" : ""} ${className ?? ""}`}
      colors={{ bgIos: "bg-surface-active", checkedBgIos: "bg-accent" }}
    />
  );
}
