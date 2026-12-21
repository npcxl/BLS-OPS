#!/usr/bin/env node
/**
 * IndexNow 推送：Bing / Yandex / Seznam / Naver 会立刻来抓，Google 不参与。
 *
 * 为什么还要做：新站进 Google 通常要等外链和抓取预算，而 Bing 往往几小时内收录；
 * Bing 收录之后，Google 发现新站也会快一些。
 *
 * 前提：`public/<key>.txt`（32 位十六进制）已随 dist 部署到站点根，
 * 否则提交会被判 key 无效（403）。
 *
 * 用法：
 *   pnpm seo:indexnow            # 抓线上 sitemap 并提交
 *   pnpm seo:indexnow --dry-run  # 只打印
 */
import { readdir, readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DEFAULT_SITE = "https://ops.xlcig.cn";
const API = "https://api.indexnow.org/indexnow";

/** 本地网络抖动（代理 reset / DNS 假 IP）很常见，读 sitemap 与密钥时重试两次。 */
async function fetchWithRetry(url, init, label) {
  let lastError;
  for (let attempt = 1; attempt <= 3; attempt += 1) {
    try {
      return await fetch(url, init);
    } catch (error) {
      lastError = error;
      if (attempt < 3) await new Promise((done) => setTimeout(done, 400 * attempt));
    }
  }
  throw new Error(`${label}失败：${lastError?.message || lastError}`);
}

const args = new Map(
  process.argv
    .slice(2)
    .filter((raw) => raw.startsWith("--"))
    .map((raw) => {
      const body = raw.slice(2);
      const eq = body.indexOf("=");
      return eq === -1 ? [body, "true"] : [body.slice(0, eq), body.slice(eq + 1)];
    }),
);

/** 项目里唯一的 32 位 hex 文本就是 IndexNow 密钥文件。 */
async function readKey() {
  if (process.env.INDEXNOW_KEY) return process.env.INDEXNOW_KEY;
  const dir = resolve(ROOT, "public");
  for (const name of await readdir(dir)) {
    if (!/^[0-9a-f]{32}\.txt$/.test(name)) continue;
    return (await readFile(resolve(dir, name), "utf8")).trim();
  }
  throw new Error("public/ 里找不到 IndexNow 密钥文件（<32位hex>.txt）");
}

async function main() {
  const site = new URL(args.get("site") || process.env.INDEXNOW_SITE || DEFAULT_SITE).origin;
  const sitemapUrl = `${site}/sitemap.xml`;

  const res = await fetchWithRetry(
    sitemapUrl,
    { signal: AbortSignal.timeout(20_000) },
    "读取 sitemap ",
  );
  if (!res.ok) throw new Error(`读不到 ${sitemapUrl}（HTTP ${res.status}）`);
  const xml = await res.text();
  const urls = [...xml.matchAll(/<loc>([\s\S]*?)<\/loc>/gi)].map((match) => match[1].trim());
  if (urls.length === 0) throw new Error(`${sitemapUrl} 里没有 <loc>`);

  const key = await readKey();
  const keyLocation = `${site}/${key}.txt`;

  const check = await fetchWithRetry(
    keyLocation,
    { signal: AbortSignal.timeout(15_000) },
    "读取密钥文件 ",
  );
  const text = check.ok ? (await check.text()).trim() : "";
  if (text !== key) {
    throw new Error(
      `密钥文件没有上线：${keyLocation} 返回 ${check.status}。\n` +
        "先把 dist（含该 .txt）上传到站点根目录，再执行本脚本。",
    );
  }

  console.log(`站点：${site}\n密钥：${keyLocation}\n提交：${urls.length} 条`);

  if (args.has("dry-run")) {
    for (const url of urls) console.log(`  ${url}`);
    return;
  }

  const submit = await fetch(API, {
    method: "POST",
    headers: { "Content-Type": "application/json; charset=utf-8" },
    body: JSON.stringify({ host: new URL(site).host, key, keyLocation, urlList: urls }),
    signal: AbortSignal.timeout(20_000),
  });

  const accepted = submit.status === 200 || submit.status === 202;
  console.log(`IndexNow 响应：HTTP ${submit.status}${accepted ? "" : ` ${await submit.text()}`}`);
  console.log(accepted ? "已接受，Bing / Yandex 通常几分钟到几小时内抓取。" : "提交被拒绝。");
  if (!accepted) process.exitCode = 1;
}

main().catch((error) => {
  console.error(`\n错误：${error.message}`);
  process.exitCode = 1;
});
