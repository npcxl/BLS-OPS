/**
 * 附件完整性徽标。
 *
 * 四种结论分开显示：内容已校验 / 仅校验大小 / 未校验内容 / 校验失败。
 * 颜色只表达"可信到什么程度"，不能把只比过字节数的那份画成绿色对勾。
 */
import { useTranslation } from "react-i18next";
import type { ExtremeAttachment } from "@/stores/extreme-store";
import { describeIntegrity } from "./attachments/integrity";
import { EC } from "./theme";

const TONE_COLOR = {
  success: EC.success,
  warning: EC.warning,
  danger: EC.danger,
  muted: EC.fgSubtle,
} as const;

export function IntegrityBadge({
  integrity,
  className,
}: {
  integrity?: ExtremeAttachment["integrity"];
  className?: string;
}) {
  const { t } = useTranslation();
  const badge = describeIntegrity(t, integrity);
  if (!badge) return null;
  return (
    <span className={className} style={{ color: TONE_COLOR[badge.tone] }} title={badge.label}>
      {badge.label}
    </span>
  );
}
