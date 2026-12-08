import { useId } from "react";
import { useTranslation } from "react-i18next";
import { CheckCircle2 } from "@/components/icons";
import type { ExtremeAppearance } from "@/stores/extreme-settings-store";
import "./extreme-appearance-cards.css";

const OPTIONS = [
  { value: "default", label: "默认" },
  { value: "eye-comfort", label: "护眼" },
  { value: "gradient", label: "渐变" },
] as const;

export function ExtremeAppearanceCards({ value, onChange }: {
  value: ExtremeAppearance;
  onChange: (value: ExtremeAppearance) => void;
}) {
  const { t } = useTranslation();
  const name = useId();
  const hintId = `${name}-hint`;

  return (
    <fieldset className="extreme-appearance-cards" aria-describedby={hintId}>
      <legend className="page-form-label">{t("浅色外观")}</legend>
      <p id={hintId} className="page-form-help">{t("仅在超能模式使用浅色主题时生效。")}</p>
      <div className="extreme-appearance-options">
        {OPTIONS.map((option) => (
          <label key={option.value} className="extreme-appearance-option">
            <input
              className="sr-only"
              type="radio"
              name={name}
              value={option.value}
              checked={option.value === value}
              onChange={() => onChange(option.value)}
            />
            <span className="extreme-appearance-card">
              <span className="extreme-appearance-preview" data-appearance={option.value} aria-hidden="true">
                <span className="extreme-appearance-preview-content" />
              </span>
              <span className="extreme-appearance-caption">
                {t(option.label)}
                <span className="extreme-appearance-check" aria-hidden="true"><CheckCircle2 size={15} /></span>
              </span>
            </span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
