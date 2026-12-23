import { useNameInput } from "@/platform/macos/inputs";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ErrorState } from "@/components/ui/error-state";
import { Input } from "@/components/ui/input";
import { Field, Modal } from "@/components/ui/modal";
import { useSubmit } from "@/hooks/use-submit";
import type { NameDialog } from "./utils";

/**
 * Modal wrapper for NameDialog. `onConfirm` runs on submit; `onSaved` fires
 * only after a successful action (so the panel can refresh), `onClose` on any
 * dismissal.
 *
 * `dialog.title/label/submitLabel` 存的是英文 key（构造处无法调 hook），渲染
 * 处统一 `t(...)`；`initial` 是默认文件名（数据），构造处已按当前语言生成。
 */
export function NamePromptModal({
  dialog,
  onClose,
  onSaved,
}: {
  dialog: NameDialog;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const submit = useSubmit();
  const [value, setValue] = useState(dialog.initial);
  const trimmed = value.trim();
  const validationError = trimmed ? dialog.validate(trimmed) : null;

  const confirm = (name = trimmed) =>
    submit.run(async () => {
      await dialog.onConfirm(name);
      onSaved();
    });

  const sheet = useNameInput(dialog, {
    title: t(dialog.title), hint: t(dialog.label), value: dialog.initial,
    confirm: t(dialog.submitLabel), cancel: t("Cancel"),
  }, async text => {
    setValue(text);
    const name = text.trim();
    if (!name || dialog.validate(name)) return false;
    return confirm(name);
  }, onClose);
  if (sheet) return null;

  return (
    <Modal
      open
      size="sm"
      busy={submit.pending}
      title={t(dialog.title)}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" disabled={submit.pending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={submit.pending || !trimmed || Boolean(validationError)}
            onClick={() => void confirm()}
          >
            {submit.pending ? t("Processing") : t(dialog.submitLabel)}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-2.5">
        <Field label={t(dialog.label)} error={validationError ?? undefined}>
          <Input
            autoFocus
            value={value}
            spellCheck={false}
            invalid={Boolean(validationError)}
            onChange={(event) => setValue(event.target.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Enter" && trimmed && !validationError) void confirm();
            }}
          />
        </Field>
        {submit.error ? <ErrorState error={submit.error} compact /> : null}
      </div>
    </Modal>
  );
}
