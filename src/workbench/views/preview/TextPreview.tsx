import type { EditorLanguage } from "@/lib/file-kind";
import { Suspense, lazy } from "react";
import { useTranslation } from "react-i18next";

/**
 * Read-only text view.
 *
 * 代码/文本用只读 CodeMirror 渲染（懒加载，避免预览路径拖入大依赖）：
 * 行号、长文件视口渲染、以及与编辑器弹窗一致的 Ctrl+F 查找/替换面板
 * （只读文档自动隐藏替换行）。点"在编辑器打开"可获得可编辑版本。
 */
const CodeText = lazy(() => import("./CodeText"));

export interface TextPreviewProps {
  text: string;
  path: string;
  language?: EditorLanguage;
}

export function TextPreview(props: TextPreviewProps) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Suspense
        fallback={
          <div className="flex flex-1 items-center justify-center text-12 text-fg-subtle">
            {t("Loading viewer…")}
          </div>
        }
      >
        <CodeText {...props} />
      </Suspense>
    </div>
  );
}
