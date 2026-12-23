import { useTranslation } from "react-i18next";
import type { Incident, SecuritySnapshot, Watch } from "@/api/security-center";
import { Select } from "@/components/ui/select";
import { MacSegmentedControl } from "@/components/ui/mac-controls";
import { SecurityIcon } from "./SecurityIcon";

export type SecurityScope = "all" | "server" | "database";
type Entry = Watch | Incident | SecuritySnapshot["history"][number];

// The database ID namespace survives removal of a watch and its connection.
export function targetType(item: Entry) {
  if (item.serverId.startsWith("db:") || ("source" in item && item.source === "database") ||
      ("signal" in item && item.signal.startsWith("database_")) ||
      ("action" in item && item.action === "database_watch")) return "database";
  return item.serverId ? "server" : "global";
}

const scopes = [
  { id: "all", title: "全部类型", label: "全部值守类型", icon: "watch" },
  { id: "server", title: "服务器", label: "仅看服务器", icon: "server" },
  { id: "database", title: "数据库", label: "仅看数据库", icon: "database" },
] as const;

type Target = { value: string; label: string };
export function SecurityTypes({ scope, entries, target, servers, databases, onScope, onTarget }: {
  scope: SecurityScope; entries: Entry[]; target: string;
  servers: Target[]; databases: Target[];
  onScope: (scope: SecurityScope) => void; onTarget: (id: string) => void;
}) {
  const { t } = useTranslation();
  const counts = { all: entries.length, server: 0, database: 0, global: 0 };
  for (const item of entries) counts[targetType(item)]++;
  const options = [
    ...(scope === "database" ? [] : servers.map(s => ({ ...s, icon: <SecurityIcon kind="server" size={16} /> }))),
    ...(scope === "server" ? [] : databases.map((d, index) => ({
      ...d, icon: <SecurityIcon kind="database" size={16} />,
      separatorBefore: index === 0 && scope === "all" && servers.length > 0,
    }))),
  ];
  if (target && !options.some(item => item.value === target)) {
    options.push({ value: target, label: target, icon: <SecurityIcon kind={target.startsWith("db:") ? "database" : "server"} size={16} /> });
  }
  const mixed = scope === "all" && databases.length > 0;
  return <div className="mb-3 mt-1 flex flex-wrap items-center justify-between gap-2">
    <MacSegmentedControl
      aria-label={t("值守类型")}
      selectionRole="button"
      value={scope}
      onChange={(next) => onScope(next as SecurityScope)}
      className="max-w-full flex-wrap"
      options={scopes.map(({ id, title, label, icon }) => ({
        value: id,
        ariaLabel: t(label),
        ariaDescription: t("共 {{n}} 条", { n: counts[id] }),
        label: (
          <>
            <SecurityIcon kind={icon} size={14} />
            <span>{t(title)}</span>
            <span className="ml-0.5 tabular-nums opacity-70">{counts[id]}</span>
          </>
        ),
      }))}
    />
    {options.length > 0 && <Select className="w-[226px] max-w-full" value={target}
      ariaLabel={t(mixed ? "选择值守目标" : scope === "database" ? "选择数据库" : "选择服务器")}
      options={[{ value: "", label: t(mixed ? "全部目标" : scope === "database" ? "全部数据库" : "全部服务器") }, ...options]}
      onChange={onTarget} />}
  </div>;
}

// Keep section order stable when a refresh reorders active and paused tasks.
export const watchGroups = ["服务与容器", "登录与账号", "网络与 Web 安全", "数据库值守"] as const;
export function watchGroup(watch: Watch): typeof watchGroups[number] {
  switch (watch.source) {
    case "database": return "数据库值守";
    case "auth": case "audit": return "登录与账号";
    case "access": case "waf": case "firewall": case "lua": return "网络与 Web 安全";
    default: return "服务与容器";
  }
}
