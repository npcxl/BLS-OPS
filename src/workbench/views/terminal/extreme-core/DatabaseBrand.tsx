import { useTranslation } from "react-i18next";
import { Database } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import type { DbEngine } from "@/api/types/database";
import { DbEngineIcon } from "../../database/DbEngineIcon";
import { engineMeta } from "../../database/db-engines";
import type { DatabaseConversation } from "./database-conversation";

const labels: Partial<Record<DbEngine, string>> = {
  mysql: "MySQL", mariadb: "MariaDB", postgres: "PostgreSQL", sqlite: "SQLite", redis: "Redis",
};

export function engineLabel(engine: DbEngine) {
  return labels[engine] || engineMeta(engine).label || engine;
}

export function DatabaseBrand({ task, size = 18, showName = false }: {
  task: DatabaseConversation; size?: number; showName?: boolean;
}) {
  const { t } = useTranslation();
  const engine = task.engine;
  const label = engine ? engineLabel(engine) : t("数据库");
  const connected = !!task.target;
  const status = task.connecting ? t("正在连接…") : connected ? t("已连接") : t("未连接");
  const title = [label, task.name, task.database, status, t("查看连接信息")].filter(Boolean).join(" · ");
  return <Tooltip label={title}>
    <button type="button" data-db-engine={engine} aria-label={title}
      className="inline-flex min-w-0 cursor-pointer items-center gap-2 rounded-lg px-1.5 py-1 transition-colors hover:bg-fg/[0.065] focus-visible:outline-2 focus-visible:outline-accent"
      onClick={() => task.openPane("connection")}>
      <span className="relative inline-flex shrink-0">
        {engine ? <DbEngineIcon engine={engine} connected={connected} size={size}/> : <Database size={size}/>}
        <span aria-hidden="true" className={"absolute -bottom-0.5 -right-0.5 size-2 rounded-full border border-surface-1 " +
          (task.connecting ? "bg-warning motion-safe:animate-pulse" : connected ? "bg-success" : "bg-fg-subtle")}/>
      </span>
      {showName && <span className="truncate font-medium text-fg">{task.name}</span>}
      {showName && engine && task.name?.toLowerCase() !== label.toLowerCase() &&
        <span className="shrink-0 rounded-md bg-fg/[0.05] px-1.5 py-0.5 text-10 text-fg-muted">{label}</span>}
    </button>
  </Tooltip>;
}
