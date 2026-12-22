export type MediaKind = "image" | "video";

export interface VideoFrameSample {
  timestamp: string;
  dataUrl: string;
}

export interface AttachmentMediaPayload {
  kind: MediaKind;
  mimeType: string;
  width?: number;
  height?: number;
  durationSec?: number;
  /** Compact thumbnail suitable for UI pills and history snapshots. */
  previewDataUrl?: string;
  /** Normalized image data URL sent to vision-capable models. */
  imageDataUrl?: string;
  /** Chronological keyframes extracted from a video for image-only fallback models. */
  videoFrames?: VideoFrameSample[];
}

const IMAGE_EXT = /\.(png|jpe?g|webp|gif|bmp|avif|ico)$/i;
const VIDEO_EXT = /\.(mp4|mov|webm|mkv|avi|m4v)$/i;

const EXT_MIME: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  webp: "image/webp",
  gif: "image/gif",
  bmp: "image/bmp",
  avif: "image/avif",
  ico: "image/x-icon",
  mp4: "video/mp4",
  m4v: "video/mp4",
  mov: "video/quicktime",
  webm: "video/webm",
  mkv: "video/x-matroska",
  avi: "video/x-msvideo",
};

/** Max file size for encoding a native video inline as a data URL (10 MiB). */
export const MAX_INLINE_VIDEO_BYTES = 10 * 1024 * 1024;
/** Longest edge limit when normalizing an image for LLM vision input. */
const MAX_AI_IMAGE_EDGE = 1600;
const MAX_THUMB_EDGE = 640;
const MAX_FRAME_EDGE = 960;
const VIDEO_FRAME_COUNT = 5;
const MEDIA_PROBE_TIMEOUT_MS = 3500;

export function detectMediaKind(name: string, mimeType?: string): MediaKind | null {
  const mime = (mimeType ?? "").toLowerCase();
  if (mime.startsWith("image/") && mime !== "image/svg+xml") {
    return "image";
  }
  if (mime.startsWith("video/")) {
    return "video";
  }
  if (IMAGE_EXT.test(name)) {
    return "image";
  }
  if (VIDEO_EXT.test(name)) {
    return "video";
  }
  return null;
}

export function inferMimeType(name: string, explicit?: string): string {
  const trimmed = explicit?.trim();
  if (trimmed) {
    return trimmed;
  }
  const ext = name.split(".").pop()?.toLowerCase() ?? "";
  return EXT_MIME[ext] ?? "application/octet-stream";
}

export function formatMediaDuration(seconds?: number): string {
  if (!Number.isFinite(seconds) || seconds === undefined || seconds < 0) {
    return "";
  }
  const whole = Math.round(seconds);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

export function fileToDataUrl(blob: Blob, fallbackMime: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      if (!result) {
        reject(new Error("Empty data URL"));
        return;
      }
      // Some WebViews emit `data:application/octet-stream;base64,...` when Blob MIME is empty.
      if (result.startsWith("data:;base64,") || result.startsWith("data:application/octet-stream;base64,")) {
        const comma = result.indexOf(",");
        resolve(`data:${fallbackMime};base64,${result.slice(comma + 1)}`);
        return;
      }
      resolve(result);
    };
    reader.onerror = () => reject(reader.error ?? new Error("FileReader error"));
    reader.readAsDataURL(blob);
  });
}

function fitDimensions(width: number, height: number, maxEdge: number): { width: number; height: number } {
  if (width <= 0 || height <= 0) {
    return { width: maxEdge, height: maxEdge };
  }
  const longest = Math.max(width, height);
  if (longest <= maxEdge) {
    return { width, height };
  }
  const scale = maxEdge / longest;
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}

function renderScaledCanvas(
  source: CanvasImageSource,
  srcWidth: number,
  srcHeight: number,
  maxEdge: number,
  mime: string,
  quality: number,
  stamp?: string,
): string | undefined {
  if (typeof document === "undefined") {
    return undefined;
  }
  const { width, height } = fitDimensions(srcWidth, srcHeight, maxEdge);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    return undefined;
  }
  ctx.drawImage(source, 0, 0, width, height);
  if (stamp) {
    const padX = 8;
    ctx.font = "600 12px ui-monospace, SFMono-Regular, Menlo, monospace";
    const textW = ctx.measureText(stamp).width;
    ctx.fillStyle = "rgba(0, 0, 0, 0.68)";
    ctx.fillRect(8, 8, textW + padX * 2, 22);
    ctx.fillStyle = "#ffffff";
    ctx.fillText(stamp, 8 + padX, 8 + 15);
  }
  try {
    const url = canvas.toDataURL(mime, quality);
    return url.startsWith("data:image/") ? url : undefined;
  } catch {
    return undefined;
  }
}

function loadHtmlImage(url: string): Promise<HTMLImageElement | null> {
  if (typeof Image === "undefined") {
    return Promise.resolve(null);
  }
  return new Promise((resolve) => {
    const img = new Image();
    const timer = window.setTimeout(() => {
      cleanup();
      resolve(null);
    }, MEDIA_PROBE_TIMEOUT_MS);
    const cleanup = () => {
      window.clearTimeout(timer);
      img.onload = null;
      img.onerror = null;
    };
    img.onload = () => {
      cleanup();
      resolve(img);
    };
    img.onerror = () => {
      cleanup();
      resolve(null);
    };
    img.src = url;
  });
}

