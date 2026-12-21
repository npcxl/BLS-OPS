import { DOWNLOAD, RELEASES, REPO } from "../data/content";
import { useI18n } from "../i18n";
import { asset } from "../lib/asset";
import { LANDING_ROUTES, routePath } from "../lib/route";
import { GithubIcon } from "./icons";

export function Footer() {
  const { lang, t } = useI18n();
  const year = new Date().getFullYear();

  return (
    <footer className="site-footer">
      <div className="container">
        <div className="site-footer__top">
          <div className="site-footer__brand">
            <a href={routePath(lang, "home")} className="brand">
              <img src={asset("logo.png")} width={24} height={24} alt="" />
              <span>BLS-OPS</span>
            </a>
            <p className="site-footer__line">{t.footer.tagline}</p>
          </div>

          <div className="site-footer__links">
            <a href={DOWNLOAD} target="_blank" rel="noopener noreferrer">
              <span>{t.footer.latestRelease}</span>
            </a>
            <a href={RELEASES} target="_blank" rel="noopener noreferrer">
              <span>{t.footer.releases}</span>
            </a>
            <a href={REPO} target="_blank" rel="noopener noreferrer">
              <GithubIcon width={16} height={16} />
              <span>{t.footer.github}</span>
            </a>
          </div>
        </div>

        <nav className="site-footer__nav" aria-label={t.landing.related}>
          <a href={routePath(lang, "home")}>BLS-OPS</a>
          {LANDING_ROUTES.map((route) => (
            <a key={route} href={routePath(lang, route)}>
              {t.landing.links[route]}
            </a>
          ))}
        </nav>

        <div className="site-footer__legal">
          <span>© {year} BLS-OPS</span>
          <span className="site-footer__meta">
            <a
              href="https://beian.miit.gov.cn/"
              target="_blank"
              rel="noopener noreferrer"
              lang="zh-CN"
            >
              湘ICP备2025128340号-1
            </a>
            <span>MIT License</span>
          </span>
        </div>
      </div>
    </footer>
  );
}
