#!/usr/bin/env node
/**
 * 构建期预渲染（SSG）。
 *
 * `vite build` 产出的 index.html 只有挂载点；百度等爬虫不执行 JS，拿到的就是空壳。
 * 这里按「语言 × 路由」各出一份静态页，共 10 个：
 *   /、/ai-ops/、/ssh-client/、/database/、/ai-ops-safety/          中文（百度主力）
 *   /en/、/en/ai-ops/、/en/ssh-client/、/en/database/、/en/ai-ops-safety/  英文（Google / Bing）
 *
 * 每份写入完整正文、该语言该页的 title/描述/canonical/og、hreflang 互指，
 * 以及页面自己的 WebSite + WebPage (+ 面包屑 / FAQ / 软件信息) 结构化数据。
 * 客户端启动后仍由 React 接管，交互与动效不受影响。
 */
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TEMPLATE = resolve(ROOT, "dist/index.html");
const SSR_ENTRY = resolve(ROOT, "dist-ssr/entry-server.js");
const SSR_DIR = resolve(ROOT, "dist-ssr");
const MARKER = "<!--app-shell-->";

const LANGS = ["zh", "en"];
const ROUTES = ["home", "ai-ops", "ssh-client", "database", "ai-ops-safety"];

const outFor = (lang, route) => {
  const parts = ["dist"];
  if (lang === "en") parts.push("en");
  if (route !== "home") parts.push(route);
  parts.push("index.html");
  return resolve(ROOT, ...parts);
};

const escapeHtml = (value) =>
  value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

const template = await readFile(TEMPLATE, "utf8");
if (!template.includes(MARKER)) {
  throw new Error(`dist/index.html 缺少 ${MARKER} 占位，检查 index.html 的 #root。`);
}

