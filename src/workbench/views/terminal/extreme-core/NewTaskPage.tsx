import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Plus, Server } from "@/components/icons";
import type { ServerRecord } from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { EmptyState } from "@/components/ui/empty-state";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { PageHeader, PageScroll, PageSurface } from "@/workbench/page-layout";
import { SettingsSidebar } from "@/workbench/SettingsLayout";
import { InfoRow, ListGroup } from "@/workbench/settings-parts";
import { ServerForm } from "@/workbench/server-list/ServerForm";

export function NewTaskPage({ currentServerId, onCreate }: {
  currentServerId: string | null;
  onCreate: (server: ServerRecord) => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((state) => state.servers);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState(currentServerId);
  const [draft, setDraft] = useState<ServerRecord | null>(null);
  const needle = query.trim().toLowerCase();
  const visible = servers.filter((server) =>
    [server.name, server.host, server.username].join(" ").toLowerCase().includes(needle),
  );
  const selected = visible.find((server) => server.id === selectedId);

  return (
    <PageSurface className="settings-page" role="region" aria-label={t("新建任务")}>
      <div className="settings-layout">
        <SettingsSidebar heading={t("选择服务器")} className="settings-navigation--picker" aria-label={t("选择服务器")}>
          <Input
            autoFocus
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && visible[0]) {
                event.preventDefault();
                setSelectedId(visible[0].id);
                setDraft(null);
              }
            }}
            placeholder={t("Search servers…")}
            aria-label={t("Search servers…")}
          />
          <ul className="ops-scroll mt-2 min-h-0 flex-1 space-y-0.5 overflow-auto">
            {visible.map((server) => (
              <li key={server.id}>
                <button
                  type="button"
                  aria-current={!draft && selected?.id === server.id ? "page" : undefined}
                  onClick={() => {
                    setSelectedId(server.id);
                    setDraft(null);
                  }}
                  className="settings-nav-item"
                >
                  <Server size={14} className="shrink-0 text-fg-muted" aria-hidden="true" />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate">{server.name || server.host}</span>
                    <span className="block truncate font-mono text-[11px] font-normal text-fg-subtle" title={`${server.username}@${server.host}:${server.port}`}>{server.username}@{server.host}:{server.port}</span>
                  </span>
                </button>
              </li>
            ))}
            {visible.length === 0 && <li className="px-2 py-3 text-12 text-fg-subtle">{t("No matching servers")}</li>}
          </ul>
          <button type="button" className="settings-nav-item mt-2 shrink-0" aria-current={draft ? "page" : undefined} onClick={() => setDraft((current) => current ?? emptyServer())}>
            <Plus size={17} aria-hidden="true" />
            {t("Add server")}
          </button>
        </SettingsSidebar>
        <section className="settings-detail">
          <PageHeader title={draft ? t("Add server") : t("新建任务")} />
          {draft ? (
            <ServerForm
              server={draft}
              variant="inline"
              onClose={() => setDraft(null)}
              onSaved={(saved) => {
                setQuery("");
                setSelectedId(saved.id);
                setDraft(null);
              }}
            />
          ) : selected ? (
            <PageScroll width="reading">
              <h2 className="text-14 font-medium text-fg">{selected.name || selected.host}</h2>
              <ListGroup>
                <InfoRow label={t("Host")} value={selected.host} />
                <InfoRow label={t("Port")} value={selected.port} />
                <InfoRow label={t("Username")} value={selected.username} />
              </ListGroup>
              <Button variant="contrast" size="sm" className="self-end" onClick={() => onCreate(selected)}>
                {t("新建任务")}
              </Button>
            </PageScroll>
          ) : (
            <EmptyState className="m-auto px-4" icon={<Server size={18} />} title={t("选择服务器")} />
          )}
        </section>
      </div>
    </PageSurface>
  );
}
