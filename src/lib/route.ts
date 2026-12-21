import type { Lang } from "../i18n/dict";

/** 可独立索引的落地页；`/` 是首页。 */
export type LandingRoute = "ai-ops" | "ssh-client" | "database" | "ai-ops-safety";
export type PageRoute = "home" | LandingRoute;

export const LANDING_ROUTES: readonly LandingRoute[] = [
  "ai-ops",
  "ssh-client",
  "database",
  "ai-ops-safety",
];

/** 把路径解析成路由：忽略语言前缀和结尾斜杠。 */
export function resolveRoute(pathname: string): PageRoute {
  const clean = pathname.replace(/^\/en(?=\/|$)/, "").replace(/\/+$/, "");
  if (clean === "/ai-ops") return "ai-ops";
  if (clean === "/ssh-client") return "ssh-client";
  if (clean === "/database") return "database";
  if (clean === "/ai-ops-safety") return "ai-ops-safety";
  return "home";
}

/** 路由 + 语言 → 站内绝对路径。 */
export function routePath(lang: Lang, route: PageRoute): string {
  const prefix = lang === "en" ? "/en" : "";
  return route === "home" ? `${prefix}/` : `${prefix}/${route}/`;
}
