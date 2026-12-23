import { DialogHost } from "@/platform/macos/DialogHost";
import { macMenu, nativeReady, onMac } from "@/platform/macos/bridge";
import { previewAttachment } from "@/platform/macos/files";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { FolderOpen, Maximize2, X } from "@/components/icons";
import { opsApi } from "@/api/ops-api";
import { Tooltip } from "@/components/ui/tooltip";
import { formatSize } from "@/lib/format";
import { attachmentFile, attachmentMedia } from "./attachments/payload";
import { FileKindIcon } from "./FileKindIcon";
import { EC } from "./theme";

export interface SentAttachmentView {
  id: string;
  name: string;
  size: number;
  path?: string;
  remotePath?: string;
  uploadState?: "local" | "uploading" | "uploaded" | "deployed" | "cleaned";
  stagedCleaned?: boolean;
  integrity?: "verified" | "size-only" | "unverified" | "failed";
  text?: string;
  mediaKind?: "image" | "video";
  mimeType?: string;
  mediaWidth?: number;
  mediaHeight?: number;
  durationSec?: number;
  previewDataUrl?: string;
  fullDataUrl?: string;
}

function isAbsoluteLocalPath(path?: string): path is string {
  if (!path) return false;
  const trimmed = path.trim();
  // Windows 盘符路径（C:\... 或 C:/...）或 UNC 路径（\\server\...）或 macOS/Linux 根路径
  return /^[a-zA-Z]:[\\/]/.test(trimmed) || trimmed.startsWith("\\\\") || trimmed.startsWith("/");
}

function parentDirOf(remotePath: string): string {
  const idx = remotePath.lastIndexOf("/");
  return idx > 0 ? remotePath.slice(0, idx) : "/";
}

