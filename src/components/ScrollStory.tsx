import { useEffect, useRef, useState } from "react";
import { useI18n } from "../i18n";
import type { Launch } from "./Films";
import { ActivityIcon, ChevronDownIcon } from "./icons";
import { ScrollMist } from "./ScrollMist";
import { Preview, cases } from "./Preview";

// Fractions of the scroll distance, paired with seconds in the original one-minute film.
// Hold the chat frame at 13.5s while the service monitor slides into view.
const cues = [
  [0, 1.2],
  [0.04, 2.7],
  [0.16, 9.6],
  [0.23, 13.5],
  [0.34, 13.5],
  [0.45, 21.5],
  [0.5, 24],
  [0.6, 33],
  [0.68, 36.6],
  [0.78, 44],
  [0.88, 52],
  [0.92, 53],
  [0.98, 57.5],
  [1, 57.5],
];

function ramp(p: number, start: number, end: number) {
  return Math.min(1, Math.max(0, (p - start) / (end - start)));
}

function timeAt(progress: number) {
  const next = cues.findIndex(([p]) => p > progress);
  if (next < 1) return cues[cues.length - 1][1];
  const [from, t] = cues[next - 1];
  const [to, end] = cues[next];
  return t + ramp(progress, from, to) * (end - t);
}

function ServiceMonitor({ cn }: { cn: boolean }) {
  return (
    <div className="story-monitor">
      <div>
        <ActivityIcon width="20" />
        {cn ? "服务监控" : "Service monitor"}
      </div>
      <small>web-shanghai-01</small>
      <span>{cn ? "上游处理耗时" : "Upstream duration"}</span>
      <strong>23.02 s</strong>
      <svg viewBox="0 0 260 100" aria-hidden="true">
        <defs>
          <linearGradient id="monitor-fill" x2="0" y2="1">
            <stop stopColor="#397cff" stopOpacity=".28" />
            <stop offset="1" stopColor="#397cff" stopOpacity="0" />
          </linearGradient>
        </defs>
        <polygon points={cases[0].points + " 260,100 0,100"} fill="url(#monitor-fill)" />
        <polyline points={cases[0].points} fill="none" stroke="#397cff" strokeWidth="2" />
        <path d="M0 43H260" stroke="#c17714" strokeDasharray="4 3" />
      </svg>
      <code>GET /api/orders/export</code>
      <code>504 Gateway Timeout</code>
    </div>
  );
}

export function ScrollStory({ launch }: { launch: Launch }) {
  const cn = useI18n().lang === "zh";
  const rail = useRef<HTMLDivElement>(null);
  const pin = useRef<HTMLDivElement>(null);
  const clip = useRef<HTMLVideoElement>(null);
  const [failed, setFailed] = useState(false);
  const [playing, setPlaying] = useState(false);
  const enterDemo = useRef<() => void>(() => {});

  useEffect(() => {
    if (failed) return;
    const root = rail.current!,
      box = pin.current!,
      video = clip.current!;
    root.dataset.enhanced = "";
    const motion = matchMedia("(prefers-reduced-motion: no-preference) and (min-height: 530px)");
    let frame = 0,
      desired = 0,
      top = 0,
      distance = 0;
    let started = false,
      ready = false;
    // Coalesce seeks while the decoder is busy, including when scrolling backwards.
    function seek() {
      if (video.seeking || video.readyState < 1) return;
      if (Math.abs(video.currentTime - desired) > 1 / 24) video.currentTime = desired;
    }
    let shown = -1,
      previousTime = 0;
    function render(now: number) {
      frame = 0;
      const delta = top - root.getBoundingClientRect().top;
      const target = distance ? ramp(delta, 0, distance) : 0;
      const gap = Math.abs(shown - target);
      // Ease short wheel ticks without playing through the film on navigation or restore.
      if (gap > 0.16 || gap < 0.0005 || !distance || delta < -30 || delta > distance + 30) {
        shown = target;
      } else {
        const dt = Math.min(32, now - previousTime);
        shown += (target - shown) * (1 - Math.exp(-dt / 68));
        schedule();
      }
      previousTime = now;
      const p = shown;
      const zoom = ramp(delta, -310, 45) * (1 - ramp(p, 0.91, 1));
      const monitor = ramp(p, 0.225, 0.255) * (1 - ramp(p, 0.315, 0.345));
      const amount = ramp(p, 0, 0.035) * (1 - ramp(p, 0.97, 1));
      box.style.setProperty("--zoom", String(zoom));
      box.style.setProperty("--mist", String(ramp(p, 0, 0.28)));
      box.style.setProperty("--monitor", String(monitor));
      box.style.setProperty("--reel", String(amount));
      if (distance && window.scrollY > 0 && delta > -300 && delta < distance + 300 && !started) {
        started = true;
        video.preload = "auto";
        video.src = "/videos/ops-scroll.mp4";
      }
      desired = timeAt(p);
      if (video.readyState >= 2) ready = true;
      if (amount && started) seek();
      setPlaying(amount > 0 && ready);
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(render);
    }
    function measure() {
      distance = motion.matches ? root.offsetHeight - box.offsetHeight : 0;
      box.style.setProperty("--pin-height", box.offsetHeight + "px");
      top = parseFloat(getComputedStyle(box).top) || 0;
      const shift = Math.min(0, (window.innerHeight - top - box.offsetHeight) / 2);
      box.style.setProperty("--shift", shift + "px");
      schedule();
    }
    enterDemo.current = () => {
      window.scrollTo({
        top: window.scrollY + root.getBoundingClientRect().top - top + 0.12 * distance,
        behavior: "smooth",
      });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(root);
    observer.observe(box);
    video.addEventListener("loadedmetadata", seek);
    video.addEventListener("loadeddata", schedule);
    video.addEventListener("seeked", seek);
    video.addEventListener("seeked", schedule);
    motion.addEventListener("change", measure);
    window.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", measure);
    measure();
    return () => {
      delete root.dataset.enhanced;
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", measure);
      motion.removeEventListener("change", measure);
      video.removeEventListener("loadedmetadata", seek);
      video.removeEventListener("loadeddata", schedule);
      video.removeEventListener("seeked", seek);
      video.removeEventListener("seeked", schedule);
    };
  }, [failed]);

  return (
    <div className="story-rail" ref={rail} data-disabled={failed}>
      <button className="story-guide" onClick={() => enterDemo.current()}>
        {cn ? "向下滚动体验" : "Scroll to explore"}
        <ChevronDownIcon width={14} />
      </button>
      <div className="story-pin" ref={pin} data-playing={playing && !failed}>
        <div className="story-stage">
          <div inert={playing && !failed}>
            <Preview launch={launch} />
          </div>
          <div className="story-film" aria-hidden="true">
            <video ref={clip} muted playsInline preload="none" onError={() => setFailed(true)} />
            <ServiceMonitor cn={cn} />
          </div>
        </div>
        {!failed && <ScrollMist />}
      </div>
    </div>
  );
}
