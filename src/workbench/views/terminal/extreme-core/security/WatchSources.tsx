import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { SecurityIcon } from "./SecurityIcon";
import { Button } from "@/components/ui/button";

const sources = [
  { id: "server", title: "服务器值守" },
  { id: "database", title: "数据库值守" },
  { id: "cloud", title: "云资源值守" },
] as const;

type Source = typeof sources[number]["id"];

/** Mount each form on its first visit so opening a database task never starts SSH discovery. */
export function WatchSources({ busy, children, database, initial }: {
  busy: boolean; children: ReactNode; database: ReactNode; initial: "server" | "database";
}) {
  const { t } = useTranslation();
  const [visited, setVisited] = useState<Source[]>([initial]);
  const [source, setSource] = useState<Source>(initial);
  return <>
    <div role="group" aria-label={t("值守来源")} className="flex flex-wrap gap-1 rounded-xl bg-fg/[0.045] p-1">
      {sources.map(({ id, title }) => (
        <Button key={id} disabled={busy} aria-pressed={source === id}
          className="h-9 flex-1 whitespace-nowrap px-2 aria-pressed:bg-surface-1 aria-pressed:text-fg aria-pressed:shadow-sm"
          onClick={() => { if (!visited.includes(id)) setVisited([...visited, id]); setSource(id); }}>
          <SecurityIcon kind={id} size={18} />{t(title)}
        </Button>
      ))}
    </div>
    {visited.includes("server") && <div className={source === "server" ? "contents" : "hidden"} hidden={source !== "server"}>
      {children}
    </div>}
    {visited.includes("database") && <div hidden={source !== "database"}>{database}</div>}
    {source === "cloud" && (
      <div role="status" className="flex flex-col items-center gap-3 px-4 py-9 text-center">
        <span className="rounded-full bg-fg/[0.06] px-2.5 py-1 text-12 font-medium">{t("待接入")}</span>
        <p className="max-w-sm text-13 leading-6 text-fg-muted">
          {t("接入后，可授权云账号，发现云数据库实例并查看可用的审计日志。")}
        </p>
      </div>
    )}
  </>;
}
