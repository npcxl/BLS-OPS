import { useTranslation } from "react-i18next";
import { Plug, Sparkles, Terminal } from "@/components/icons";
import type { DeployStep } from "./deploy-plan";
import { BUILTIN_MCP_SKILLS } from "./mcp-capabilities";

const names = new Map<string, string>(BUILTIN_MCP_SKILLS.map(({ id, name }) => [id, name]));

/** Only show recorded calls, never use the current workspace selection to label history. */
function callLabel(step: DeployStep | undefined) {
  if (!step || step.category === "internal" || step.category === "denied" || step.state === "skipped") return;
  const tool = step.sourceTool;
  if (tool?.startsWith("mcp__")) {
    return { kind: "mcp", name: "MCP · " + (tool.split("__").slice(2).join("__") || tool), icon: Plug };
  }
  const name = step.skillId && names.get(step.skillId);
  if (name) return { kind: "skill", name, icon: Sparkles };
  if (tool === "run_shell" || tool === "shell") return { kind: "tool", name: "命令执行", icon: Terminal };
  if (tool === "read_file") return { kind: "tool", name: "读取文件", icon: Terminal };
  if (tool === "write_file") return { kind: "tool", name: "写入文件", icon: Terminal };
  if (tool === "list_dir") return { kind: "tool", name: "列出目录", icon: Terminal };
  if (tool === "unarchive") return { kind: "tool", name: "解压文件", icon: Terminal };
  if (tool && !["child_agent", "parallel_readonly_agents"].includes(tool)) {
    return { kind: "tool", name: tool, icon: Terminal };
  }
}

export function StepSkill({ steps, inline = false, summary = false, busy = false }: {
  steps: (DeployStep | undefined)[];
  inline?: boolean;
  summary?: boolean;
  busy?: boolean;
}) {
  const { t } = useTranslation();
  const seen = new Set<string>();
  return steps.map((step) => {
    const call = callLabel(step);
    if (!call || (inline && call.kind === "tool")) return null;
    const { icon: Icon, name, kind } = call;
    const key = kind + ":" + name;
    if (seen.has(key)) return null;
    seen.add(key);
    const text = kind === "mcp" ? name : t(name);
    const label = t(kind === "skill" ? "技能 · {{name}}" : "工具 · {{name}}", { name: text });
    if (inline) {
      return (
        <span key={key} data-testid="step-skill" className="extreme-step-skill-name shrink-0 text-fg-muted" title={label}>
          {text}
        </span>
      );
    }
    return (
      <span key={key} data-testid="step-skill" data-skill-summary={summary || undefined} title={label} aria-label={label}
        className={"inline-flex min-w-0 shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-11 font-medium leading-4 " +
          (summary ? "max-w-full whitespace-normal [overflow-wrap:anywhere] " : "max-w-[35%] ") +
          (kind === "tool" ? "bg-fg/[0.05] text-fg-muted" : "bg-accent/[0.08] text-accent")}>
        <Icon size={11} aria-hidden="true" className={kind === "tool" && (summary ? busy : step?.state === "running") ? "extreme-busy-terminal shrink-0" : "shrink-0"} />
        <span className={summary ? "min-w-0" : "truncate"}>{text}</span>
      </span>
    );
  });
}
