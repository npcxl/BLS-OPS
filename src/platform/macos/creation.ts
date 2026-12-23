import { useEffect, useRef, useState } from "react";
import { i18n } from "@/i18n";
import { request } from "./bridge";
import { usesMacPresentation, presentationFailed } from "./presentation";

type FormField = {
  key: string;
  label: string;
  value: string;
  type?: "choice" | "time" | "check" | "secret" | "memo";
  options?: string[][];
  required?: boolean;
  testRequired?: boolean;
  placeholder?: string;
};
type Action = "test" | "primary";
type Form = {
  title: string; fields: FormField[]; hint?: string;
  primary: string; test?: string; detail?: string; explicit?: boolean;
  waiting?: boolean;
  primaryOpensDetails?: boolean;
  apply: (values: Record<string,string>) => void;
  run: (action: Action) => Promise<unknown>;
  cancel: () => void;
};

// Commit the native draft first. Tests, saves and validation then use the
// original controller from the subsequent render, not its pre-edit closure.
export function useCreationSheet(enabled: boolean, form: Form) {
  const latest = useRef(form);
  latest.current = form;
  const [phase, setPhase] = useState<"open" | Action | "detail" | "closed">("open");
  const active = enabled && usesMacPresentation() && phase !== "detail";
  const waiting = !!form.waiting;
  useEffect(() => {
    if (!active || phase === "closed" || (phase === "open" && waiting)) return;
    const owner = new AbortController();
    const { signal } = owner;
    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      if (phase === "primary" || phase === "test") {
        await latest.current.run(phase);
        if (!signal.aborted) setPhase("open");
        return;
      }
      const { fields, title, primary, test, hint, explicit, detail } = latest.current;
      const zh = i18n.language.startsWith("zh");
      const reply = await request("creation", {
        title, fields, primary, test, hint, explicit, cancel: zh ? "取消" : "Cancel",
        detail: detail ?? (zh ? "详细设置…" : "More Options…"),
      }, signal);
      if (signal.aborted) return;
      if (reply === "cancel") {
        setPhase("closed");
        latest.current.cancel();
        return;
      }
      const { action, values } = JSON.parse(reply);
      if (!(action === "primary" || action === "detail" || (action === "test" && test)) ||
          !fields.every(f => typeof values?.[f.key] === "string" &&
            (!f.options || f.options.some(([id]) => values[f.key] === id)))) {
        throw new Error("Invalid form response");
      }
      latest.current.apply(values);
      setPhase(action === "primary" && latest.current.primaryOpensDetails ? "detail" : action);
    }).catch(() => {
      if (signal.aborted) return;
      setPhase("closed");
      presentationFailed();
      latest.current.cancel();
    });
    return () => owner.abort();
  }, [active, phase, phase === "open" && waiting]);
  return active;
}
