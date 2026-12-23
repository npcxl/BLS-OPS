import { useTypeIcon } from "@/platform/macos/type-icons";
import { memo } from "react";
import type { RemoteFileEntry } from "@/api/ops-api";
import { Icon } from "@iconify/react";
import { useTranslation } from "react-i18next";
import { fileKind } from "@/lib/file-kind";
import { FILE_ICONS } from "@/lib/icons/vscode-file-icons";

// macOS resolves document types locally. Keep the bundled icon for links,
// unsupported types, pending lookups and all other platforms.
export const EntryIcon = memo(function EntryIcon({ entry }: { entry: RemoteFileEntry }) {
  const { t } = useTranslation();
  const kind = fileKind(entry);
  const url = useTypeIcon(entry.kind, entry.name, kind.iconKey);
  // kind.label 是英文 key（file-kind.ts 模块常量），tooltip 渲染处统一 t()。
  return (
    <span title={t(kind.label)} className="shrink-0">
      {url ? <img src={url} width={16} height={16} alt="" draggable={false} />
        : <Icon icon={FILE_ICONS[kind.iconKey]} width={14} height={14} aria-hidden />}
    </span>
  );
});
