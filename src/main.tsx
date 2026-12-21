import { StrictMode } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import App from "./App";
import { I18nProvider } from "./i18n";
import { resolveRoute } from "./lib/route";
import "./styles.css";

const container = document.getElementById("root");
if (!container) throw new Error("缺少 #root 挂载点");

const site = (
  <StrictMode>
    <I18nProvider>
      <App route={resolveRoute(window.location.pathname)} />
    </I18nProvider>
  </StrictMode>
);
if (container.firstElementChild) hydrateRoot(container, site);
else createRoot(container).render(site);
