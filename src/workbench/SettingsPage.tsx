import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { Database, FileDescriptionIcon, GitLogoIcon, Info, Monitor, RefreshCw, ShieldCheck, TerminalIcon, type IconComponent } from "@/components/icons";
import { SettingsLayout } from "./SettingsLayout";
import { GitKeySettings } from "./GitKeySettings";
import { SettingsContextSidebar } from "./settings-context-sidebar";
import { ReleaseNotesPanel } from "./updater/ReleaseNotesPanel";
import { useSettingsNavigation, type SettingsPageCategory as Category } from "./settings-navigation";
import { useUpdaterStore } from "@/stores/updater-store";

const CATEGORIES: {id: Category; title: string; icon: IconComponent; divider?: boolean}[] = [
  {id:"general", title:"General settings", icon:Monitor},
  {id:"terminal", title:"Terminal & shortcuts", icon:TerminalIcon},
  {id:"security", title:"Security & credentials", icon:ShieldCheck},
  {id:"keys", title:"Git 密钥", icon:GitLogoIcon},
  {id:"data", title:"Data & backups", icon:Database},
  {id:"updates", title:"App update", icon:RefreshCw, divider:true},
  {id:"release-notes", title:"Release notes", icon:FileDescriptionIcon},
  {id:"about", title:"About BLS-OPS", icon:Info},
];

/** Settings owns its two scroll regions; changing category never alters the app shell. */
export function SettingsPage() {
  const {t} = useTranslation();
  const category = useSettingsNavigation(state => state.category);
  const setCategory = useSettingsNavigation(state => state.setCategory);
  const release = useUpdaterStore(state => state.release);
  const active = CATEGORIES.find((item) => item.id === category)?.id ?? "general";
  useEffect(() => {
    if (active !== category) setCategory(active);
  }, [active, category, setCategory]);

  return (
    <SettingsLayout
      heading={t("Module: Settings")}
      category={active}
      onCategoryChange={setCategory}
      items={CATEGORIES.map((item) => ({
        ...item,
        title: t(item.title),
        badge: release && (item.id === "updates" || item.id === "release-notes") ? (
          <span className="settings-update-badge" aria-label={t("A new version is available")}>
            v{release.version}
          </span>
        ) : undefined,
      }))}
    >
      {active === "release-notes" ? <ReleaseNotesPanel /> :
        active === "keys" ? <GitKeySettings /> : <SettingsContextSidebar category={active} />}
    </SettingsLayout>
  );
}
