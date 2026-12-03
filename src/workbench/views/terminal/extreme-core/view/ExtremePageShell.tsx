/**
 * 超能主内容区的管理页外壳。
 *
 * 页面在 `<main>` 里替换聊天区，但**不卸载聊天**：返回后草稿、滚动位置和
 * 右栏都保持原样。页头和独立滚动区沿用工作台页面组件。
 */
import type { ReactNode } from "react";
import { PageHeader, PageScroll, PageSurface } from "@/workbench/page-layout";

export function ExtremePageShell({
  title,
  description,
  actions,
  children,
}: {
  title: string;
  description?: string;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <PageSurface className="flex-1" role="region" aria-label={title}>
      <PageHeader
        title={title}
        description={description}
        actions={actions}
        className="flex-wrap gap-x-2 gap-y-1"
      />
      <PageScroll width="reading">{children}</PageScroll>
    </PageSurface>
  );
}
