import { useEffect, useRef, useState } from "react";
import { native, nativeReady, onMac, request } from "./bridge";

type Input = { title: string; hint: string; confirm: string; cancel: string };
type DateInput = Input & { value: number; locale: string; clear?: string; shortcuts: string[] };
type CalendarDateInput = Input & { value: number; locale: string; clear?: string; min?: number };

export function dateInputError(locale: string, future = false) {
  const zh = locale.startsWith("zh");
  const title = future
    ? (zh ? "请选择将来的执行时间" : "Choose a future execution time")
    : (zh ? "日期选择器暂时不可用，请重试" : "The date picker is unavailable. Please try again.");
  void native("toast", { title });
}

// Don't apply a late sheet response to a different form or a closed editor.
export function useDateInput() {
  const pending = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  return (button: HTMLButtonElement, input: DateInput, apply: (value: number) => void, fallback: () => void) => {
    if (!nativeReady()) return onMac() ? dateInputError(input.locale) : fallback();
    if (pending.current) return;
    pending.current = true;
    void request("dateInput", input).then(reply => {
      pending.current = false;
      if (!mounted.current || !button.isConnected || button.disabled || reply === "cancel") return;
      const value = Number(reply.slice(3));
      if (!/^ok:\d+$/.test(reply) || !Number.isFinite(new Date(value).getTime()) ||
          (!value && !input.clear)) return dateInputError(input.locale);
      if (value !== 0 && value <= Date.now()) return dateInputError(input.locale, true);
      apply(value);
    });
  };
}

/** Calendar date-only native NSDatePicker sheet (allows past or future dates). */
export function useCalendarDateInput() {
  const pending = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  return (button: HTMLButtonElement, input: CalendarDateInput, apply: (value: number) => void, fallback?: () => void) => {
    if (!nativeReady()) return onMac() ? dateInputError(input.locale) : fallback?.();
    if (pending.current) return;
    pending.current = true;
    void request("dateInput", { ...input, dateOnly: true, shortcuts: [] }).then(reply => {
      pending.current = false;
      if (!mounted.current || !button.isConnected || button.disabled || reply === "cancel") return;
      const value = Number(reply.slice(3));
      if (!/^ok:\d+$/.test(reply) || !Number.isFinite(new Date(value).getTime()) ||
          (!value && !input.clear) || (value !== 0 && input.min != null && value < input.min)) {
        if (!onMac() && fallback) fallback();
        else dateInputError(input.locale);
        return;
      }
      apply(value);
    });
  };
}

export function useNameInput(identity: object | null, input: Input & { value: string },
  accept: (text: string) => Promise<boolean>, cancel: () => void) {
  const [fallback, setFallback] = useState(false);
  const current = useRef({ input, accept, cancel });
  current.current = { input, accept, cancel };
  const enabled = !!identity && nativeReady() && !fallback;
  useEffect(() => {
    if (!identity) setFallback(false);
    if (!enabled) return;
    let alive = true;
    void Promise.resolve().then(async () => {
      if (!alive) return;
      const reply = await request("nameInput", current.current.input);
      if (!alive) return;
      if (reply === "cancel") return current.current.cancel();
      // Invalid names and SFTP failures retain the editable form and its error details.
      if (reply.startsWith("ok:") && await current.current.accept(reply.slice(3))) return;
      if (alive) setFallback(true);
    });
    return () => { alive = false; };
  }, [enabled, identity]);
  return enabled;
}
