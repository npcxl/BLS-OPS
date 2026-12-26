/**
 * AI 提问的选择卡：单选 / 多选 / 自定义。
 *
 * 选择草稿直接写在消息 part 上（`draftSelected` / `draftCustom`），
 * 所以切换会话再回来、甚至重开应用后，还没提交的选择仍在。
 */
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Check } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { opsApi } from "@/api/ops-api";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import {
  partsOf,
  updateQuestionPart,
  type MessageQuestionPart,
} from "./message-parts";
import { cn } from "@/lib/cn";

export function QuestionCard({
  part,
  messageId,
}: {
  part: MessageQuestionPart;
  messageId: string;
}) {
  const { t } = useTranslation();
  const customRef = useRef<HTMLInputElement>(null);
  const submittingRef = useRef(false);
  const ownerAtMount = useRef(useExtremeStore.getState().workspaceId);
  const question = part.question;
  const interactive = part.status === "pending" || part.status === "failed";
  const customTrim = part.draftCustom.trim();
  const customSelected = question.allowCustom && part.draftCustomActive;

  useEffect(() => {
    if (customSelected && interactive) customRef.current?.focus({ preventScroll: true });
  }, [customSelected, interactive]);

  const patch = (
    update: Parameters<typeof updateQuestionPart>[2],
  ) => {
    const state = useExtremeStore.getState();
    // 提交期间用户可能切走：按问题归属找到原对话，不要只改当前前台消息。
    const owner = question.workspaceId ?? ownerAtMount.current;
    const messages =
      owner === state.workspaceId
        ? state.messages
        : (state.workspaces.find((workspace) => workspace.id === owner)?.messages ?? []);
    const message = messages.find((item) => item.id === messageId);
    if (!message) return;
    const current = partsOf(message);
    const latest = current.find((item) => item.kind === "question" && item.question.questionId === question.questionId);
    // 回执或任务终态可能比提交请求先到，迟到的失败不能重新开启已结束的问题。
    if (latest?.kind !== "question" || latest.status === "answered" || latest.status === "expired") return;
    const parts = updateQuestionPart(current, question.questionId, update);
    if (owner) state.patchMessageIn(owner, messageId, { parts });
    else state.patchMessage(messageId, { parts });
  };

  const chooseOption = (id: string) => {
    if (!interactive) return;
    if (question.kind === "single") {
      patch({
        draftSelected: [id],
        draftCustomActive: false,
      });
      return;
    }
    const selected = part.draftSelected.includes(id)
      ? part.draftSelected.filter((value) => value !== id)
      : [...part.draftSelected, id];
    patch({ draftSelected: selected });
  };

  const chooseCustom = () => {
    if (!interactive) return;
    if (question.kind === "single") {
      patch({ draftSelected: [], draftCustomActive: true });
      return;
    }
    patch({ draftCustomActive: !part.draftCustomActive });
  };

  const customValid = !customSelected || customTrim.length > 0;
  const hasAnswer =
    question.kind === "single"
      ? customSelected
        ? customTrim.length > 0
        : part.draftSelected.length === 1
      : part.draftSelected.length > 0 ||
        (customSelected && customTrim.length > 0);
  const canSubmit =
    interactive && part.status !== "submitting" && hasAnswer && customValid;

  const submit = async () => {
    if (!canSubmit || submittingRef.current) return;
    submittingRef.current = true;
    const selected = [...part.draftSelected];
    const custom = customSelected && customTrim ? customTrim : null;
    patch({ status: "submitting", error: null });
    try {
      const ok = await opsApi.aiAgentAnswer(
        question.taskId,
        question.questionId,
        selected,
        custom,
      );
      if (!ok) throw new Error(t("这个问题已经回答或已过期"));
      patch({
        status: "answered",
        answer: { selected, custom },
        error: null,
      });
      // 仅把明确询问个人习惯/回复偏好的预设选项记为全局偏好；服务或任务选择不跨对话。
      if (useExtremeSettingsStore.getState().memoryEnabled && !custom && selected.length > 0 &&
          /回复语言|回复风格|个人偏好|个人习惯|表达风格|response language|personal preference|response style/i.test(question.question)) {
        const labels = selected.map((id) => question.options.find((option) => option.id === id)?.label).filter(Boolean);
        if (labels.length) void opsApi.extremeMemorySave({
          id: `choice:${question.taskId}:${question.questionId}`.slice(0, 128),
          scope: "global", serverId: null, workspaceId: null,
          content: `${question.question} → ${labels.join("、")}`, source: "user-choice", updatedAt: Date.now(),
        }).then(() => {
          const state = useExtremeStore.getState();
          if (state.workspaceId === question.workspaceId) state.setNotice(t("已将这次个人偏好保存为全局记忆。"));
        }).catch(() => {
          const state = useExtremeStore.getState();
          if (state.workspaceId === question.workspaceId) state.setNotice(t("这次选择已提交，但未能保存到长期记忆。"));
        });
      }
    } catch (cause) {
      const reason = cause instanceof Error ? cause.message : String(cause);
      patch({ status: "failed", error: reason });
    } finally {
      submittingRef.current = false;
    }
  };

  if (part.status === "answered") {
    const selected = part.answer?.selected ?? [];
    const custom = part.answer?.custom?.trim() ?? "";
    return (
      <div
        className="extreme-core-question extreme-core-question-answered"
        data-testid="agent-question"
        data-question-id={question.questionId}
        data-state="answered"
      >
        <div className="flex items-center gap-2 text-12">
          <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-fg/[0.06] px-2 py-0.5 text-11 font-medium text-fg-muted">
            <Check size={11} strokeWidth={2.4} />
            {t("已回答")}
          </span>
          <p className="min-w-0 flex-1 truncate text-12.5 text-fg-muted" title={question.question}>
            {question.question}
          </p>
        </div>
        <div className="mt-2 flex flex-wrap gap-1.5">
          {selected.map((id) => {
            const option = question.options.find((item) => item.id === id);
            return (
              <span
                key={id}
                className="rounded-md bg-fg/[0.06] px-2 py-0.5 text-12 font-medium text-fg"
              >
                {option?.label ?? id}
              </span>
            );
          })}
          {custom && (
            <span className="rounded-md bg-fg/[0.06] px-2 py-0.5 text-12 font-medium text-fg">
              {t("自定义：{{text}}", { text: custom })}
            </span>
          )}
        </div>
      </div>
    );
  }

  if (part.status === "expired") {
    return (
      <div
        className="extreme-core-question opacity-80"
        data-testid="agent-question"
        data-question-id={question.questionId}
        data-state="expired"
      >
        <p className="break-words text-14 leading-6 text-fg-muted">{question.question}</p>
        <p className="mt-1 text-12 text-fg-subtle">{t("这个问题已失效，任务不再等待回答。")}</p>
      </div>
    );
  }

  const busy = part.status === "submitting";
  const quickKeyCount = Math.min(question.options.length, 9);

  const onCardKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (!interactive || busy || event.nativeEvent.isComposing || event.keyCode === 229) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, [contenteditable='true']")) return;
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter" && canSubmit) {
      event.preventDefault();
      void submit();
      return;
    }
    if (!event.metaKey && !event.ctrlKey && !event.altKey && /^[1-9]$/.test(event.key)) {
      const idx = Number(event.key) - 1;
      const option = question.options[idx];
      if (option) {
        event.preventDefault();
        chooseOption(option.id);
      }
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const buttons = Array.from(
        event.currentTarget.querySelectorAll<HTMLButtonElement>(
          '[data-testid^="question-option-"], [data-testid="question-custom-toggle"]',
        ),
      );
      if (buttons.length === 0) return;
      const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const delta = event.key === "ArrowDown" ? 1 : -1;
      const next = current < 0 ? 0 : (current + delta + buttons.length) % buttons.length;
      event.preventDefault();
      buttons[next]?.focus();
    }
  };

  return (
    <div
      className="extreme-core-question"
      data-testid="agent-question"
      data-question-id={question.questionId}
      data-state={busy ? "submitting" : part.status}
      tabIndex={-1}
      onKeyDown={onCardKeyDown}
    >
      <div className="flex flex-wrap items-center justify-between gap-2 text-11 text-fg-subtle">
        <span>
          {busy
            ? t("提交中…")
            : question.kind === "single"
              ? t("单选 · 需要你决定")
              : t("多选 · 需要你决定")}
        </span>
        {quickKeyCount > 0 && interactive && !busy && (
          <span className="tabular-nums text-11 text-fg-subtle/80">
            {t("按 1–{{n}} 快选", { n: quickKeyCount })}
          </span>
        )}
      </div>
      <p className="mt-1.5 whitespace-pre-wrap break-words text-[14px] font-medium leading-6 text-fg">
        {question.question}
      </p>

      <div className="mt-3 overflow-hidden rounded-[10px] border border-hairline bg-content divide-y divide-hairline">
        {question.options.map((option, index) => {
          const selected =
            question.kind === "single"
              ? !part.draftCustomActive && part.draftSelected.includes(option.id)
              : part.draftSelected.includes(option.id);
          return (
            <button
              key={option.id}
              type="button"
              role={question.kind === "single" ? "radio" : "checkbox"}
              aria-checked={selected}
              data-testid={`question-option-${option.id}`}
              disabled={!interactive || busy}
              onClick={() => chooseOption(option.id)}
              className={cn(
                "group flex min-h-10 w-full items-center gap-2.5 px-3 py-2 text-left text-[13px] leading-5 transition-colors duration-150 focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent motion-reduce:transition-none",
                selected
                  ? "bg-fg/[0.045] text-fg"
                  : "text-fg-muted hover:bg-fg/[0.025] hover:text-fg",
                (!interactive || busy) && "cursor-default opacity-65",
              )}
            >
              <span
                className={cn(
                  "grid size-[15px] shrink-0 place-items-center border transition-colors",
                  question.kind === "single" ? "rounded-full" : "rounded-[4px]",
                  selected
                    ? "border-accent bg-accent text-content"
                    : "border-line-strong group-hover:border-fg-subtle",
                )}
              >
                {selected &&
                  (question.kind === "single" ? (
                    <span className="size-[5px] rounded-full bg-content" />
                  ) : (
                    <Check size={10} strokeWidth={3} />
                  ))}
              </span>
              <span className={cn("min-w-0 flex-1 break-words", selected && "font-medium")}>
                {option.label}
              </span>
              {index < 9 && (
                <kbd
                  aria-hidden="true"
                  className={cn(
                    "shrink-0 px-1 font-mono text-11 tabular-nums transition-colors",
                    selected ? "text-fg-muted" : "text-fg-subtle/60 group-hover:text-fg-subtle",
                  )}
                >
                  {index + 1}
                </kbd>
              )}
            </button>
          );
        })}

        {question.allowCustom && (
          <div
            className={cn(
              "px-3 py-2 transition-colors duration-150 motion-reduce:transition-none",
              customSelected ? "bg-fg/[0.045]" : "hover:bg-fg/[0.025]",
            )}
          >
            <button
              type="button"
              role={question.kind === "single" ? "radio" : "checkbox"}
              aria-checked={customSelected}
              data-testid="question-custom-toggle"
              disabled={!interactive || busy}
              onClick={chooseCustom}
              className="flex min-h-6 w-full items-center gap-2.5 text-left text-[13px] leading-5 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            >
              <span
                className={cn(
                  "grid size-[15px] shrink-0 place-items-center border transition-colors",
                  question.kind === "single" ? "rounded-full" : "rounded-[4px]",
                  customSelected
                    ? "border-accent bg-accent text-content"
                    : "border-line-strong",
                )}
              >
                {customSelected &&
                  (question.kind === "single" ? (
                    <span className="size-[5px] rounded-full bg-content" />
                  ) : (
                    <Check size={10} strokeWidth={3} />
                  ))}
              </span>
              <span className={cn(customSelected ? "font-medium text-fg" : "text-fg-muted")}>
                {t("自定义回答")}
              </span>
            </button>
            {customSelected && (
              <input
                ref={customRef}
                data-testid="question-custom"
                className="ml-[25px] mt-1.5 block w-[calc(100%-25px)] rounded-[8px] border border-transparent bg-fg/[0.04] px-2.5 py-1.5 text-[13px] text-fg outline-none transition-colors placeholder:text-fg-subtle focus:border-line-strong focus:bg-content"
                value={part.draftCustom}
                disabled={!interactive || busy}
                placeholder={t("请输入具体内容…")}
                onChange={(event) => patch({ draftCustom: event.target.value })}
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                  if (event.key === "Enter" && canSubmit) {
                    event.preventDefault();
                    void submit();
                  }
                }}
              />
            )}
          </div>
        )}
      </div>

      {part.error && (
        <p className="mt-2 break-words text-12 text-danger" data-testid="question-error">
          {part.error}
        </p>
      )}
      {customSelected && part.draftCustom.length > 0 && customTrim.length === 0 && (
        <p className="mt-1.5 text-11 text-fg-subtle">{t("请输入有效内容")}</p>
      )}

      <div className="mt-3 flex flex-wrap items-center justify-end gap-3">
        <span className="mr-auto text-11 text-fg-subtle">
          {t("回答后 AI 会继续当前任务")}
        </span>
        <Button
          size="sm"
          variant="primary"
          className="rounded-[8px]"
          data-testid="question-submit"
          disabled={!canSubmit || busy}
          onClick={() => void submit()}
        >
          {busy ? t("提交中…") : part.status === "failed" ? t("重试") : t("完成")}
        </Button>
      </div>
    </div>
  );
}
