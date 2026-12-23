import { useEffect, useRef, useState } from "react";
import type { SelectOption } from "@/components/ui/select";
import { macMenu, nativeReady, request } from "./bridge";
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
  const activeTokenRef = useRef(0);
  const { title, description, confirm, cancel, danger, consequences } = input;
  const enabled = input.enabled && nativeReady() && typeof description === "string" && !fallback;
  useEffect(() => {
    if (!input.enabled) {
      activeTokenRef.current += 1;
      setFallback(false);
      return;
    }
    if (!enabled || typeof description !== "string") return;
    const runId = ++activeTokenRef.current;
    const detail = consequences?.length
      ? `${description}\n\n${consequences.map((item) => `• ${item}`).join("\n")}`
      : description;
    void request("alert", {
      title,
      description: detail,
      confirm,
      cancel,
      danger: Boolean(danger),
    })
      .then((reply) => {
        if (runId !== activeTokenRef.current || !current.current.enabled) return;
        if (reply === "ok") {
          current.current.submit();
        } else if (reply === "cancel") {
          current.current.close();
        } else {
          setFallback(true);
        }
      })
      .catch(() => {
        if (runId === activeTokenRef.current) setFallback(true);
      });
    // 仅在弹窗打开周期触发一次，避免父组件重渲染导致叠弹多个原生确认框。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, input.enabled]);
  return enabled;
}
