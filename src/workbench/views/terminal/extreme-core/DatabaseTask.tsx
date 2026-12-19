import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { DatabaseProfile } from "@/api/types/database";
import { Button } from "@/components/ui/button";
import { Database, Plus } from "@/components/icons";
import { useExtremeStore } from "@/stores/extreme-store";
import { useDatabaseStore } from "@/stores/database-store";
import { DbEngineIcon } from "../../database/DbEngineIcon";
import { ConnectionDialog } from "../../database/ConnectionDialog";
import { engineMeta } from "../../database/db-engines";
import { useEngineCatalog } from "../../database/useEngineCatalog";
import { PageHeader, PageSurface } from "@/workbench/page-layout";

export function DatabaseTask({ back, create, onStart }: {
  back: (engine?: string) => void;
  create: boolean;
  onStart: (profile: DatabaseProfile) => void;
}) {
  const { t } = useTranslation();
  const [edit, setEdit] = useState<DatabaseProfile | null | undefined>(create ? null : undefined);
  const [selected, select] = useState<string>();
  const [engine, setEngine] = useState("");
  const [search, setSearch] = useState("");
  const profiles = useDatabaseStore(s => s.profiles);
  const error = useDatabaseStore(s => s.profileError);
  const refresh = useDatabaseStore(s => s.refreshProfiles);
  const catalog = useEngineCatalog();
  useEffect(() => { void refresh(); }, [refresh]);
  const profile = profiles.find(p => p.id === selected);
  const meta = profile && engineMeta(profile.engine);
  return (
    <PageSurface className="settings-page" role="region" aria-label={t("数据库对话")}>
      <div className="settings-layout">
        <aside className="settings-navigation settings-navigation--picker">
          <Button variant="secondary" onClick={() => back()}>{t("返回服务器列表")}</Button>
          <input className="mt-3 w-full rounded-lg border border-line bg-transparent p-2 text-12"
            placeholder={t("搜索数据库连接")} aria-label={t("搜索数据库连接")} value={search}
            onChange={e => setSearch(e.target.value)} />
          <div className="ops-scroll my-2 min-h-0 flex-1 overflow-auto">
            {profiles.filter(p => [p.name, p.engine, p.host].join(" ").toLowerCase().includes(search.trim().toLowerCase())).map(p =>
              <button key={p.id} className="settings-nav-item" aria-current={selected === p.id ? "page" : undefined}
                onClick={() => select(p.id)}>
                <DbEngineIcon engine={p.engine} connected={false} size={17}/>
                <span className="min-w-0 text-left"><span className="block truncate">{p.name}</span>
                  <span className="block truncate text-11 text-fg-muted">{p.engine} · {p.host || p.engine_options.path}</span>
                </span>
              </button>)}
            {(error || catalog.error) && <button className="text-12 text-danger" onClick={() => {
              void refresh(); catalog.reload();
            }}>{error?.message || catalog.error} · {t("重试")}</button>}
          </div>
          <form className="mb-3 flex flex-col gap-2 border-t border-line pt-3"
            onSubmit={e => { e.preventDefault(); if (engine.trim()) back(engine.trim()); }}>
            <label className="text-12 text-fg-muted">{t("其他数据库（SSH）")}
              <input className="mt-1 w-full rounded-lg border border-line bg-transparent p-2"
                placeholder={t("数据库类型，例如 ClickHouse")} maxLength={80} value={engine}
                onChange={e => setEngine(e.target.value)} />
            </label>
            <Button variant="outline" disabled={!engine.trim()} type="submit">{t("选择服务器并生成检查草稿")}</Button>
          </form>
          <Button variant="secondary" onClick={() => setEdit(null)}><Plus size={15}/>{t("添加数据库")}</Button>
        </aside>
        <section className="settings-detail">
          <PageHeader title={profile?.name || t("数据库对话")} actions={profile &&
            <Button onClick={() => setEdit(profile)}>{t("编辑连接")}</Button>} />
          {profile && catalog.ready && meta?.supported ?
            <div className="m-auto flex flex-col items-center gap-4 p-6 text-13">
              <DbEngineIcon engine={profile.engine} connected={false} size={32}/>
              <p className="break-all">{meta.label} · {profile.engine_options.path || profile.host}</p>
              <Button variant="primary" onClick={() => onStart(profile)}>{t("新建任务")}</Button>
            </div> :
            <div className="m-auto max-w-md space-y-3 p-6 text-center text-13 text-fg-muted">
              <Database className="mx-auto" size={26}/>
              <p>{profile && catalog.ready ? t("该类型尚未适配，暂不能测试连接") : t("选择或添加数据库连接，开始运维对话。")}</p>
              <p>{t("没有对应驱动时，可返回服务器列表，在安装了数据库客户端的服务器上通过对话运维。")}</p>
            </div>}
        </section>
        {edit !== undefined && <ConnectionDialog open profile={edit} onClose={() => setEdit(undefined)}
          onSaved={p => {
            setSearch("");
            select(p.id);
            if (!edit && engineMeta(p.engine).supported) onStart(p);
            if (edit) syncProfileName(p);
          }} />}
      </div>
    </PageSurface>
  );
}

export function syncProfileName(profile: DatabaseProfile) {
  const state = useExtremeStore.getState();
  if (!state.workspaces.some(w => w.databaseProfileId === profile.id && (w.server !== profile.name || w.databaseEngine !== profile.engine))) return;
  useExtremeStore.setState({
    workspaces: state.workspaces.map(w =>
      w.databaseProfileId === profile.id ? { ...w, server: profile.name, databaseEngine: profile.engine } : w),
    ...(state.workspaces.some(w => w.id === state.workspaceId && w.databaseProfileId === profile.id)
      ? { server: profile.name } : {}),
  });
}
