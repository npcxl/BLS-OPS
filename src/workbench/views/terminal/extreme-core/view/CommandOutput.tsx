import { useEffect, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Copy } from "@/components/icons";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";
import { ExtremeIconButton } from "../ExtremeIconButton";
import { useChatScroll } from "../use-chat-scroll";
import type { TaskCardModel } from "../task-view";

export function CommandOutput({ task }: { task?: TaskCardModel }) {
  const { t } = useTranslation();
  const { ref, follow } = useChatScroll(true);
  const steps = task?.steps;
  const outputText = useMemo(
    () =>
      steps?.length
        ? steps
            .map((step) => `$ ${step.command ?? step.title}\n${step.stdout ?? ""}${step.stderr ?? ""}`)
            .join("\n")
        : "",
    [steps],
  );

  useEffect(() => {
    const el = ref.current;
    const sel = typeof window !== "undefined" ? window.getSelection() : null;
    if (el && sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)) {
      return;
    }
    follow();
  }, [steps, follow, ref]);

  const copyOutput = () => {
    const el = ref.current;
    const sel = typeof window !== "undefined" ? window.getSelection() : null;
    const selected =
      el && sel && !sel.isCollapsed && sel.anchorNode && el.contains(sel.anchorNode)
        ? sel.toString()
        : "";
    const payload = selected || outputText;
    if (!payload) return;
    void copyTextWithFeedback(payload);
  };

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {outputText && (
        <div className="absolute right-2 top-1.5 z-10">
          <ExtremeIconButton
            label={t("复制输出")}
            icon={Copy}
            iconSize={12}
            className="size-6 bg-surface-2/90 backdrop-blur-sm"
            onClick={copyOutput}
          />
        </div>
      )}
      <div
        ref={ref}
        tabIndex={0}
        data-selectable=""
        className="extreme-core-command-output min-h-0 flex-1 overflow-auto [overflow-anchor:none] select-text cursor-text"
      >
        {outputText ? (
          <pre className="whitespace-pre-wrap break-words px-2.5 py-1.5 pr-9 font-mono text-10 leading-relaxed text-fg-muted select-text cursor-text">
            {outputText}
          </pre>
        ) : (
          <p className="select-none cursor-default px-3 py-2 text-11 text-fg-subtle">
            {t("还没有命令输出")}
          </p>
        )}
      </div>
    </div>
  );
}
