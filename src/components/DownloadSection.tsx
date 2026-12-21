import { useI18n } from "../i18n";
import { useLatestRelease } from "../lib/release";
import { AppleIcon, ArrowUpRightIcon, WindowsIcon } from "./icons";

export function DownloadSection() {
  const cn = useI18n().lang === "zh";
  const { release } = useLatestRelease();
  const { windowsExe, windowsMsi, macDmg, releaseUrl, version } = release;
  return (
    <section id="download" className="section download">
      <div className="container">
        <img src="/assets/logo.png" width="60" height="60" alt="" loading="lazy" />
        <h2>{cn ? "下载 BLS-OPS" : "Get BLS-OPS"}</h2>
        <p>
          v{version} · Windows 10 / 11 (x64) · {cn ? "MIT 开源" : "Open source under MIT"}
        </p>
        <div className="hero__actions">
          {windowsExe && (
            <a className="btn" href={windowsExe.url}>
              <WindowsIcon width="17" height="17" />
              Windows .exe
            </a>
          )}
          {windowsMsi && (
            <a className="btn secondary" href={windowsMsi.url}>
              Windows .msi
            </a>
          )}
          {macDmg && (
            <a className="btn secondary" href={macDmg.url}>
              <AppleIcon width="17" height="17" />
              macOS .dmg
            </a>
          )}
        </div>
        <a className="inline-link" href={releaseUrl} target="_blank" rel="noreferrer">
          {cn ? "在 GitHub 查看发布详情" : "See release on GitHub"}
          <ArrowUpRightIcon width={16} />
        </a>
      </div>
    </section>
  );
}
