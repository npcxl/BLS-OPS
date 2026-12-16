import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown } from "@/components/icons";
import { Checkbox } from "@/components/ui/input";
import { cn } from "@/lib/cn";
import { BUILTIN_MCP_SKILLS } from "../mcp-capabilities";
import type { McpCapabilityRow, McpCapabilityState } from "./use-mcp-capabilities";

export function SkillChoice({ row, toggle, compact = false }: {
  row: McpCapabilityRow;
  toggle: McpCapabilityState["toggle"];
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const details = useId();
  const skill = BUILTIN_MCP_SKILLS.find((item) => "builtin:" + item.id === row.id);
  const name = t(row.name);
  const reason = row.status === "checking" ? t("检测中…")
    : row.status === "probe-error" ? t("检测失败")
    : row.status === "disconnected" ? t("未连接")
    : !row.available ? t(row.enabled ? "已启用但暂不可用" : "当前服务器不可用")
    : null;
  return (
    <div data-testid={compact ? undefined : "mcp-market-" + row.id}
      className={cn("flex min-w-0 items-start gap-2.5 transition-colors",
        compact ? "rounded-[10px] px-2 py-2 hover:bg-fg/[0.045]" : "rounded-xl bg-surface-2 px-4 py-3",
        open && "bg-accent/[0.05]")}>
      <Checkbox className="mt-[3px] cursor-pointer" aria-label={name}
        data-testid={compact ? "mcp-cap-" + row.id : undefined}
        checked={row.enabled} disabled={!row.available && !row.enabled}
        onChange={(event) => toggle(row.id, event.target.checked)} />
      <div className="min-w-0 flex-1">
        <button type="button" className="group block w-full rounded-md text-left focus-visible:outline-2 focus-visible:outline-accent"
          aria-expanded={open} aria-controls={details}
          aria-label={t(open ? "收起{{name}}的详情" : "查看{{name}}的详情", { name })}
          onClick={() => setOpen(!open)}>
          <span className="flex items-center justify-between gap-2">
            <span className={cn("text-13 font-medium leading-5", row.available ? "text-fg" : "text-fg-muted")}>{name}</span>
            <span className={cn("inline-flex shrink-0 items-center gap-1 text-11 group-hover:text-accent", open ? "text-accent" : "text-fg-subtle")}>
              {t(open ? "收起" : "详情")}
              <ChevronDown size={12} className={cn("motion-safe:transition-transform", open && "rotate-180")} />
            </span>
          </span>
          {skill && <span className={cn("mt-0.5 block text-fg-muted", compact ? "text-11 leading-4" : "text-12 leading-5")}>{t(skill.summary)}</span>}
        </button>
        {(reason || row.probeHint) && (
          <p className={cn("mt-1 text-11 leading-4", row.status === "probe-error" ? "text-warning" : "text-fg-subtle")}>
            {[reason, row.probeHint && t(row.probeHint)].filter(Boolean).join(" · ")}
          </p>
        )}
        <div id={details} hidden={!open} className="mt-2 border-l-2 border-accent/40 pl-2.5 text-12 leading-5 text-fg-muted">
          <p>{t(row.detail || skill?.detail || "")}</p>
          {row.available && <p className="mt-1 text-11 text-fg-subtle">{t(row.enabled ? "已启用" : "已停用")}</p>}
        </div>
      </div>
    </div>
  );
}

export function SelectAvailableSkills({ rows, toggle }: {
  rows: McpCapabilityRow[];
  toggle: McpCapabilityState["toggle"];
}) {
  const { t } = useTranslation();
  const pending = rows.filter((row) => row.kind === "builtin" && row.available && !row.enabled);
  if (!pending.length) return null;
  return (
    <button type="button" className="px-1 py-0.5 text-11 font-medium text-accent hover:underline"
      onClick={() => pending.forEach((row) => toggle(row.id, true))}>
      {t("全选可用技能")}
    </button>
  );
}
