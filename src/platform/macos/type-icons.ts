import { useEffect, useState } from "react";
import { nativeReady, request } from "./bridge";

const cache = new Map<string, string>();
const pending = new Map<string, Set<(url: string) => void>>();
const queued = new Set<string>();
let loading = false;

export function iconKey(kind: string, name: string) {
  if (kind === "directory") return "folder";
  if (kind !== "file") return "";
  const dot = name.lastIndexOf(".");
  const ext = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
  return /^[a-z0-9_+-]{1,16}$/.test(ext) ? "ext:" + ext : "generic";
}

async function flush() {
  if (loading) return;
  loading = true;
  try {
    while (queued.size) {
      const keys = [...queued].slice(0, 24);
      keys.forEach(key => queued.delete(key));
      const result = await request("typeIcons", { keys });
      let images: Record<string, string> = {};
      try { images = JSON.parse(result || "{}"); } catch { /* Keep the bundled fallback. */ }
      for (const key of keys) {
        const png = images?.[key];
        if (png && typeof png === "string") {
          const url = "data:image/png;base64," + png;
          if (cache.size >= 256) cache.delete(cache.keys().next().value!);
          cache.set(key, url);
          pending.get(key)?.forEach(receive => receive(url));
        }
        pending.delete(key);
      }
    }
  } finally {
    loading = false;
  }
}

const brands = new Set(["docker", "nginx", "systemd", "git", "folder-git", "folder-github", "folder-docker", "folder-nginx"]);
export function useTypeIcon(kind: string, name: string, icon = "") {
  const key = nativeReady() && !brands.has(icon) ? iconKey(kind, name) : "";
  const [resolved, setResolved] = useState<{ key: string; url: string }>();
  useEffect(() => {
    if (!key || cache.has(key)) return;
    let listeners = pending.get(key);
    if (!listeners) {
      pending.set(key, listeners = new Set());
      queued.add(key);
      if (queued.size === 1) queueMicrotask(flush);
    }
    const receive = (url: string) => setResolved({ key, url });
    listeners.add(receive);
    return () => { listeners.delete(receive); };
  }, [key]);
  return key && (cache.get(key) ?? (resolved?.key === key ? resolved.url : undefined));
}
