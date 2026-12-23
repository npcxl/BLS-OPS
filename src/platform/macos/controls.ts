import { useEffect, useRef, useState } from "react";
import type { SelectOption } from "@/components/ui/select";
import { macMenu, nativeReady, request } from "./bridge";
import { i18n } from "@/i18n";

export function materialDescription() {
  return i18n.language.startsWith("zh")
    ? "使用系统材质，遵循系统的“减少透明度”设置。"
    : "Use system materials and respect Reduce Transparency.";
}

// React elements never cross IPC. Use semantic symbols where available.
function optionSymbol(o: SelectOption) {
  if (o.tone === "danger" || o.tone === "warning") return "exclamationmark.triangle";
  if (!o.icon) return undefined;
  const symbols: Record<string,string> = { system:"desktopcomputer", dark:"moon", light:"sun.max",
    readonly:"lock", full:"exclamationmark.shield", ask:"shield", manage:"gearshape" };
  return symbols[o.value];
}
export function simpleMenu(
  button: HTMLElement | null,
  options: readonly SelectOption[],
  selected: string,
  choose: (index: number) => void,
  fallback: () => void,
) {
  if (!nativeReady() || !button || !options.length) return false;
  const rect = button.getBoundingClientRect();
  void macMenu(
    options.flatMap((o, index) => [
      ...(o.separatorBefore ? [{ separator: true }] : []),
      {
        label: o.label,
        subtitle: [o.description, o.hint].filter(Boolean).join(" · "),
        danger: o.tone === "danger",
        symbol: optionSymbol(o),
        disabled: o.disabled,
        checked: o.value === selected,
        onSelect: () => {
          if (button.isConnected) choose(index);
        },
      },
    ]),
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
  danger?: boolean;
  consequences?: string[];
  submit: () => void;
  close: () => void;
}
/**
 * macOS 原生确认 Sheet（NSAlert beginSheetModalForWindow）：
 * 统一接管普通确认与危险删除确认（支持原生红色破坏性按钮与安全默认焦点）。
 * 仅含复杂自定义表单 / 输入确认词的弹窗留在 DOM 中。
 */
export function useSimpleSheet(input: Confirmation) {
  const [fallback, setFallback] = useState(false);
  const current = useRef(input);
  current.current = input;
  const cycle = useRef<symbol | null>(null);
  const enabled = input.enabled && nativeReady() && typeof input.description === "string" && !fallback;
  useEffect(() => {
    if (!input.enabled) setFallback(false);
    if (!enabled || cycle.current) return;
    const { title, description, confirm, cancel, consequences, danger } = current.current;
    if (typeof description !== "string") return;
    const id = Symbol();
    cycle.current = id;
    const detail = consequences?.length
      ? `${description}\n\n${consequences.map((item) => `• ${item}`).join("\n")}`
      : description;
    // StrictMode can unmount the first effect before the request is dispatched.
    void Promise.resolve()
      .then(() => cycle.current === id
        ? request("alert", { title, description: detail, confirm, cancel, danger: Boolean(danger) })
        : "")
      .then((reply) => {
        if (cycle.current !== id || !current.current.enabled) return;
        if (reply === "ok") current.current.submit();
        else if (reply === "cancel") current.current.close();
        else setFallback(true);
      })
      .catch(() => {
        if (cycle.current === id) setFallback(true);
      });
    return () => {
      cycle.current = null;
    };
  }, [enabled, input.enabled]);
  return enabled;
}

type Choice = { label: string; danger?: boolean; checked?: boolean; subtitle?: string; symbol?: string; separatorBefore?: boolean;
  disabled?: boolean; select: () => void };
export function choiceMenu(button: HTMLElement | null, choices: Choice[], fallback: () => void) {
  if (!nativeReady() || !button || !choices.length) return false;
  const rect = button.getBoundingClientRect();
  void macMenu(choices.flatMap(({ select, separatorBefore, ...option }) => [
    ...(separatorBefore ? [{ separator: true }] : []),
    { ...option, onSelect: () => { if (button.isConnected) select(); } },
  ]), { x: rect.left, y: rect.bottom + 3 }).then(ok => {
    if (!ok && button.isConnected) fallback();
  });
  return true;
}

export function permissionMenu(button: HTMLElement | null, options: SelectOption[], value: string,
  select: (i: number) => void, fallback: () => void) {
  const symbols: Record<string, string> = { readonly: "lock", ask: "shield", full: "exclamationmark.shield", manage: "gearshape" };
  return choiceMenu(button, options.map((o, index) => ({
    label: o.label, subtitle: o.description, checked: value === o.value, symbol: symbols[o.value],
    separatorBefore: o.separatorBefore, disabled: o.disabled, select: () => select(index),
  })), fallback);
}
