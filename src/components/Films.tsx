import { useEffect, useRef, useState } from "react";
import { useI18n } from "../i18n";
import { routePath } from "../lib/route";
import { ArrowUpRightIcon, CloseIcon, PlayIcon } from "./icons";

export type FeatureFilm = "ops-60" | "ops-150";
export type Launch = (film: FeatureFilm, seconds?: number) => void;
const chapters = [
  [0, "连接服务器，选好模型", "Choose a server and model"],
  [8, "引用文件，直接提问", "Ask with files attached"],
  [28, "核对服务与命令输出", "Inspect services and output"],
  [46, "切换终端、文件和浏览器", "Terminal, files and browser"],
  [64, "并行排查，随时补充要求", "Guide parallel tasks"],
  [84, "排查 504，审批变更并复测", "Review a fix and retest"],
  [138, "记忆、工具与设置", "Memory, tools and settings"],
] as const;
const time = (s: number) =>
  String(Math.floor(s / 60)).padStart(2, "0") + ":" + String(Math.floor(s % 60)).padStart(2, "0");

export function useFilm() {
  const { lang } = useI18n();
  const [request, set] = useState<{ film: FeatureFilm; seconds: number }>();
  const launch: Launch = (film, seconds = 0) => set({ film, seconds });
  return {
    launch,
    player: request && <Cinema {...request} cn={lang === "zh"} close={() => set(undefined)} />,
  };
}

function Cinema({
  film,
  seconds,
  cn,
  close,
}: {
  film: FeatureFilm;
  seconds: number;
  cn: boolean;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [current, setTime] = useState(seconds);
  const long = film === "ops-150";
  const activeChapter = chapters.filter(([start]) => current >= start).length - 1;
  const title = long
    ? cn
      ? "超能模式实操"
      : "Extreme Mode walkthrough"
    : cn
      ? "一分钟排查订单导出超时"
      : "Diagnosing a timeout in one minute";
  useEffect(() => {
    const el = dialog.current!,
      clip = video.current!;
    el.showModal();
    const previous = document.documentElement.style.overflow;
    document.documentElement.style.overflow = "hidden";
    const onCancel = (event: Event) => {
      event.preventDefault();
      close();
    };
    el.addEventListener("cancel", onCancel);
    void clip.play().catch(() => {
      /* Native play controls remain available. */
    });
    return () => {
      el.removeEventListener("cancel", onCancel);
      clip.pause();
      el.close();
      document.documentElement.style.overflow = previous;
    };
  }, []);
  // Measure the chapter strip only after showModal() makes it visible.
  useEffect(() => {
    const active = dialog.current?.querySelector<HTMLElement>('.seek button[aria-pressed="true"]');
    if (!active) return;
    const track = active.parentElement!;
    const center = () => {
      const offset = active.getBoundingClientRect().left - track.getBoundingClientRect().left;
      track.scrollLeft += offset + (active.offsetWidth - track.clientWidth) / 2;
    };
    center();
    const observer = new ResizeObserver(center);
    observer.observe(track);
    return () => observer.disconnect();
  }, [activeChapter]);
  return (
    <dialog
      className="cinema"
      aria-label={title}
      ref={dialog}
      onClick={(e) => {
        if (e.target === dialog.current) close();
      }}
    >
      <div className="cinema-box">
        <div className="cinema-bar">
          <strong>{title}</strong>
          <span>{cn ? "示例数据" : "Sample data"}</span>
          <button aria-label={cn ? "关闭" : "Close"} onClick={close}>
            <CloseIcon width="22" />
          </button>
        </div>
        <video
          ref={video}
          controls
          playsInline
          preload="metadata"
          src={"/videos/" + film + ".mp4"}
          poster={"/assets/" + film + ".webp"}
          aria-label={title}
          onLoadedMetadata={(e) => {
            if (seconds) e.currentTarget.currentTime = seconds;
          }}
          onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
        />
        {long && (
          <div className="seek">
            {chapters.map(([s, zh, en], i) => (
              <button
                key={s}
                aria-pressed={i === activeChapter}
                onClick={() => {
                  const el = video.current!;
                  el.currentTime = s;
                  void el.play().catch(() => {});
                }}
              >
                {time(s)} {cn ? zh : en}
              </button>
            ))}
          </div>
        )}
      </div>
    </dialog>
  );
}

export function Tour({ launch }: { launch: Launch }) {
  const { lang } = useI18n(),
    cn = lang === "zh";
  return (
    <section id="extreme" className="section tour">
      <div className="container">
        <div className="split">
          <div>
            <span className="section-kicker">{cn ? "超能模式" : "Extreme Mode"}</span>
            <h2>{cn ? "从一句提问，到一次复测" : "From question to verified fix"}</h2>
          </div>
          <a className="inline-link" href={routePath(lang, "ai-ops")}>
            {cn ? "了解 AI 运维" : "Explore AI operations"}
            <ArrowUpRightIcon width="17" />
          </a>
        </div>
        <div className="film-grid">
          <button
            className="film-poster"
            onClick={() => launch("ops-150")}
            aria-label={cn ? "播放完整实操演示" : "Play full walkthrough"}
          >
            <img
              src="/assets/ops-s6.webp"
              loading="lazy"
              alt={cn ? "超能模式的对话、服务列表和详情" : "Extreme Mode chat and service details"}
              width="1200"
              height="675"
            />
            <span className="play-round">
              <PlayIcon width={28} />
            </span>
            <span className="duration">02:30</span>
          </button>
          <div className="film-chapters">
            {chapters.map(([s, zh, en]) => (
              <button key={s} onClick={() => launch("ops-150", s)}>
                <span>{time(s)}</span>
                {cn ? zh : en}
                <PlayIcon width={16} />
              </button>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
