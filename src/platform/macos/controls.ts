import { presentationFailed, usesMacPresentation } from "./presentation";
import { Fragment, isValidElement, useEffect, useRef } from "react";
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

// Convert formatting only. A control, link or custom component needs the live WebKit form.
export function alertText(node: unknown): string | undefined {
  if (node == null || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) {
    const parts = node.map(alertText);
    if (parts.includes(undefined)) return;
    return parts.reduce<string>((s, part) => {
      if (!part) return s;
      return s + (s.endsWith("\n") && part.startsWith("\n") ? part.slice(1) : part);
    }, "");
  }
  if (!isValidElement<Record<string, unknown>>(node)) return;
  const { type, props } = node;
  if (Object.keys(props).some(key => /^on[A-Z]/.test(key)) || props.dangerouslySetInnerHTML) return;
  if (type === Fragment) return alertText(props.children);
  if (type === "br") return "\n";
  if (typeof type !== "string" || !/^(div|p|span|strong|em|b|i|small|code|ul|li|pre)$/.test(type)) return;
  const content = alertText(props.children);
  if (content === undefined) return;
  if (type === "p" || type === "pre") return "\n" + content + "\n";
  return (type === "li" ? "• " : "") + content + (/^(div|li)$/.test(type) ? "\n" : "");
}

export type SummaryRow = { label: string; value: string; path?: boolean };

interface Confirmation {
  summaryRows?: SummaryRow[];
  identity?: unknown;
  irreversible?: string;
  enabled: boolean;
  title: string;
  description: unknown;
  confirm: string;
  cancel: string;
  danger?: boolean;
  consequences?: string[];
  phrase?: string;
  phraseLabel?: string;
  pending?: boolean;
  error?: string;
  submit: (phrase?: string) => void;
  close: () => void;
}
/** A rejected or cancelled native alert must never confirm an action or open a second UI. */
export function useSimpleSheet(input: Confirmation) {
  const current = useRef(input);
  current.current = input;
  const text = input.enabled && usesMacPresentation() ? alertText(input.description) : undefined;
  const enabled = text !== undefined;
  useEffect(() => {
    if (!enabled || input.pending) return;
    const owner = new AbortController();
    const { signal } = owner;
    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      const { title, irreversible, confirm, cancel, consequences, danger, phrase, phraseLabel, error } = current.current;
      const summaryRows = phrase ? undefined : current.current.summaryRows;
      const detail = [summaryRows?.length ? undefined : text?.trim(), irreversible, consequences?.map(item => "• " + item).join("\n"), error]
        .filter(Boolean).join("\n\n");
      const reply = await request("alert", {
        title, description: detail, summaryRows, confirm, cancel, danger: Boolean(danger), phrase, phraseLabel,
      }, signal);
      if (signal.aborted || !current.current.enabled || current.current.pending || current.current.identity !== input.identity) return;
      if (phrase === current.current.phrase && (phrase ? reply === "ok:" + phrase : reply === "ok")) {
        current.current.submit(phrase);
      } else {
        if (reply !== "cancel") presentationFailed();
        current.current.close();
      }
    }).catch(() => {
      if (!signal.aborted) { presentationFailed(); current.current.close(); }
    });
    return () => owner.abort();
  }, [enabled, input.identity, input.pending, input.phrase, input.error]);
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
