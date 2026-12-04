import { Toggle as KonstaToggle } from "konsta/react";

/** Shared switch backed by Konsta UI's iOS Toggle. */
export function Toggle({ checked, onChange, label, disabled, className }: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
  className?: string;
}) {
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