export async function extractImageMedia(file: File): Promise<AttachmentMediaPayload> {
  const mimeType = inferMimeType(file.name, file.type);
  const rawUrl = await fileToDataUrl(file, mimeType);
  const objectUrl = typeof URL !== "undefined" && typeof URL.createObjectURL === "function"
    ? URL.createObjectURL(file)
    : rawUrl;
  try {
    const img = await loadHtmlImage(objectUrl);
    if (!img || !img.naturalWidth || !img.naturalHeight) {
      return {
        kind: "image",
        mimeType,
        previewDataUrl: file.size <= 128 * 1024 ? rawUrl : undefined,
        imageDataUrl: rawUrl,
      };
    }
    const width = img.naturalWidth;
    const height = img.naturalHeight;
    const previewDataUrl = renderScaledCanvas(img, width, height, MAX_THUMB_EDGE, "image/jpeg", 0.85) ?? rawUrl;
    const needsResize =
      Math.max(width, height) > MAX_AI_IMAGE_EDGE || file.size > 1.5 * 1024 * 1024;
    const keepOriginal = !needsResize && mimeType !== "image/bmp";
    const imageDataUrl = keepOriginal
      ? rawUrl
      : renderScaledCanvas(
          img,
          width,
          height,
          MAX_AI_IMAGE_EDGE,
          mimeType === "image/png" && file.size <= 1024 * 1024 ? "image/png" : "image/jpeg",
          0.86,
        ) ?? rawUrl;
    return {
      kind: "image",
      mimeType,
      width,
      height,
      previewDataUrl,
      imageDataUrl,
    };
  } finally {
    if (objectUrl !== rawUrl && typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") {
      URL.revokeObjectURL(objectUrl);
    }
  }
}

function seekVideo(video: HTMLVideoElement, timeSec: number): Promise<boolean> {
  return new Promise((resolve) => {
    let settled = false;
    const done = (ok: boolean) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      video.removeEventListener("seeked", onSeeked);
      video.removeEventListener("error", onError);
      resolve(ok);
    };
    const onSeeked = () => done(true);
    const onError = () => done(false);
    const timer = window.setTimeout(() => done(false), 1200);
    video.addEventListener("seeked", onSeeked, { once: true });
    video.addEventListener("error", onError, { once: true });
    try {
      video.currentTime = timeSec;
    } catch {
      done(false);
    }
  });
}

export async function extractVideoMedia(file: File): Promise<AttachmentMediaPayload> {
  const mimeType = inferMimeType(file.name, file.type);
  if (
    typeof document === "undefined" ||
    typeof URL === "undefined" ||
    typeof URL.createObjectURL !== "function"
  ) {
    return { kind: "video", mimeType, videoFrames: [] };
  }
  const objectUrl = URL.createObjectURL(file);
  const video = document.createElement("video");
  video.preload = "auto";
  video.muted = true;
  video.playsInline = true;
  video.src = objectUrl;

  try {
    const loaded = await new Promise<boolean>((resolve) => {
      let settled = false;
      const done = (ok: boolean) => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        video.removeEventListener("loadeddata", onReady);
        video.removeEventListener("loadedmetadata", onMeta);
        video.removeEventListener("error", onErr);
        resolve(ok);
      };
      const onReady = () => done(true);
      const onMeta = () => {
        if (video.readyState >= 2) done(true);
      };
      const onErr = () => done(false);
      const timer = window.setTimeout(() => done(video.readyState >= 1), MEDIA_PROBE_TIMEOUT_MS);
      video.addEventListener("loadeddata", onReady, { once: true });
      video.addEventListener("loadedmetadata", onMeta);
      video.addEventListener("error", onErr, { once: true });
    });

    const width = video.videoWidth || undefined;
    const height = video.videoHeight || undefined;
    const durationSec =
      Number.isFinite(video.duration) && video.duration > 0 ? video.duration : undefined;

    if (!loaded || !width || !height) {
      return { kind: "video", mimeType, width, height, durationSec, videoFrames: [] };
    }

    const sampleTimes =
      durationSec && durationSec > 0.4
        ? Array.from({ length: VIDEO_FRAME_COUNT }, (_, idx) => {
            const fraction = (idx + 0.5) / VIDEO_FRAME_COUNT;
            return Math.min(durationSec - 0.05, Math.max(0.05, durationSec * fraction));
          })
        : [0];

    const videoFrames: VideoFrameSample[] = [];
    let previewDataUrl: string | undefined;
    for (const time of sampleTimes) {
      const ok = time === 0 && video.readyState >= 2 ? true : await seekVideo(video, time);
      if (!ok) continue;
      const timestamp = formatMediaDuration(time) || "0:00";
      const dataUrl = renderScaledCanvas(
        video,
        width,
        height,
        MAX_FRAME_EDGE,
        "image/jpeg",
        0.76,
        `Frame @ ${timestamp}`,
      );
      if (dataUrl) {
        videoFrames.push({ timestamp, dataUrl });
        if (!previewDataUrl) {
          previewDataUrl = renderScaledCanvas(video, width, height, MAX_THUMB_EDGE, "image/jpeg", 0.72) ?? dataUrl;
        }
      }
    }

    return {
      kind: "video",
      mimeType,
      width,
      height,
      durationSec,
      previewDataUrl,
      videoFrames,
    };
  } finally {
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(objectUrl);
  }
}
