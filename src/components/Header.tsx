import { useEffect, useState } from "react";
import { NAV_ITEMS, REPO } from "../data/content";
import { useI18n } from "../i18n";
import { routePath, type PageRoute } from "../lib/route";
import { GithubIcon, CloseIcon, DownloadIcon } from "./icons";

export function Header({ route }: { route: PageRoute }) {
  const { lang, t } = useI18n();
  const cn = lang === "zh";
  const home = routePath(lang, "home");
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const close = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    const outside = (e: PointerEvent) => {
      if (e.target instanceof Element && !e.target.closest(".mast")) setOpen(false);
    };
    window.addEventListener("pointerdown", outside);
    window.addEventListener("keydown", close);
    return () => {
      window.removeEventListener("keydown", close);
      window.removeEventListener("pointerdown", outside);
    };
  }, []);
  return (
    <header
      className="mast"
      onBlur={(e) => {
        if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <div className="mast-inner">
        <a href={home} className="brand">
          <img width="32" height="32" src="/assets/logo.png" alt="" />
          BLS-OPS
        </a>
        <nav id="primary" aria-label={t.header.navLabel} data-open={open} onClick={() => setOpen(false)}>
          {NAV_ITEMS.map((i) => (
            <a key={i.key} href={(route === "home" ? "" : home) + i.href}>
              {i.key === "security" ? (cn ? "数据安全" : "Security") : t.header.nav[i.key]}
            </a>
          ))}
        </nav>
        <div className="tools">
          <a href={REPO} className="icon-link" target="_blank" rel="noopener noreferrer" aria-label="GitHub">
            <GithubIcon width={21} height={21} />
          </a>
          <a
            className="lang"
            href={routePath(cn ? "en" : "zh", route)}
            title={t.header.languageLabel}
            aria-label={cn ? "Switch to English" : "切换为中文"}
          >
            <svg
              width="19"
              height="19"
              fill="none"
              viewBox="0 0 24 24"
              stroke="currentColor"
              strokeWidth="1.65"
              aria-hidden="true"
            >
              <circle cx="12" cy="12" r="9.6" />
              <ellipse cx="12" cy="12" rx="4.4" ry="9.6" />
              <path d="M2.5 12h19" />
            </svg>
            {cn ? "EN" : "中文"}
          </a>
          <a className="btn top-btn" href="#download" onClick={() => setOpen(false)}>
            <DownloadIcon width="16" height="16" />
            {t.header.downloadShort}
          </a>
          <button
            className="hamb"
            aria-expanded={open}
            aria-controls="primary"
            aria-label={t.header.navLabel}
            onClick={() => setOpen(!open)}
          >
            {open ? (
              <CloseIcon width="23" />
            ) : (
              <svg viewBox="0 0 24 24" width="22" stroke="currentColor" strokeWidth="1.7">
                <path d="M2 7h20M2 16h20" />
              </svg>
            )}
          </button>
        </div>
      </div>
    </header>
  );
}
