import type { ComponentType, SVGProps } from "react";
import type { LandingRoute } from "../lib/route";

export type Icon = ComponentType<SVGProps<SVGSVGElement>>;

export const REPO = "https://github.com/npcxl/BLS-OPS";
export const DOWNLOAD = `${REPO}/releases/latest`;
export const RELEASES = `${REPO}/releases`;
export const CURRENT_VERSION = "0.1.50";

/** 顶部导航锚点（文案由 `Dict.header.nav` 提供）。 */
export type NavKey = "extreme" | "workbench" | "security" | "faq";

export const NAV_ITEMS: readonly { key: NavKey; href: string }[] = [
  { key: "extreme", href: "#extreme" },
  { key: "workbench", href: "#workbench" },
  { key: "security", href: "#security" },
  { key: "faq", href: "#faq" },
];

/** 全部 6 段产品演示视频（用于完整演示弹窗章节与各专题页）。 */
export type FeatureKey = "ssh" | "terminal" | "monitor" | "sftp" | "database" | "aiOps";

/** 标准工作台的 5 个常规模块（首页合并为一个工作台预览，不与超能模式重复）。 */
export type WorkbenchKey = Exclude<FeatureKey, "aiOps">;

export interface FeatureVideoMeta {
  key: FeatureKey;
  /** 不含扩展名的视频文件基名（位于 public/videos/） */
  videoBase: string;
  /** 1 分钟完整演示视频中的章节起跳秒数 */
  chapterTime: number;
  /** 章节时间标注 */
  timeLabel: string;
  /** 可选：关联的专题落地页 */
  route?: LandingRoute;
}

export const FEATURE_VIDEOS: readonly FeatureVideoMeta[] = [
  { key: "ssh", videoBase: "feature-ssh", chapterTime: 4.2, timeLabel: "00:04", route: "ssh-client" },
  { key: "terminal", videoBase: "feature-terminal", chapterTime: 11.2, timeLabel: "00:11", route: "ssh-client" },
  { key: "monitor", videoBase: "feature-monitor", chapterTime: 19.2, timeLabel: "00:19" },
  { key: "sftp", videoBase: "feature-sftp", chapterTime: 26.2, timeLabel: "00:26", route: "ssh-client" },
  { key: "database", videoBase: "feature-database", chapterTime: 34.2, timeLabel: "00:34", route: "database" },
  { key: "aiOps", videoBase: "feature-ai-ops", chapterTime: 42.2, timeLabel: "00:42", route: "ai-ops" },
];

export const WORKBENCH_VIDEOS: readonly (FeatureVideoMeta & { key: WorkbenchKey })[] =
  FEATURE_VIDEOS.filter(
    (item): item is FeatureVideoMeta & { key: WorkbenchKey } => item.key !== "aiOps",
  );

/** 各专题落地页对应的循环视频（支持单段或多标签切换）。 */
export const LANDING_VIDEOS: Record<LandingRoute, readonly FeatureKey[]> = {
  "ai-ops": ["aiOps"],
  "ai-ops-safety": ["aiOps"],
  "ssh-client": ["ssh", "terminal", "sftp"],
  database: ["database"],
};

export type ReleaseKind = "feature" | "fix";

/** 版本元数据与语言无关；标题与正文由词条按版本号提供。 */
export const RELEASES_META = [
  { version: "0.1.43", date: "2026-12-03", kind: "fix" },
  { version: "0.1.42", date: "2026-11-27", kind: "feature" },
  { version: "0.1.41", date: "2026-11-20", kind: "feature" },
  { version: "0.1.40", date: "2026-11-20", kind: "feature" },
  { version: "0.1.30", date: "2026-11-13", kind: "feature" },
  { version: "0.1.22", date: "2026-11-09", kind: "fix" },
  { version: "0.1.21", date: "2026-11-06", kind: "fix" },
  { version: "0.1.20", date: "2026-11-05", kind: "feature" },
  { version: "0.1.19", date: "2026-11-04", kind: "feature" },
] as const satisfies readonly { version: string; date: string; kind: ReleaseKind }[];
