import { renderToString } from "react-dom/server";
import App from "./App";
import { searchMedia } from "./lib/search-media";
import { CURRENT_VERSION } from "./data/content";
import { I18nProvider } from "./i18n";
import { zh, type Lang } from "./i18n/dict";
import { en } from "./i18n/en";
import { routePath, type LandingRoute, type PageRoute } from "./lib/route";

/**
 * 构建期预渲染入口：把每个 URL 的 React 树渲染成静态 HTML。
 *
 * 中文出在 `/`、英文出在 `/en/`；四个落地页各有一份，两套语言共 10 个页面。
 * 每份都带自己的 title / 描述 / canonical / 结构化数据。
 */
const DICTS = { zh, en } as const;
export const ORIGIN = "https://ops.xlcig.cn";

const isLanding = (route: PageRoute): route is LandingRoute => route !== "home";

export function pageUrl(lang: Lang, route: PageRoute): string {
  return `${ORIGIN}${routePath(lang, route)}`;
}

export function renderPage(lang: Lang = "zh", route: PageRoute = "home"): string {
  return renderToString(
    <I18nProvider initialLang={lang}>
      <App route={route} />
    </I18nProvider>,
  );
}

export interface PageMeta extends ReturnType<typeof searchMedia> {
  htmlLang: string;
  title: string;
  description: string;
  url: string;
  ogLocale: string;
}

export function pageMeta(lang: Lang, route: PageRoute = "home"): PageMeta {
  const dict = DICTS[lang];
  const media = searchMedia(ORIGIN, route, lang);
  const copy = isLanding(route) ? dict.pages[route] : null;

  return {
    ...media,
    htmlLang: dict.meta.htmlLang,
    title: copy
      ? copy.title
      : lang === "zh"
        ? "BLS-OPS｜开源 AI 运维工作台、SSH 终端与数据库客户端"
        : "BLS-OPS | Open-source AI Ops, SSH and Database Client",
    description: copy
      ? copy.description
      : lang === "zh"
        ? "用 BLS-OPS 的超能模式排查服务器故障、查看日志、审核配置变更并复测。Windows 桌面端集成 SSH、SFTP、实时监控与 MySQL、PostgreSQL、Redis 客户端，免费开源。"
        : "Troubleshoot Linux servers with AI, review changes and verify fixes. A free Windows workbench for SSH, SFTP, monitoring, MySQL, PostgreSQL and Redis.",
    url: pageUrl(lang, route),
    ogLocale: lang === "en" ? "en_US" : "zh_CN",
  };
}

function faqNode(items: readonly { q: string; a: string }[], url: string, language: string) {
  return {
    "@type": "FAQPage",
    "@id": `${url}#faq`,
    inLanguage: language,
    mainEntity: items.map((item) => ({
      "@type": "Question",
      name: item.q,
      acceptedAnswer: { "@type": "Answer", text: item.a },
    })),
  };
}

/** WebSite + WebPage（+ 软件信息 / 面包屑 / FAQ），全部取自当前语言与路由。 */
export function structuredData(lang: Lang, route: PageRoute = "home"): string {
  const dict = DICTS[lang];
  const meta = pageMeta(lang, route);
  const graph: Record<string, unknown>[] = [
    {
      "@type": "Organization",
      "@id": `${ORIGIN}/#organization`,
      name: "BLS-OPS",
      url: `${ORIGIN}/`,
      logo: { "@type": "ImageObject", url: `${ORIGIN}/assets/logo.png` },
      sameAs: ["https://github.com/npcxl/BLS-OPS"],
    },
    {
      "@type": "WebSite",
      "@id": `${ORIGIN}/#website`,
      url: `${ORIGIN}/`,
      name: "BLS-OPS",
      alternateName: "Ops Workbench",
      inLanguage: meta.htmlLang,
      publisher: { "@id": `${ORIGIN}/#organization` },
    },
    {
      "@type": "WebPage",
      "@id": `${meta.url}#webpage`,
      url: meta.url,
      name: meta.title,
      description: meta.description,
      inLanguage: meta.htmlLang,
      isPartOf: { "@id": `${ORIGIN}/#website` },
      image: meta.image,
      ...(meta.videos.length ? { video: meta.videos.map((v) => ({ "@id": v["@id"] })) } : {}),
      ...(isLanding(route) ? {} : { about: { "@id": `${ORIGIN}/#software` } }),
    },
  ];

  graph.push(...meta.videos);
  if (isLanding(route)) {
    graph.push({
      "@type": "BreadcrumbList",
      itemListElement: [
        { "@type": "ListItem", position: 1, name: "BLS-OPS", item: pageUrl(lang, "home") },
        { "@type": "ListItem", position: 2, name: dict.landing.links[route], item: meta.url },
      ],
    });
    graph.push(faqNode(dict.pages[route].faq, meta.url, meta.htmlLang));
  } else {
    graph.push({
      "@type": "SoftwareApplication",
      "@id": `${ORIGIN}/#software`,
      name: "BLS-OPS",
      alternateName: "Ops Workbench",
      description: dict.about.lead,
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Windows",
      softwareVersion: CURRENT_VERSION,
      inLanguage: meta.htmlLang,
      isAccessibleForFree: true,
      license: "https://github.com/npcxl/BLS-OPS/blob/main/LICENSE",
      downloadUrl: "https://github.com/npcxl/BLS-OPS/releases/latest",
      featureList: [dict.extreme.title, ...dict.capability.items.map((item) => item.title)],
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      sameAs: ["https://github.com/npcxl/BLS-OPS"],
      publisher: { "@id": `${ORIGIN}/#organization` },
      url: `${ORIGIN}/`,
      image: meta.image,
    });
    graph.push(faqNode(dict.faq.items, meta.url, meta.htmlLang));
  }

  return JSON.stringify({ "@context": "https://schema.org", "@graph": graph }).replace(/</g, "\\u003c");
}
