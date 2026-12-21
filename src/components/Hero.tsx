import { useI18n } from "../i18n";
import { useLatestRelease } from "../lib/release";
import { AppleIcon, WindowsIcon, PlayIcon } from "./icons";
import type { Launch } from "./Films";
import { HomeBackdrop } from "./HomeBackdrop";
import { ScrollStory } from "./ScrollStory";

export function Hero({ launch }: { launch: Launch }) {
  const cn = useI18n().lang === "zh";
  const { release, visitorOs } = useLatestRelease();
  const mac = visitorOs === "mac" && !!release.macDmg;
  const installer = mac ? release.macDmg : release.windowsExe;
  const platform = mac ? "macOS" : "Windows";
  const Icon = mac ? AppleIcon : WindowsIcon;
  return (
    <section
      className="intro"
      onPointerMove={(e) => {
        if (e.pointerType !== "mouse") return;
        const el = e.currentTarget;
        el.style.setProperty("--parallax-x", String(e.clientX / window.innerWidth - 0.5));
        el.style.setProperty("--parallax-y", String(e.clientY / window.innerHeight - 0.5));
      }}
      onPointerLeave={(e) => {
        e.currentTarget.style.removeProperty("--parallax-x");
        e.currentTarget.style.removeProperty("--parallax-y");
      }}
    >
      <HomeBackdrop />
      <div className="intro-copy">
        <img className="prism" src="/assets/logo.png" width="76" height="76" alt="" />
        <h1>{cn ? "运维，从一句话开始。" : "Ops starts with a prompt."}</h1>
        <p>
          {cn
            ? "将 AI、终端、文件、数据库与服务监控融入同一个工作台。"
            : "AI, terminal, files, databases and service monitoring in one workspace."}
        </p>
        <div className="hero__actions">
          <a className="btn" href={installer?.url ?? release.releaseUrl} target="_blank" rel="noreferrer">
            <Icon width={18} height={18} />
            {cn ? "下载 " + platform + " 版" : "Download for " + platform}
          </a>
          <button className="btn secondary" onClick={() => launch("ops-60")}>
            <PlayIcon width="17" height="17" />
            {cn ? "观看演示" : "Watch demo"} <span>01:00</span>
          </button>
        </div>
      </div>
      <ScrollStory launch={launch} />
    </section>
  );
}
