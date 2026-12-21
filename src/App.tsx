import { useI18n } from "./i18n";
import { DownloadSection } from "./components/DownloadSection";
import { FaqSection } from "./components/ExploreSection";
import { Tour, useFilm } from "./components/Films";
import { Footer } from "./components/Footer";
import { Header } from "./components/Header";
import { Hero } from "./components/Hero";
import { LandingPage } from "./components/LandingPage";
import { SecuritySection } from "./components/SecuritySection";
import { WorkbenchPreview } from "./components/WorkbenchPreview";
import type { PageRoute } from "./lib/route";

export default function App({ route = "home" }: { route?: PageRoute }) {
  const { lang } = useI18n();
  const { launch, player } = useFilm();
  return (
    <>
      <a className="skip" href="#main">
        {lang === "zh" ? "跳到正文" : "Skip to content"}
      </a>
      <Header route={route} />
      <main id="main">
        {route === "home" ? (
          <>
            <Hero launch={launch} />
            <Tour launch={launch} />
            <WorkbenchPreview />
            <SecuritySection />
            <FaqSection />
            <DownloadSection />
          </>
        ) : (
          <LandingPage route={route} launch={launch} />
        )}
      </main>
      <Footer />
      {player}
    </>
  );
}
