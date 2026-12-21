import { useEffect, useRef, useState, type RefObject } from "react";
import { videoAsset } from "../lib/asset";
import { CloseIcon, MaximizeIcon, PauseIcon, PlayIcon } from "./icons";

export interface DemoVideoProps {
  /** 不含扩展名的视频文件名，例如 "bls-ops-demo" 或 "feature-ssh" */
  baseName: string;
  /** 可选：public/videos/ 下的封面图文件名（如 "bls-ops-demo-poster.jpg"） */
  posterName?: string;
  ariaLabel: string;
  /** 显示原生浏览器进度条控件（适合 54s 主演示视频） */
  controls?: boolean;
  /** 是否无缝循环 */
  loop?: boolean;
  /** 允许点击放大进入全屏灯箱预览 */
  expandable?: boolean;
  expandLabel?: string;
  closeLabel?: string;
  /** 外部可控的 video ref（用于章节时间跳转） */
  videoRef?: RefObject<HTMLVideoElement | null>;
  onTimeChange?: (seconds: number) => void;
  className?: string;
}

/**
 * 官网通用产品演示视频组件：
 * - 优先加载体积更小、全端硬件解码的 H.264 MP4，WebM (VP8) 作为备选源；
 * - 仅在进入视口时自动播放，离开视口自动暂停，降低 CPU 与带宽开销；
 * - 尊重系统 prefers-reduced-motion；SSR 构建期安全无副作用。
 */
export function DemoVideo({
  baseName,
  posterName,
  ariaLabel,
  controls = false,
  loop = true,
  expandable = false,
  expandLabel = "放大预览",
  closeLabel = "关闭",
  videoRef: externalRef,
  onTimeChange,
  className = "",
}: DemoVideoProps) {
  const internalRef = useRef<HTMLVideoElement | null>(null);
  const ref = externalRef ?? internalRef;
  const expanded = useRef<HTMLDialogElement>(null);
  const [paused, setPaused] = useState(true);
  const manualPause = useRef(false);
  const [lightboxOpen, setLightboxOpen] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (!el || lightboxOpen || typeof window === "undefined") return;

    const reduceMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (reduceMotion) {
      setPaused(true);
      return;
    }

    if (typeof IntersectionObserver === "undefined") {
      void el.play().catch(() => setPaused(true));
      return;
    }

    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && !manualPause.current) {
          void el
            .play()
            .then(() => setPaused(false))
            .catch(() => setPaused(true));
        } else {
          el.pause();
        }
      },
      { threshold: 0.22 },
    );

    observer.observe(el);
    return () => observer.disconnect();
  }, [baseName, ref, lightboxOpen]);

  useEffect(() => {
    if (!lightboxOpen) return;
    const modal = expanded.current!;
    const original = ref.current!;
    const enlarged = modal.querySelector("video")!;
    const position = original.currentTime;
    const prevOverflow = document.documentElement.style.overflow;
    document.documentElement.style.overflow = "hidden";
    original.pause();
    modal.showModal();
    enlarged.currentTime = position;
    return () => {
      if (enlarged.readyState > 0) original.currentTime = enlarged.currentTime;
      modal.close();
      document.documentElement.style.overflow = prevOverflow;
    };
  }, [lightboxOpen, ref]);
  useEffect(() => {
    manualPause.current = false;
  }, [baseName]);

  const togglePlay = () => {
    const el = ref.current;
    if (!el) return;
    manualPause.current = !el.paused;
    if (el.paused) {
      void el
        .play()
        .then(() => setPaused(false))
        .catch(() => undefined);
    } else {
      el.pause();
      setPaused(true);
    }
  };

  const mp4Src = videoAsset(`${baseName}.mp4`);
  const webmSrc = videoAsset(`${baseName}.webm`);
  const posterSrc = posterName ? videoAsset(posterName) : "/assets/" + baseName + ".webp";

  return (
    <>
      <div className={`video-frame ${className}`}>
        <video
          key={baseName}
          ref={ref}
          className="video-frame__media"
          poster={posterSrc}
          muted
          loop={loop}
          playsInline
          controls={controls}
          preload="none"
          width={1920}
          height={1080}
          aria-label={ariaLabel}
          onPlay={() => setPaused(false)}
          onPause={() => setPaused(true)}
          onTimeUpdate={(event) => onTimeChange?.(event.currentTarget.currentTime)}
        >
          <source src={mp4Src} type="video/mp4" />
          <source src={webmSrc} type="video/webm" />
        </video>

        {!controls && (
          <div className="video-frame__overlay">
            <button
              type="button"
              className="video-pill-btn"
              onClick={togglePlay}
              aria-label={paused ? "Play" : "Pause"}
            >
              {paused ? <PlayIcon width={14} height={14} /> : <PauseIcon width={14} height={14} />}
            </button>
            {expandable && (
              <button
                type="button"
                className="video-pill-btn"
                onClick={() => setLightboxOpen(true)}
                aria-label={expandLabel}
                title={expandLabel}
              >
                <MaximizeIcon width={14} height={14} />
              </button>
            )}
          </div>
        )}
      </div>

      {lightboxOpen && (
        <dialog
          ref={expanded}
          className="video-lightbox"
          onCancel={() => setLightboxOpen(false)}
          aria-modal="true"
          aria-label={ariaLabel}
          onClick={() => setLightboxOpen(false)}
        >
          <div className="video-lightbox__box" onClick={(e) => e.stopPropagation()}>
            <div className="video-lightbox__bar">
              <span className="video-lightbox__title">{ariaLabel}</span>
              <button
                type="button"
                className="video-pill-btn"
                onClick={() => setLightboxOpen(false)}
                aria-label={closeLabel}
              >
                <CloseIcon width={16} height={16} />
              </button>
            </div>
            <video
              className="video-lightbox__media"
              autoPlay
              muted
              loop
              playsInline
              controls
              width={1920}
              height={1080}
            >
              <source src={mp4Src} type="video/mp4" />
              <source src={webmSrc} type="video/webm" />
            </video>
          </div>
        </dialog>
      )}
    </>
  );
}
