import { useTranslation } from "react-i18next";
import { RefreshCw } from "@/components/icons";
import { SelectAvailableSkills, SkillChoice } from "./SkillChoice";
import { cn } from "@/lib/cn";
import type { McpCapabilityState } from "./use-mcp-capabilities";

export function McpBuiltinSection({ state, serverName }: {
  state: McpCapabilityState;
  serverName: string;
}) {
  const { t } = useTranslation();
  const rows = state.rows.filter((row) => row.kind === "builtin");
  const connected = rows.some((row) => row.status !== "disconnected");
  const count = rows.filter((row) => row.available && row.enabled).length;
  return (
    <section className="mt-3" aria-busy={state.probing}>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <h2 className="text-13 font-medium text-fg">{t("技能")}</h2>
          <p className="mt-1 truncate text-11 text-fg-muted" role="status">
            {connected
              ? <>{serverName} · {t("已启用 {{n}} 项", { n: count })}</>
              : t("需要先连接服务器")}
          </p>
        </div>
        <SelectAvailableSkills rows={rows} toggle={state.toggle} />
        <button
          type="button"
          className="inline-flex items-center gap-1.5 rounded-lg bg-surface-active px-3 py-1.5 text-12 text-fg transition-colors hover:bg-surface-hover disabled:opacity-50"
          disabled={!connected || state.probing}
          onClick={state.refreshProbe ?? state.refresh}
        >
          <RefreshCw size={13} className={cn(state.probing && "animate-spin motion-reduce:animate-none")} />
          {state.probing ? t("检查环境…") : t("重新检测")}
        </button>
      </div>
      {state.probeFailed && <p role="status" className="mb-3 text-12 text-warning">{t("环境检测失败，基础技能仍可使用。请重新检测。")}</p>}
      <div className="grid grid-cols-1 items-start gap-2 sm:grid-cols-2">
        {rows.map((row) => <SkillChoice key={row.id} row={row} toggle={state.toggle} />)}
      </div>
    </section>
  );
}
