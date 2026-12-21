import type { Translate } from "./agent-steps";
import type { AgentStepItem } from "./AgentStepRow";
import type { StepOutcome } from "./step-state";

type Receipt = AgentStepItem & { outcome: StepOutcome };

// A summary describes observed work, never the planned total. The caller
// removes dispatch envelopes when individual child receipts are present.
export function activitySummary(rows: Receipt[], t: Translate) {
  const files = new Set<string>();
  let commands = 0,
    reads = 0,
    children = 0,
    other = 0,
    total = 0,
    runningChildren = 0;
  let editing = false,
    running = false,
    reading = false,
    working = false;
  for (const { part, step, outcome } of rows) {
    const active = outcome === "running";
    if (!active && outcome !== "success" && outcome !== "failed") continue;
    total++;
    const tool = step?.sourceTool;
    if (tool === "run_shell" || tool === "shell" || (!tool && step?.command)) {
      commands++;
      running ||= active;
    } else if (tool === "write_file" && step?.remotePath && outcome !== "failed") {
      files.add(JSON.stringify([step.serverId ?? step.sessionId ?? step.server, step.remotePath]));
      editing ||= active;
    } else if (tool === "read_file" && outcome !== "failed") {
      reads++;
      reading ||= active;
    } else if (tool === "child_agent") {
      children++;
      if (active) runningChildren++;
    } else if (!part.databaseStep) {
      other++;
      working ||= active;
    }
  }
  const fragments = [
    files.size &&
      (editing
        ? t("正在编辑 {{n}} 个文件", { n: files.size, count: files.size })
        : t("编辑了 {{n}} 个文件", { n: files.size, count: files.size })),
    commands &&
      (running
        ? t("正在执行 {{n}} 条命令", { n: commands, count: commands })
        : t("执行了 {{n}} 条命令", { n: commands, count: commands })),
    reads && (reading ? t("正在读取文件 {{n}} 次", { n: reads }) : t("读取文件 {{n}} 次", { n: reads })),
    children &&
      (runningChildren ? t("{{n}} 个子任务执行中", { n: runningChildren }) : t("{{n}} 个子任务", { n: children })),
    other &&
      (working ? t("正在执行 {{n}} 个操作", { n: other }) : t("执行了 {{n}} 项操作", { n: other, count: other })),
  ].filter(Boolean);
  const active = running || editing || reading || working || runningChildren > 0;
  return {
    label:
      fragments.length > 2
        ? active
          ? t("正在执行 {{n}} 个操作", { n: total })
          : t("累计 {{n}} 项操作", { n: total })
        : fragments.join(" · "),
    detail: fragments.join(" · "),
    icon: files.size ? "edit" : commands ? "command" : reads ? "read" : "other",
    active,
  } as const;
}
