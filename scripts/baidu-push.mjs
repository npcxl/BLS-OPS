#!/usr/bin/env node
/**
 * 百度普通收录（API 提交）推送脚本。
 *
 * 读取 ops.xlcig.cn 的 sitemap（或本地 URL 清单），提交到
 * https://data.zz.baidu.com/urls，并汇总配额、非本站、非法 URL。
 *
 * 密钥不进代码：脚本自动读取项目根目录的 .env.local / .env。
 *
 * 用法：
 *   pnpm seo:push                   # 抓线上 sitemap 并推送
 *   pnpm seo:push:dry               # 只打印，不发请求
 *   node scripts/baidu-push.mjs --local --dry-run
 *   node scripts/baidu-push.mjs --file=urls.txt
 */

import { readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DEFAULT_SITE = "https://ops.xlcig.cn";
/**
 * 必须用 http：data.zz.baidu.com 的 TLS 证书未覆盖该主机名，
 * Node / curl 走 https 会报 ERR_TLS_CERT_ALTNAME_INVALID。官方文档同样给的是 http。
 */
const API = "http://data.zz.baidu.com/urls";
/** 百度单次提交上限。 */
const MAX_BATCH = 2000;
const MAX_ATTEMPTS = 3;
const REQUEST_TIMEOUT_MS = 30_000;

function parseArgs(argv) {
  const args = new Map();
  for (const raw of argv) {
    if (!raw.startsWith("--")) continue;
    const body = raw.slice(2);
    const eq = body.indexOf("=");
    if (eq === -1) args.set(body, "true");
    else args.set(body.slice(0, eq), body.slice(eq + 1));
  }
  return args;
}

function printHelp() {
  console.log(`百度普通收录推送

用法：
  node scripts/baidu-push.mjs [选项]

选项：
  --site=<url>      在搜索资源平台验证的站点（默认 BAIDU_SITE 或 ${DEFAULT_SITE}）
  --token=<token>   准入密钥（默认 BAIDU_TOKEN，建议写进 .env.local）
  --sitemap=<src>   sitemap 的线上地址或本地路径（默认 <site>/sitemap.xml）
  --local           从本地构建产物 dist/sitemap.xml 读取（上线前自测用）
  --file=<path>     URL 清单，每行一条（优先于 --sitemap）
  --limit=<n>       最多推送多少条（调试用）
  --dry-run         只打印将要推送的 URL，不发请求
  --help            显示本帮助`);
}

/** 极简 dotenv：只补齐尚未存在的环境变量，不覆盖命令行/系统值。 */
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
      let value = line.slice(eq + 1).trim();
      if (
        (value.startsWith('"') && value.endsWith('"')) ||
        (value.startsWith("'") && value.endsWith("'"))
      ) {
        value = value.slice(1, -1);
      }
      if (key && process.env[key] === undefined) process.env[key] = value;
    }
  }
}

function decodeXml(value) {
  return value
    .replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, "&");
}

function extractLocs(xml) {
  return [...xml.matchAll(/<loc>([\s\S]*?)<\/loc>/gi)].map((match) =>
    decodeXml(match[1]).trim(),
  );
}

async function fetchTextOnce(url) {
  const res = await fetch(url, {
    headers: { "user-agent": "BLS-OPS-SEO/1.0 (+https://ops.xlcig.cn)" },
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  });
  if (!res.ok) throw new Error(`HTTP ${res.status} ${url}`);

  const finalUrl = res.url || url;
  if (new URL(finalUrl).host !== new URL(url).host) {
    throw new Error(`请求被重定向到 ${finalUrl}，拿到的不是 ${new URL(url).host} 的 sitemap`);
  }

  return {
    text: await res.text(),
    contentType: res.headers.get("content-type") || "未知类型",
  };
}

/** 本地网络抖动（代理 reset / DNS 假 IP）很常见，抓 sitemap 失败重试两次。 */
async function fetchText(url) {
  let lastError;
  for (let attempt = 1; attempt <= 3; attempt += 1) {
    try {
      return await fetchTextOnce(url);
    } catch (error) {
      lastError = error;
      if (/重定向|HTTP 4\d\d/.test(error.message)) break;
      if (attempt < 3) await sleep(400 * attempt);
    }
  }
  throw lastError;
}

