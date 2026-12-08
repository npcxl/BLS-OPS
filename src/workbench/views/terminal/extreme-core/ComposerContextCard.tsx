import { Quote, Terminal, X } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import type { MessageContextCard } from "@/stores/extreme-store";
import "./composer-context-card.css";

export function ComposerContextCard({
  kind = "quote",
  label,
  text,
  removeLabel,
  onRemove,
}: {
  kind?: MessageContextCard["kind"];
  label: string;
  text: string;
  removeLabel?: string;
  onRemove?: () => void;
}) {
  const detail = text.trim();
  const preview = detail.length > 1600 ? `${detail.slice(0, 1600)}…` : detail;
  const Icon = kind === "output" ? Terminal : Quote;

  return (
    <div className="extreme-context-card">
      <Tooltip
        label={preview ? <span className="extreme-context-tooltip-text">{preview}</span> : undefined}
        className="extreme-context-tooltip"
      >
        <div className="extreme-context-card-content" tabIndex={preview ? 0 : undefined}>
          <span className="extreme-context-card-label">
            <Icon size={12} aria-hidden="true" />
            <span>{label}</span>
          </span>
          {preview && <span className="extreme-context-card-text">{preview}</span>}
        </div>
      </Tooltip>
      {onRemove && (
        <button
          type="button"
          className="extreme-context-card-remove"
          aria-label={removeLabel}
          onClick={onRemove}
        >
          <X size={13} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
