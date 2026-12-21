import { useEffect, useState } from "react";
import { CURRENT_VERSION, DOWNLOAD, REPO } from "../data/content";

export type VisitorOs = "windows" | "mac" | "other";

export interface ReleaseAssetInfo {
  name: string;
  url: string;
  sizeBytes: number;
}

export interface LatestReleaseInfo {
  version: string;
  releaseUrl: string;
  windowsExe: ReleaseAssetInfo | null;
  windowsMsi: ReleaseAssetInfo | null;
  macDmg: ReleaseAssetInfo | null;
  live: boolean;
}

const API_URL = "https://api.github.com/repos/npcxl/BLS-OPS/releases/latest";
const CACHE_KEY = "bls_ops_latest_release_v1";
const CACHE_TTL_MS = 10 * 60 * 1000;

/**
 * 构建期与 SSR 默认快照（对应当前已核实的 GitHub Releases 产物）：
 * Windows .exe / .msi 已正式发布；macOS Universal .dmg 待 CI 签名打包通过后，
 * 客户端实时拉取 GitHub Releases 会自动识别并亮起直链，无需重编官网。
 */
export const FALLBACK_RELEASE: LatestReleaseInfo = {
  version: CURRENT_VERSION,
  releaseUrl: DOWNLOAD,
  windowsExe: {
    name: `Ops.Workbench_${CURRENT_VERSION}_x64-setup.exe`,
    url: `${REPO}/releases/download/v${CURRENT_VERSION}/Ops.Workbench_${CURRENT_VERSION}_x64-setup.exe`,
    sizeBytes: 0,
  },
  windowsMsi: {
    name: `Ops.Workbench_${CURRENT_VERSION}_x64_en-US.msi`,
    url: `${REPO}/releases/download/v${CURRENT_VERSION}/Ops.Workbench_${CURRENT_VERSION}_x64_en-US.msi`,
    sizeBytes: 0,
  },
  macDmg: null,
  live: false,
};

export function detectVisitorOs(): VisitorOs {
  if (typeof navigator === "undefined") return "windows";
  const platform =
    (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform ??
    navigator.platform ??
    "";
  const ua = `${platform} ${navigator.userAgent ?? ""}`.toLowerCase();
  if (ua.includes("mac") || ua.includes("darwin")) return "mac";
  if (ua.includes("win")) return "windows";
  return "other";
}

export function formatBytesMb(bytes: number): string {
  if (!bytes || bytes <= 0) return "";
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

interface RawGithubAsset {
  name?: string;
  browser_download_url?: string;
  size?: number;
}

interface RawGithubRelease {
  tag_name?: string;
  html_url?: string;
  assets?: RawGithubAsset[];
}

function parseRelease(raw: RawGithubRelease): LatestReleaseInfo | null {
  if (!raw || typeof raw.tag_name !== "string") return null;
  const version = raw.tag_name.replace(/^v/i, "").trim();
  if (!version) return null;
  const assets = Array.isArray(raw.assets) ? raw.assets : [];
  const pick = (predicate: (name: string) => boolean): ReleaseAssetInfo | null => {
    const found = assets.find(
      (item) =>
        typeof item.name === "string" &&
        typeof item.browser_download_url === "string" &&
        predicate(item.name.toLowerCase()),
    );
    if (!found || !found.name || !found.browser_download_url) return null;
    return {
      name: found.name,
      url: found.browser_download_url,
      sizeBytes: typeof found.size === "number" ? found.size : 0,
    };
  };

  const windowsExe = pick((name) => name.endsWith(".exe") && !name.endsWith(".sig"));
  const windowsMsi = pick((name) => name.endsWith(".msi") && !name.endsWith(".sig"));
  const macDmg =
    pick((name) => name.endsWith(".dmg") && name.includes("universal")) ??
    pick((name) => name.endsWith(".dmg") && !name.endsWith(".sig"));

  return {
    version,
    releaseUrl: typeof raw.html_url === "string" && raw.html_url ? raw.html_url : DOWNLOAD,
    windowsExe,
    windowsMsi,
    macDmg,
    live: true,
  };
}

let memoryCache: LatestReleaseInfo | null = null;
let inflight: Promise<LatestReleaseInfo | null> | null = null;

function readSessionCache(): LatestReleaseInfo | null {
  try {
    const raw = window.sessionStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as { at?: number; data?: LatestReleaseInfo };
    if (!parsed.at || !parsed.data || Date.now() - parsed.at > CACHE_TTL_MS) return null;
    return parsed.data;
  } catch {
    return null;
  }
}

function writeSessionCache(data: LatestReleaseInfo): void {
  try {
    window.sessionStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), data }));
  } catch {
    /* 隐私模式或配额不足时忽略缓存 */
  }
}

async function fetchLatestRelease(): Promise<LatestReleaseInfo | null> {
  if (memoryCache) return memoryCache;
  const cached = readSessionCache();
  if (cached) {
    memoryCache = cached;
    return cached;
  }
  if (!inflight) {
    inflight = fetch(API_URL, {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then((res) => (res.ok ? (res.json() as Promise<RawGithubRelease>) : null))
      .then((json) => {
        const parsed = json ? parseRelease(json) : null;
        if (parsed) {
          memoryCache = parsed;
          writeSessionCache(parsed);
        }
        return parsed;
      })
      .catch(() => null)
      .finally(() => {
        inflight = null;
      });
  }
  return inflight;
}

/**
 * 浏览器端非阻塞同步 GitHub 最新 Release 与访客系统，SSR 阶段保持确定性静态输出。
 */
export function useLatestRelease(): { release: LatestReleaseInfo; visitorOs: VisitorOs } {
  const [release, setRelease] = useState<LatestReleaseInfo>(FALLBACK_RELEASE);
  const [visitorOs, setVisitorOs] = useState<VisitorOs>("windows");

  useEffect(() => {
    setVisitorOs(detectVisitorOs());
    let active = true;
    void fetchLatestRelease().then((next) => {
      if (active && next) setRelease(next);
    });
    return () => {
      active = false;
    };
  }, []);

  return { release, visitorOs };
}