async function readSource(source) {
  if (/^https?:\/\//i.test(source)) return fetchText(source);
  return {
    text: await readFile(resolve(ROOT, source), "utf8"),
    contentType: "本地文件",
  };
}

/** 本地构建产物位置；上线前可用 --local 自测。 */
const LOCAL_SITEMAPS = ["dist/sitemap.xml", "public/sitemap.xml"];

async function readLocalSitemap() {
  for (const path of LOCAL_SITEMAPS) {
    try {
      return { path, text: await readFile(resolve(ROOT, path), "utf8") };
    } catch {
      // 试下一个候选
    }
  }
  throw new Error("找不到本地 sitemap，请先执行 pnpm build，或用 --sitemap=<path> 指定文件。");
}

/** 解析并规范化单条 URL：去掉 hash、协议对齐站点、剔除跨站链接。 */
function normalizeUrl(raw, site) {
  let url;
  try {
    url = new URL(raw);
  } catch {
    return { kind: "invalid", url: raw };
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    return { kind: "invalid", url: raw };
  }
  url.hash = "";
  if (url.host !== site.host) return { kind: "not_same_site", url: url.href };
  if (url.protocol !== site.protocol) url.protocol = site.protocol;
  return { kind: "ok", url: url.href };
}

function sleep(ms) {
  return new Promise((done) => setTimeout(done, ms));
}

/**
 * 推送一批 URL。
 * 4xx（配额不足、密钥错误、站点未验证）不重试；429/5xx 退避重试。
 */
async function pushBatch(urls, { site, token }) {
  // site 只能用 encodeURI：百度不认 %3A%2F%2F，会被当成无效站点返回 site init fail。
  const endpoint = `${API}?site=${encodeURI(site.origin)}&token=${encodeURIComponent(token)}`;
  let lastError;

  for (let attempt = 1; attempt <= MAX_ATTEMPTS; attempt += 1) {
    try {
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "text/plain; charset=utf-8" },
        body: urls.join("\n"),
        signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
      });
      const text = await res.text();
      let payload = null;
      try {
        payload = JSON.parse(text);
      } catch {
        payload = null;
      }

      if (res.ok && payload && typeof payload.success === "number") return payload;

      const reason =
        (payload && (payload.message || payload.error)) ||
        text.trim().slice(0, 300) ||
        `HTTP ${res.status}`;
      lastError = new Error(`${reason}（HTTP ${res.status}）`);

      const retryable = res.status === 429 || res.status >= 500;
      if (!retryable) break;
    } catch (error) {
      lastError = error;
    }

    if (attempt < MAX_ATTEMPTS) {
      const wait = 1000 * 2 ** (attempt - 1);
      console.warn(`  请求失败，${wait}ms 后重试（${attempt}/${MAX_ATTEMPTS}）：${lastError.message}`);
      await sleep(wait);
    }
  }

  throw lastError ?? new Error("未知错误");
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.has("help") || args.has("h")) {
    printHelp();
    return;
  }

  await loadEnvFiles();

  const siteInput = args.get("site") || process.env.BAIDU_SITE || DEFAULT_SITE;
  let site;
  try {
    site = new URL(siteInput);
  } catch {
    throw new Error(`--site 不是合法 URL：${siteInput}`);
  }
  site = new URL(site.origin);

  const token = args.get("token") || process.env.BAIDU_TOKEN || "";
  const dryRun = args.has("dry-run");
  if (!token && !dryRun) {
    throw new Error("缺少准入密钥：在 .env.local 写 BAIDU_TOKEN=...，或传 --token=...");
  }

  const file = args.get("file");
  const useLocal = args.has("local");
  const sitemapSource = args.get("sitemap") || `${site.origin}/sitemap.xml`;

  let lines;
  let sourceLabel;
  try {
    if (file) {
      sourceLabel = `文件 ${file}`;
      lines = (await readFile(resolve(ROOT, file), "utf8")).split(/\r?\n/);
    } else if (useLocal) {
      const local = await readLocalSitemap();
      sourceLabel = `本地构建产物 ${local.path}`;
      lines = extractLocs(local.text);
    } else {
      sourceLabel = sitemapSource;
      const fetched = await readSource(sitemapSource);
      lines = extractLocs(fetched.text);
      if (lines.length === 0) {
        throw new Error(
          `${sitemapSource} 返回的是 ${fetched.contentType}，里面没有 <loc>。\n` +
            "请确认官网已发布，且 sitemap.xml 已上传到站点根目录。",
        );
      }
    }
  } catch (error) {
    throw new Error(
      `读取 URL 失败：${error.message}\n` +
        "上线前可先用本地产物自测：pnpm seo:push:dry -- --local",
    );
  }

  const accepted = [];
  const seen = new Set();
  const invalid = [];
  const offsite = [];

  for (const raw of lines) {
    const value = raw.trim();
    if (!value || value.startsWith("#")) continue;
    const result = normalizeUrl(value, site);
    if (result.kind === "invalid") {
      invalid.push(value);
      continue;
    }
    if (result.kind === "not_same_site") {
      offsite.push(result.url);
      continue;
    }
    if (seen.has(result.url)) continue;
    seen.add(result.url);
    accepted.push(result.url);
  }

  const limit = Number.parseInt(args.get("limit") || "", 10);
  const target =
    Number.isFinite(limit) && limit > 0 ? accepted.slice(0, limit) : accepted;

  console.log(`站点：${site.origin}`);
  console.log(`来源：${sourceLabel}`);
  console.log(
    `待推送：${target.length} 条（去重后 ${accepted.length} 条），` +
      `跳过非本站 ${offsite.length} 条、非法 ${invalid.length} 条`,
  );

  if (invalid.length > 0) {
    console.log("\n非法 URL：");
    for (const url of invalid.slice(0, 20)) console.log(`  - ${url}`);
  }
  if (offsite.length > 0) {
    console.log("\n非本站 URL（不会提交）：");
    for (const url of offsite.slice(0, 20)) console.log(`  - ${url}`);
  }

  if (target.length === 0) {
    console.warn("\n没有可推送的 URL。");
    process.exitCode = 1;
    return;
  }

  if (dryRun) {
    console.log("\n待推送列表（--dry-run，未发送请求）：");
    for (const url of target) console.log(`  ${url}`);
    return;
  }

  let success = 0;
  let remain = null;
  let failedBatches = 0;
  const batches = Math.ceil(target.length / MAX_BATCH);

  for (let offset = 0, index = 1; offset < target.length; offset += MAX_BATCH, index += 1) {
    const batch = target.slice(offset, offset + MAX_BATCH);
    console.log(`\n[${index}/${batches}] 提交 ${batch.length} 条…`);

    try {
      const data = await pushBatch(batch, { site, token });
      success += data.success;
      remain = typeof data.remain === "number" ? data.remain : remain;

      const notSame = data.not_same_site ?? [];
      const notValid = data.not_valid ?? [];
      console.log(`  成功 ${data.success} 条，今日剩余 ${data.remain ?? "未知"} 条`);

      if (notSame.length > 0) {
        console.log(`  not_same_site ${notSame.length} 条：`);
        for (const url of notSame.slice(0, 20)) console.log(`    - ${url}`);
      }
      if (notValid.length > 0) {
        console.log(`  not_valid ${notValid.length} 条：`);
        for (const url of notValid.slice(0, 20)) console.log(`    - ${url}`);
      }
    } catch (error) {
      failedBatches += 1;
      console.error(`  失败：${error.message}`);
    }

    if (remain === 0) {
      console.log("\n今日配额已用完，剩余链接本次不再提交。");
      break;
    }
  }

  console.log(`\n合计：成功 ${success}/${target.length} 条，今日剩余 ${remain ?? "未知"} 条`);
  if (failedBatches > 0 || success < target.length) process.exitCode = 1;
}

main().catch((error) => {
  console.error(`\n错误：${error.message}`);
  process.exitCode = 1;
});