/** 搜索平台的站点验证 meta：密钥只放本地 .env.local，不进仓库。 */
async function loadEnvFiles() {
  for (const name of [".env.local", ".env"]) {
    let text;
    try {
      text = await readFile(resolve(ROOT, name), "utf8");
    } catch {
      continue;
    }
    for (const raw of text.split(/\r?\n/)) {
      const line = raw.trim();
      if (!line || line.startsWith("#")) continue;
      const eq = line.indexOf("=");
      if (eq <= 0) continue;
      const key = line.slice(0, eq).trim();
      const value = line
        .slice(eq + 1)
        .trim()
        .replace(/^['"]|['"]$/g, "");
      if (key && process.env[key] === undefined) process.env[key] = value;
    }
  }
}

await loadEnvFiles();

const verificationMetas = [
  ["google-site-verification", process.env.GOOGLE_SITE_VERIFICATION],
  ["msvalidate.01", process.env.BING_SITE_VERIFICATION],
]
  .filter(([, value]) => Boolean(value))
  .map(([name, value]) => `  <meta name="${name}" content="${escapeHtml(value)}">`)
  .join("\n");

const { pageMeta, pageUrl, renderPage, structuredData } = await import(pathToFileURL(SSR_ENTRY).href);

for (const route of ROUTES) {
  const zhUrl = pageUrl("zh", route);
  const enUrl = pageUrl("en", route);

  for (const lang of LANGS) {
    const meta = pageMeta(lang, route);
    const shell = renderPage(lang, route);
    const jsonld = structuredData(lang, route);
    const fallback = [
      '<a href="#download">' + (lang === "zh" ? "下载安装包" : "Download installers") + "</a>",
      ...meta.videos.map((v) => '<a href="' + escapeHtml(v.contentUrl) + '">' + escapeHtml(v.name) + "</a>"),
    ].join(" · ");

    const html = template
      .replace(/<html lang="[^"]*"/, `<html lang="${meta.htmlLang}"`)
      .replace(/<title>[\s\S]*?<\/title>/, `<title>${escapeHtml(meta.title)}</title>`)
      .replace(
        /<meta name="description" content="[\s\S]*?">/,
        `<meta name="description" content="${escapeHtml(meta.description)}">`,
      )
      .replace(
        /<meta property="og:locale" content="[^"]*">/,
        `<meta property="og:locale" content="${meta.ogLocale}">`,
      )
      .replace(
        /<meta property="og:title" content="[\s\S]*?">/,
        `<meta property="og:title" content="${escapeHtml(meta.title)}">`,
      )
      .replace(
        /<meta property="og:description" content="[\s\S]*?">/,
        `<meta property="og:description" content="${escapeHtml(meta.description)}">`,
      )
      .replace(
        /<meta name="twitter:title" content="[\s\S]*?">/,
        `<meta name="twitter:title" content="${escapeHtml(meta.title)}">`,
      )
      .replace(
        /<meta name="twitter:description" content="[\s\S]*?">/,
        `<meta name="twitter:description" content="${escapeHtml(meta.description)}">`,
      )
      .replace(/<link rel="canonical" href="[^"]*">/, `<link rel="canonical" href="${meta.url}">`)
      .replace(/<meta property="og:url" content="[^"]*">/, `<meta property="og:url" content="${meta.url}">`)
      .replace(
        /<link rel="alternate" hreflang="zh-CN" href="[^"]*">/,
        `<link rel="alternate" hreflang="zh-CN" href="${zhUrl}">`,
      )
      .replace(
        /<link rel="alternate" hreflang="en" href="[^"]*">/,
        `<link rel="alternate" hreflang="en" href="${enUrl}">`,
      )
      .replace(
        /<link rel="alternate" hreflang="x-default" href="[^"]*">/,
        `<link rel="alternate" hreflang="x-default" href="${zhUrl}">`,
      )
      .replace(
        /<script type="application\/ld\+json">[\s\S]*?<\/script>/,
        `<script type="application/ld+json">${jsonld}</script>`,
      )
      .replace("</head>", verificationMetas ? `${verificationMetas}\n</head>` : "</head>")
      .replace(
        /<meta name="twitter:card" content="[^"]*">/,
        '<meta name="twitter:card" content="summary_large_image">',
      )
      .replace(
        /(<meta (?:property="og|name="twitter):image" content=")[^"]*"/g,
        (_, prefix) => prefix + escapeHtml(meta.image) + '"',
      )
      .replace(
        /(<meta (?:property="og|name="twitter):image:alt" content=")[^"]*"/g,
        (_, prefix) => prefix + escapeHtml(meta.title) + '"',
      )
      .replace(/<noscript>[\s\S]*?<\/noscript>/, "<noscript><p>" + fallback + "</p></noscript>")
      .replace(MARKER, () => shell);

    const out = outFor(lang, route);
    await mkdir(dirname(out), { recursive: true });
    await writeFile(out, html, "utf8");

    const label = out.replace(resolve(ROOT, "dist"), "").replace(/\\/g, "/") || "/index.html";
    console.log(`预渲染 ${lang.padEnd(2)} ${label}（正文 ${(shell.length / 1024).toFixed(1)} KB）`);
  }
}

// Set this only for a substantive site-wide update. Rebuilding by itself is not a content edit.
const lastmod = "2026-12-16";
const sitemapEntries = [];
for (const lang of LANGS) {
  for (const route of ROUTES) {
    const zhUrl = pageUrl("zh", route);
    const enUrl = pageUrl("en", route);
    sitemapEntries.push(
      [
        "  <url>",
        `    <loc>${pageUrl(lang, route)}</loc>`,
        `    <lastmod>${lastmod}</lastmod>`,
        `    <xhtml:link rel="alternate" hreflang="zh-CN" href="${zhUrl}"/>`,
        `    <xhtml:link rel="alternate" hreflang="en" href="${enUrl}"/>`,
        `    <xhtml:link rel="alternate" hreflang="x-default" href="${zhUrl}"/>`,
        "  </url>",
      ].join("\n"),
    );
  }
}
const sitemap = [
  '<?xml version="1.0" encoding="UTF-8"?>',
  '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">',
  sitemapEntries.join("\n"),
  "</urlset>",
  "",
].join("\n");
await writeFile(resolve(ROOT, "dist/sitemap.xml"), sitemap, "utf8");
console.log(`sitemap.xml：${sitemapEntries.length} 条，lastmod ${lastmod}`);

// 临时 SSR 产物可有可无；某些环境（安全删除 shim）会拒绝删除，忽略即可。
try {
  await rm(SSR_DIR, { recursive: true, force: true });
} catch {
  /* 留着不影响 dist */
}