function ImageLightbox({
  src,
  alt,
  onClose,
}: {
  src: string;
  alt: string;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [scale, setScale] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const dragRef = useRef<{ startX: number; startY: number; baseX: number; baseY: number } | null>(
    null,
  );

  const clampScale = (next: number) => Math.min(5, Math.max(0.25, Math.round(next * 100) / 100));

  const zoomBy = (delta: number) => {
    setScale((prev) => {
      const next = clampScale(prev + delta);
      if (next <= 1) setOffset({ x: 0, y: 0 });
      return next;
    });
  };

  const resetZoom = () => {
    setScale(1);
    setOffset({ x: 0, y: 0 });
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      } else if (event.key === "+" || event.key === "=") {
        event.preventDefault();
        zoomBy(0.25);
      } else if (event.key === "-") {
        event.preventDefault();
        zoomBy(-0.25);
      } else if (event.key === "0") {
        event.preventDefault();
        resetZoom();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return createPortal(
    <DialogHost dismiss={onClose} unwrapped>
    <div
      role="dialog"
      aria-modal="true"
      aria-label={alt}
      className={onMac() ? "relative flex h-[90vh] w-[92vw] items-center justify-center overflow-hidden select-none" : "fixed inset-0 z-[1000] flex items-center justify-center bg-black/75 backdrop-blur-xs select-none"}
      onClick={onClose}
      onWheel={(event) => {
        event.preventDefault();
        zoomBy(event.deltaY < 0 ? 0.2 : -0.2);
      }}
    >
      <div
        className="relative flex max-h-[90vh] max-w-[92vw] items-center justify-center"
        onClick={(event) => event.stopPropagation()}
      >
        <img
          src={src}
          alt={alt}
          draggable={false}
          onDoubleClick={() => {
            if (scale > 1) resetZoom();
            else setScale(2);
          }}
          onPointerDown={(event) => {
            if (scale <= 1) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            dragRef.current = {
              startX: event.clientX,
              startY: event.clientY,
              baseX: offset.x,
              baseY: offset.y,
            };
          }}
          onPointerMove={(event) => {
            if (!dragRef.current) return;
            setOffset({
              x: dragRef.current.baseX + (event.clientX - dragRef.current.startX),
              y: dragRef.current.baseY + (event.clientY - dragRef.current.startY),
            });
          }}
          onPointerUp={() => {
            dragRef.current = null;
          }}
          className="max-h-[84vh] max-w-[88vw] rounded-lg object-contain transition-transform duration-100"
          style={{
            transform: `translate3d(${offset.x}px, ${offset.y}px, 0) scale(${scale})`,
            cursor: scale > 1 ? "grab" : "zoom-in",
          }}
        />
      </div>

      {/* 底部缩放工具条 */}
      <div
        className={onMac() ? "absolute bottom-6 left-1/2 flex -translate-x-1/2 items-center gap-1" : "fixed bottom-6 left-1/2 z-[1001] flex -translate-x-1/2 items-center gap-1 rounded-full border border-white/15 bg-black/70 px-2 py-1 text-12 text-white shadow-lg backdrop-blur-md"}
        onClick={(event) => event.stopPropagation()}
      >
        <button
          type="button"
          onClick={() => zoomBy(-0.25)}
          aria-label={t("缩小")}
          className="grid h-7 w-7 cursor-pointer place-items-center rounded-full hover:bg-white/15"
        >
          −
        </button>
        <button
          type="button"
          onClick={resetZoom}
          title={t("重置缩放")}
          className="min-w-[48px] cursor-pointer rounded-full px-1.5 py-0.5 text-center text-11 tabular-nums hover:bg-white/15"
        >
          {Math.round(scale * 100)}%
        </button>
        <button
          type="button"
          onClick={() => zoomBy(0.25)}
          aria-label={t("放大")}
          className="grid h-7 w-7 cursor-pointer place-items-center rounded-full hover:bg-white/15"
        >
          +
        </button>
        <span className="mx-0.5 h-3.5 w-px bg-white/20" aria-hidden="true" />
        <button
          type="button"
          onClick={onClose}
          aria-label={t("关闭")}
          className="grid h-7 w-7 cursor-pointer place-items-center rounded-full hover:bg-white/15"
        >
          <X size={14} />
        </button>
      </div>
    </div>
    </DialogHost>,
    document.body,
  );
}

export function SentAttachmentItem({
  item,
  onOpenRemoteDir,
}: {
  item: SentAttachmentView;
  onOpenRemoteDir?: (dirPath: string) => void;
}) {
  const { t } = useTranslation();
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [objectUrl, setObjectUrl] = useState<string | null>(null);

  const cachedMediaUrl = attachmentMedia(item.id)?.imageDataUrl;
  const thumbSrc = cachedMediaUrl ?? item.fullDataUrl ?? item.previewDataUrl;
  const fallbackFullSrc = cachedMediaUrl ?? item.fullDataUrl ?? item.previewDataUrl;
  const fullSrc = objectUrl ?? fallbackFullSrc;
  const isImageLike = Boolean(thumbSrc || attachmentFile(item.id) && item.mediaKind === "image");

  // 打开大图预览时优先用内存中的原始 File 句柄生成无损 ObjectURL，关闭后立即释放。
  useEffect(() => {
    if (!lightboxOpen) {
      setObjectUrl(null);
      return;
    }
    const file = attachmentFile(item.id);
    if (!file || typeof URL === "undefined" || typeof URL.createObjectURL !== "function") {
      setObjectUrl(null);
      return;
    }
    const url = URL.createObjectURL(file);
    setObjectUrl(url);
    return () => {
      URL.revokeObjectURL(url);
    };
  }, [lightboxOpen, item.id]);
  const uploaded = item.uploadState === "uploaded" || item.uploadState === "deployed";
  const rawPreview = item.text?.trim();
  const previewText = rawPreview
    ? rawPreview.length > 1600
      ? `${rawPreview.slice(0, 1600)}…`
      : rawPreview
    : "";

  const canRevealLocal = isAbsoluteLocalPath(item.path) || Boolean(fallbackFullSrc);
  const canRevealRemote = Boolean(item.remotePath && onOpenRemoteDir);
  const canReveal = canRevealLocal || canRevealRemote;

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenu(null);
    };
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("scroll", close, true);
    };
  }, [menu]);

  const handleRevealLocation = () => {
    setMenu(null);
    if (isAbsoluteLocalPath(item.path)) {
      void opsApi.revealInFolder(item.path).catch(() => {
        if (fallbackFullSrc) {
          void opsApi.revealAttachmentData(item.name, fallbackFullSrc).catch(() => undefined);
        }
      });
      return;
    }
    if (fallbackFullSrc) {
      void opsApi.revealAttachmentData(item.name, fallbackFullSrc).catch(() => undefined);
      return;
    }
    if (item.remotePath && onOpenRemoteDir) {
      onOpenRemoteDir(parentDirOf(item.remotePath));
    }
  };

  const quickLook = (event: React.KeyboardEvent) => {
    if (event.key !== " " || !nativeReady() || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) void previewAttachment(item.name, attachmentFile(item.id), fallbackFullSrc)
      .then(ok => { if (!ok && isImageLike) setLightboxOpen(true); });
  };

  const handleContextMenu = (event: React.MouseEvent) => {
    if (!canReveal && !isImageLike) return;
    event.preventDefault();
    event.stopPropagation();
    const x = Math.min(event.clientX, window.innerWidth - 180);
    const y = Math.min(event.clientY, window.innerHeight - 96);
    const fallback = () => setMenu({ x: Math.max(8, x), y: Math.max(8, y) });
    if (nativeReady()) {
      void macMenu([
        ...(isImageLike ? [{ label: t("预览大图"), symbol: "photo", onSelect: () => setLightboxOpen(true) }] : []),
        ...(canReveal ? [{ label: t("打开文件所在位置"), symbol: "folder", onSelect: handleRevealLocation }] : []),
      ], { x: event.clientX, y: event.clientY }).then(ok => { if (!ok) fallback(); });
    } else fallback();
  };

  const contextMenu =
    menu &&
    createPortal(
      <div
        role="menu"
        className="fixed z-[950] min-w-[164px] rounded-xl border border-line-strong/80 bg-overlay p-1 shadow-lg backdrop-blur-md"
        style={{ left: menu.x, top: menu.y }}
        onPointerDown={(event) => event.stopPropagation()}
      >
        {isImageLike && (
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setMenu(null);
              setLightboxOpen(true);
            }}
            className="flex w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-12 text-fg transition-colors hover:bg-surface-hover"
          >
            <Maximize2 size={13} className="shrink-0 text-fg-muted" />
            <span>{t("预览大图")}</span>
          </button>
        )}
        {canReveal && (
          <button
            type="button"
            role="menuitem"
            onClick={handleRevealLocation}
            className="flex w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-12 text-fg transition-colors hover:bg-surface-hover"
          >
            <FolderOpen size={13} className="shrink-0 text-fg-muted" />
            <span>{t("打开文件所在位置")}</span>
          </button>
        )}
      </div>,
      document.body,
    );

  if (isImageLike && thumbSrc) {
    return (
      <>
        <button
          type="button"
          onClick={() => setLightboxOpen(true)}
          onKeyDown={quickLook}
          onContextMenu={handleContextMenu}
          aria-label={item.name}
          className="group/img relative block cursor-zoom-in overflow-hidden rounded-xl border-0 bg-transparent p-0 focus-visible:outline-2 focus-visible:outline-accent"
        >
          <img
            src={thumbSrc}
            alt={item.name}
            draggable={false}
            className="block max-h-[240px] max-w-[300px] min-h-[72px] rounded-xl bg-transparent object-contain transition-opacity duration-150 group-hover/img:opacity-95"
          />
          {item.mediaKind === "video" && (
            <span className="pointer-events-none absolute inset-0 grid place-items-center bg-black/25 text-base text-white">
              ▶
            </span>
          )}
        </button>
        {lightboxOpen && fullSrc && (
          <ImageLightbox src={fullSrc} alt={item.name} onClose={() => setLightboxOpen(false)} />
        )}
        {contextMenu}
      </>
    );
  }

  const filePill = (
    <span
      tabIndex={onMac() ? 0 : undefined}
      onKeyDown={quickLook}
      onContextMenu={handleContextMenu}
      className="flex max-w-[240px] items-center gap-1.5 rounded-full px-2.5 py-1 text-11"
      style={{
        background: EC.surfaceRaised,
        border: `1px solid ${EC.border}`,
        color: EC.fg,
      }}
      title={previewText ? undefined : (item.remotePath ?? item.path ?? item.name)}
    >
      <FileKindIcon name={item.name} size={13} />
      <span className="truncate">{item.name}</span>
      <span className="shrink-0" style={{ color: EC.fgSubtle }}>
        {formatSize(item.size)}
      </span>
      {uploaded && (
        <span className="shrink-0" style={{ color: EC.accent }}>
          {t("已上传")}
        </span>
      )}
      {(item.uploadState === "cleaned" || item.stagedCleaned) && (
        <span className="shrink-0 text-fg-subtle">{t("暂存已清理")}</span>
      )}
    </span>
  );

  return (
    <>
      {previewText ? (
        <Tooltip
          label={<span className="extreme-context-tooltip-text">{previewText}</span>}
          className="extreme-context-tooltip"
        >
          {filePill}
        </Tooltip>
      ) : (
        filePill
      )}
      {contextMenu}
    </>
  );
}
