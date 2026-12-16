import { useTranslation } from "react-i18next";
import { RefreshCw } from "@/components/icons";
import { Checkbox } from "@/components/ui/input";
import { cn } from "@/lib/cn";
import { BUILTIN_MCP_SKILLS } from "../mcp-capabilities";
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
          <h2 className="text-13 font-medium text-fg">{t("内置运维技能")}</h2>
          <p className="mt-1 truncate text-11 text-fg-muted" role="status">
            {connected
              ? <>{serverName} · {t("已启用 {{n}} 项", { n: count })}</>
              : t("需要先连接服务器")}
          </p>
        </div>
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
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        {BUILTIN_MCP_SKILLS.map((skill) => {
          const row = rows.find((item) => item.id === `builtin:${skill.id}`);
          if (!row) return null;
          const disabled = !row.available && !row.enabled;
          const status = row.status === "checking" ? t("检测中…")
            : row.status === "probe-error" ? t("检测失败")
            : row.status === "disconnected" ? t("未连接")
            : row.available ? t("可用") : t("当前服务器不可用");
          return (
            <label key={row.id} data-testid={`mcp-market-${row.id}`} title={t(row.detail)}
              className={cn("flex min-w-0 items-start gap-3 rounded-xl bg-surface-2 px-4 py-3 transition-colors",
                disabled ? "cursor-default" : "cursor-pointer hover:bg-surface-hover")}>
              <Checkbox className="mt-1 cursor-pointer" aria-label={t(skill.name)} checked={row.enabled}
                disabled={disabled} onChange={(event) => state.toggle(row.id, event.target.checked)} />
              <span className="min-w-0 flex-1">
                <span className="flex flex-wrap items-center justify-between gap-1">
                  <span className="text-13 font-medium text-fg">{t(skill.name)}</span>
                  <span className={cn("text-11", row.status === "probe-error" ? "text-warning" : "text-fg-muted")}>{status}</span>
                </span>
                <span className="mt-1 block text-12 leading-5 text-fg-muted">{t(skill.summary)}</span>
                {row.probeHint && <span className="mt-1 block text-11 text-fg-muted">{t(row.probeHint)}</span>}
              </span>
            </label>
          );
        })}
      </div>
    </section>
  );
}
