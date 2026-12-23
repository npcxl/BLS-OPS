import { useEffect, useRef, useState } from "react";
import type { SelectOption } from "@/components/ui/select";
import { macMenu, nativeReady } from "./bridge";
import { i18n } from "@/i18n";

export function materialDescription() {
  return i18n.language.startsWith("zh")
    ? "使用系统材质，遵循系统的“减少透明度”设置。"
    : "Use system materials and respect Reduce Transparency.";
}

// Rich descriptions, model/brand icons, and permission warnings stay in the existing picker.
export function simpleMenu(
  button: HTMLElement | null,
  options: readonly SelectOption[],
  selected: string,
  choose: (index: number) => void,
  fallback: () => void,
) {
  if (
    !nativeReady() ||
    !button ||
    !options.length ||
    options.some(
      (o) => o.icon || o.description || o.hint || o.separatorBefore || (o.tone && o.tone !== "default"),
    )
  )
    return false;
  const rect = button.getBoundingClientRect();
  void macMenu(
    options.map((o, index) => ({
      label: o.label,
      disabled: o.disabled,
      checked: o.value === selected,
      onSelect: () => {
        if (button.isConnected) choose(index);
      },
    })),
    { x: rect.left, y: rect.bottom + 3 },
  ).then((ok) => {
    if (!ok && button.isConnected) fallback();
  });
  return true;
}

interface Confirmation {
  enabled: boolean;
  title: string;
  description: unknown;
  confirm: string;
  cancel: string;
  submit: () => void;
  close: () => void;
}
// Use a sheet only for simple non-destructive confirmations. Any extra requirements
// (validation, consequences, nested controls, errors) use the existing guarded modal.
export function useSimpleSheet(input: Confirmation) {
  const [fallback, setFallback] = useState(false);
  const current = useRef(input);
  current.current = input;
  const { title, description, confirm, cancel } = input;
  const enabled = input.enabled && nativeReady() && typeof description === "string" && !fallback;
  useEffect(() => {
    if (!input.enabled) setFallback(false);
    if (!enabled || typeof description !== "string") return;
    let alive = true;
    void import("@tauri-apps/plugin-dialog")
      .then(async (dialog) => {
        if (!alive) return;
        const yes = await dialog.confirm(description, { title, okLabel: confirm, cancelLabel: cancel });
        if (!alive || !current.current.enabled) return;
        if (yes) current.current.submit();
        else current.current.close();
      })
      .catch(() => {
        if (alive) setFallback(true);
      });
    return () => {
      alive = false;
    };
  }, [enabled, input.enabled, title, description, confirm, cancel]);
  return enabled;
}
