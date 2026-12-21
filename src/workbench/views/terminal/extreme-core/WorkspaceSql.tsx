import { useEffect, useState } from "react";
import { Database, Plus, RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { useDatabaseStore } from "@/stores/database-store";
import { paneKind, useExtremeStore } from "@/stores/extreme-store";
import { ConnectionDialog } from "../../database/ConnectionDialog";
import { DbEngineIcon } from "../../database/DbEngineIcon";
import { engineMeta } from "../../database/db-engines";
import { useEngineCatalog } from "../../database/useEngineCatalog";
import { useOpsLanguage } from "./view/ops-language";
import type { DatabaseConversation } from "./database-conversation";

type Target = { id: string; name: string };

// The existing database workspace owns the session, approval, drafts and results.
export function useSqlLauncher(database: DatabaseConversation | undefined, owner: string | null) {
  const [destination, setDestination] = useState<string | null>(null);
  useEffect(() => {
    if (!destination) return;
    if (owner !== destination) { setDestination(null); return; }
    if (database?.owner !== destination) return;
    setDestination(null);
    database.openPane("query");
  }, [database, owner, destination]);

  return (profile: Target) => {
    const state = useExtremeStore.getState();
    if (state.workspaceId !== owner || paneKind(state.paneTab) !== "sql") return;
    state.addDatabaseWorkspace(profile.id, profile.name);
    const next = useExtremeStore.getState();
    if (next.workspaces.some(w => w.id === next.workspaceId && w.databaseProfileId === profile.id)) {
      setDestination(next.workspaceId);
    }
  };
}

export function WorkspaceSql({ onOpen, visible = true }: { visible?: boolean; onOpen: (profile: Target) => void }) {
  const l = useOpsLanguage();
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useState(false);
  const catalog = useEngineCatalog();
  const profiles = useDatabaseStore(s => s.profiles);
  const refresh = useDatabaseStore(s => s.refreshProfiles);
  const loading = useDatabaseStore(s => s.loadingProfiles);
  const error = useDatabaseStore(s => s.profileError);
  useEffect(() => { if (visible) void refresh(); else setAdding(false); }, [refresh, visible]);
  if (!visible) return null;
  const matches = profiles.filter(p => {
    const meta = engineMeta(p.engine);
    return meta.supported && meta.descriptor?.dialect !== "none" &&
      [p.name, p.engine, meta.label].join(" ").toLowerCase().includes(query.trim().toLowerCase());
  });
  return <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3 text-13">
    <header className="flex flex-wrap items-center gap-1">
      <Database size={15}/><h3 className="mr-auto font-medium">{l("SQL 查询", "SQL query")}</h3>
      <Button size="sm" disabled={loading} onClick={() => { if (catalog.error) catalog.reload(); void refresh(); }}
        aria-label={l("刷新连接", "Refresh connections")}><RefreshCw size={14}/></Button>
      <Button size="sm" variant="secondary" onClick={() => setAdding(true)}><Plus size={14}/>{l("新建连接", "Add connection")}</Button>
    </header>
    <p className="text-12 leading-5 text-fg-muted">{l("选择连接后新建独立的数据库对话和查询编辑器。", "Choose a connection for a new database chat and SQL editor.")}</p>
    <input type="search" className="w-full rounded-lg bg-fg/[0.05] px-3 py-2" placeholder={l("搜索连接或引擎", "Search connections or engines")}
      aria-label={l("搜索数据库连接", "Search database connections")} value={query} onChange={e => setQuery(e.target.value)} />
    {error || catalog.error ? <p role="alert" className="text-danger">{l("无法读取连接或引擎列表，请刷新。", "Could not load connections or engines. Refresh to retry.")}</p>
      : loading || !catalog.ready ? <p role="status">{l("正在读取连接…", "Loading connections…")}</p>
      : !matches.length ? <p className="py-6 text-center text-fg-muted">{l("没有匹配的 SQL 连接", "No matching SQL connections")}</p>
      : <div className="space-y-1">{matches.map(profile =>
        <button type="button" key={profile.id} className="flex w-full items-center gap-2 rounded-lg px-2 py-3 text-left hover:bg-fg/5"
          onClick={() => onOpen({ id: profile.id, name: profile.name })}>
          <DbEngineIcon engine={profile.engine} connected={false} size={18}/>
          <span className="min-w-0 flex-1 truncate">{profile.name}</span>
          <span className="text-12 text-fg-muted">{engineMeta(profile.engine).label}</span>
        </button>)}</div>}
    {adding && <ConnectionDialog open profile={null} onClose={() => setAdding(false)}
      onSaved={() => { setAdding(false); setQuery(""); void refresh(); }}/>}
  </div>;
}
