import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ServerRecord } from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Modal } from "@/components/ui/modal";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { ServerForm } from "@/workbench/server-list/ServerForm";

export function NewTaskDialog({ onClose, onSelect }: {
  onClose: () => void;
  onSelect: (server: ServerRecord) => void;
}) {
  const { t } = useTranslation();
  const servers = useDomainStore((state) => state.servers);
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<ServerRecord | null>(null);
  const visible = servers.filter((server) =>
    [server.name, server.host, server.username].join(" ").toLowerCase().includes(query.trim().toLowerCase()),
  );

  if (draft) return <ServerForm server={draft} onClose={() => setDraft(null)} onSaved={onSelect} />;

  return (
    <Modal open title={t("新建任务")} size="md" onClose={onClose}>
      <div className="flex flex-col gap-3">
        <Input value={query} onChange={(event) => setQuery(event.target.value)}
          placeholder={t("Search servers…")} aria-label={t("Search servers…")} />
        <div className="max-h-72 overflow-y-auto">
          {visible.map((server) => (
            <button key={server.id} type="button" onClick={() => onSelect(server)}
              className="flex w-full flex-col gap-1 rounded-lg px-3 py-2 text-left hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-accent">
              <span className="text-13 text-fg">{server.name || server.host}</span>
              <span className="text-11 text-fg-subtle">{server.username}@{server.host}:{server.port}</span>
            </button>
          ))}
          {visible.length === 0 && <p className="px-3 py-4 text-12 text-fg-subtle">{t("No matching servers")}</p>}
        </div>
        <Button variant="outline" size="sm" onClick={() => setDraft(emptyServer())}>{t("Add server")}</Button>
      </div>
    </Modal>
  );
}
