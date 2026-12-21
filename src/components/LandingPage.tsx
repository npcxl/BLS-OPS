import { useState } from "react";
import { FEATURE_VIDEOS, LANDING_VIDEOS, type FeatureKey } from "../data/content";
import { useI18n } from "../i18n";
import { useLatestRelease } from "../lib/release";
import { LANDING_ROUTES, routePath, type LandingRoute } from "../lib/route";
import type { Launch } from "./Films";
import { PlayIcon } from "./icons";
import { DemoVideo } from "./DemoVideo";
import { DownloadSection } from "./DownloadSection";
import { AppleIcon, ArrowUpRightIcon, ChevronDownIcon, DownloadIcon, WindowsIcon } from "./icons";

/**
 * 专题落地页：每个 URL 聚焦一个核心搜索主题，并在首屏下方直接展示对应功能的真实循环演示视频。
 */
export function LandingPage({ route, launch }: { route: LandingRoute; launch: Launch }) {
  const { lang, t } = useI18n();
  const { release, visitorOs } = useLatestRelease();
  const page = t.pages[route];
  const others = LANDING_ROUTES.filter((item) => item !== route);
  const videoKeys = LANDING_VIDEOS[route];
  const [selectedKey, setSelectedKey] = useState<FeatureKey>(videoKeys[0]);
  const activeKey = videoKeys.includes(selectedKey) ? selectedKey : videoKeys[0];
  const activeMeta = FEATURE_VIDEOS.find((v) => v.key === activeKey) ?? FEATURE_VIDEOS[0];
  const activeCopy = t.features.items[activeKey];
  const preferMac = visitorOs === "mac" && Boolean(release.macDmg);
  const downloadHref = preferMac ? release.macDmg!.url : (release.windowsExe?.url ?? release.releaseUrl);

  return (
    <>
      <section className="hero hero--subpage">
        <div className="container landing-hero">
          <a href={routePath(lang, "home")} className="breadcrumb-back">
            ← BLS-OPS
          </a>
          <h1 className="landing-hero__title">{page.h1}</h1>
          <p className="landing-hero__lead">{page.lead}</p>

          <div className="hero__actions hero__actions--left">
            <a className="btn btn--lg" href={downloadHref} target="_blank" rel="noopener noreferrer">
              {preferMac ? (
                <AppleIcon className="btn__icon" width={18} height={18} />
              ) : (
                <WindowsIcon className="btn__icon" width={18} height={18} />
              )}
              <span>{preferMac ? t.hero.downloadMac : t.hero.download}</span>
              <DownloadIcon className="btn__icon" width={17} height={17} />
            </a>
          </div>

          <div className="landing-video-stage">
            {videoKeys.length > 1 && (
              <div className="landing-video-tabs" role="tablist">
                {videoKeys.map((key) => (
                  <button
                    key={key}
                    type="button"
                    role="tab"
                    aria-selected={activeKey === key}
                    className="chapter-chip"
                    onClick={() => setSelectedKey(key)}
                  >
                    <span>{t.features.items[key].short}</span>
                  </button>
                ))}
              </div>
            )}

            {activeKey === "aiOps" ? (
              <button
                className="film-poster"
                onClick={() => launch("ops-150")}
                aria-label={lang === "zh" ? "观看超能模式演示" : "Watch Extreme Mode"}
              >
                <img src="/assets/ops-s6.webp" width="1200" height="675" alt={activeCopy.videoAlt} />
                <span className="play-round">
                  <PlayIcon width="28" />
                </span>
                <span className="duration">02:30</span>
              </button>
            ) : (
              <DemoVideo
                baseName={activeMeta.videoBase}
                ariaLabel={activeCopy.videoAlt}
                expandable
                expandLabel={t.features.expandVideo}
                closeLabel={t.features.closeVideo}
                className="landing-video-stage__frame"
              />
            )}
          </div>
        </div>
      </section>

      <section className="section landing-prose">
        <div className="container landing-prose__grid">
          {page.sections.map((section) => (
            <article key={section.heading} className="about-card">
              <h2>{section.heading}</h2>
              <p>{section.body}</p>
            </article>
          ))}
        </div>
      </section>

      <section className="section faq-section">
        <div className="container faq-layout">
          <div className="faq-head">
            <span className="section-kicker">FAQ</span>
            <h2>{t.faq.title}</h2>
          </div>
          <div className="faq-list">
            {page.faq.map((item) => (
              <details key={item.q} className="faq-item">
                <summary className="faq-item__q">
                  <span>{item.q}</span>
                  <ChevronDownIcon width={18} height={18} className="faq-item__chev" />
                </summary>
                <p className="faq-item__a">{item.a}</p>
              </details>
            ))}
          </div>
        </div>
      </section>

      <section className="section landing-related">
        <div className="container">
          <h2 className="landing-related__title">{t.landing.related}</h2>
          <ul className="landing-related__list">
            {others.map((item) => (
              <li key={item}>
                <a href={routePath(lang, item)} className="related-card">
                  <div className="related-card__top">
                    <span>{t.landing.links[item]}</span>
                    <ArrowUpRightIcon width={16} height={16} />
                  </div>
                  <small>{t.pages[item].h1}</small>
                </a>
              </li>
            ))}
          </ul>
        </div>
      </section>

      <DownloadSection />
    </>
  );
}
