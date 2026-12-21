import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import RewriteDiff from "@/components/reactbits/RewriteDiff";
import type { RewriteReview } from "@/components/reactbits/rewrite-diff";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";

export function AutomationTextReview({ field, original, review, onChange }: {
  field: "title" | "prompt";
  original: string;
  review: RewriteReview;
  onChange: (value: string, review: RewriteReview) => void;
}) {
  const { t } = useTranslation();
  const reduced = useExtremeSettingsStore(state => state.motion === "reduced");
  return <RewriteDiff title={t(field === "title" ? "任务名称" : "巡检内容")}
    original={original} review={review} onChange={onChange} reducedMotion={reduced} />;
}

// Manual edits stay ordinary inputs. Freeze the proposed text only while
// reviewing so each decision can be undone, including the last rejection.
export function ReviewableTaskField({ field, original, value, onChange, children }: {
  field: "title" | "prompt";
  original?: string;
  value: string;
  onChange: (text: string) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const [review, setReview] = useState<RewriteReview>();
  if (original === undefined || (!review && value === original)) return children;
  return <div className="relative min-w-0">
    {review ? <AutomationTextReview field={field} original={original} review={review}
      onChange={(text, next) => { setReview(next); onChange(text); }} /> : children}
    <button type="button" className={`cursor-pointer text-11 text-fg-muted hover:text-fg hover:underline ${
      review ? "mt-1 ms-auto block" : "absolute end-0 top-0"
    }`} onClick={() => setReview(review ? undefined : { suggestion: value, history: [] })}>
      {t(review ? "返回编辑" : "对比修改")}
    </button>
  </div>;
}
