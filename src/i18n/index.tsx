import { createContext, useContext, useMemo, type ReactNode } from "react";
import { zh, type Dict, type Lang } from "./dict";
import { en } from "./en";

type I18nValue = {
  lang: Lang;
  t: Dict;
};

const DICTS: Record<Lang, Dict> = { zh, en };

const I18nContext = createContext<I18nValue | null>(null);

/**
 * 语言只由 URL 决定：`/en/...` 英文，其余路径中文。
 *
 * 不能用浏览器语言或 IP 自动切换：Googlebot 默认 en-US、美国 IP，一旦按它切英文，
 * `/` 的中文页会被索引成英文标题，中文关键词就完全失去相关性。
 */
function readPathLang(): Lang {
  if (typeof window === "undefined") return "zh";
  const path = window.location.pathname.replace(/\/+$/, "");
  return path === "/en" || path.startsWith("/en/") ? "en" : "zh";
}

export function I18nProvider({
  children,
  initialLang,
}: {
  children: ReactNode;
  /** 预渲染时指定语言；客户端按 URL 判断，保证 HTML 与 URL 一致。 */
  initialLang?: Lang;
}) {
  const lang = initialLang ?? readPathLang();
  const value = useMemo<I18nValue>(() => ({ lang, t: DICTS[lang] }), [lang]);

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (!value) throw new Error("useI18n 必须在 I18nProvider 内使用");
  return value;
}

export { fill, type Dict, type Lang } from "./dict";
