import type { ExtremeMessage } from "@/stores/extreme-store";
import type { TaskCardModel } from "./task-view";

type Part = NonNullable<ExtremeMessage["parts"]>[number];

// Select evidence once across the whole conversation. Keep it in the original
// turn so historical output never becomes a new instruction or authorization.
export function selectSessionEvidence(
  history: ExtremeMessage[],
  tasks: Record<string, TaskCardModel>,
  workspaceId: string,
  serverId: string | null,
  request: string,
  en: boolean,
) {
  const evidence = new Map<Part, string>();
  const terms = new Set(request.toLowerCase().match(/[a-z0-9_./-]{3,}|[\u3400-\u9fff]{2,}/g) ?? []);
  const candidates: { turn: ExtremeMessage; part: Part; priority: number }[] = [];
  const seen = new Set<string>();
  const indexes = new Map<string, Map<string, TaskCardModel["steps"][number]>>();
  for (let i = history.length - 1; i >= 0; i--) {
    const turn = history[i];
    const parts = turn.parts ?? [];
    for (let j = parts.length - 1; j >= 0; j--) {
      const part = parts[j];
      if (part.kind === "question") {
        evidence.set(part, sessionFacts([{ ...turn, parts: [part] }], tasks, workspaceId, serverId, en));
      }
      if (part.kind !== "step") continue;
      const task = tasks[part.taskId];
      if (!task || (task.workspaceId && task.workspaceId !== workspaceId) ||
          (task.serverId && task.serverId !== serverId)) continue;
      let index = indexes.get(part.taskId);
      if (!index) {
        index = new Map(task.steps.map(step => [step.id, step]));
        indexes.set(part.taskId, index);
      }
      const step = index.get(`agent-${part.stepIndex}`);
      if (!step || step.category === "internal" || !["success", "failed", "skipped"].includes(step.state)) continue;
      const key = `${part.taskId}:${part.stepIndex}`;
      if (seen.has(key)) continue;
      seen.add(key);
      const target = [step.title, step.command, step.cwd].join(" ").toLowerCase();
      const match = Array.from(terms).some(term => target.includes(term));
      const priority = candidates.length < 3 ? 4 : match ? 3
        : step.risk === "write" || step.risk === "danger" ? 2 : step.state === "failed" ? 1 : 0;
      candidates.push({ turn, part, priority });
    }
  }
  // Reserve most of the request for the user's actual conversation and live results.
  let remaining = 4_800;
  const included = new Set<string>();
  for (const { turn, part } of candidates.sort((a, b) => b.priority - a.priority)) {
    if (remaining < 64) break;
    const fact = sessionFacts([{ ...turn, parts: [part] }], tasks, workspaceId, serverId, en);
    if (!fact || included.has(fact) || fact.length > remaining) continue;
    included.add(fact);
    evidence.set(part, fact);
    remaining -= fact.length;
  }
  return { evidence, partial: included.size < candidates.length };
}

/** Rebuild historical choices and recorded results in their original order. */
export function sessionFacts(
  history: ExtremeMessage[],
  tasks: Record<string, TaskCardModel>,
  workspaceId: string,
  serverId: string | null,
  en = false,
  seenSteps = new Set<string>(),
): string {
  const facts: string[] = [];
  for (const message of history) {
    for (const part of message.parts ?? []) {
      if (part.kind === "question" && part.status === "answered" && part.answer) {
        const selected = part.answer.selected.map((id) =>
          part.question.options.find((option) => option.id === id)?.label ?? id,
        );
        if (part.answer.custom?.trim()) selected.push(part.answer.custom.trim());
        if (selected.length) facts.push(en ? `User selected: ${part.question.question} → ${selected.join(", ")}` : `用户选择：${part.question.question} → ${selected.join("、")}`);
      }
      if (part.kind !== "step") continue;
      const key = `${part.taskId}:${part.stepIndex}`;
      if (seenSteps.has(key)) continue;
      const task = tasks[part.taskId];
      if (!task || (task.workspaceId && task.workspaceId !== workspaceId) ||
          (task.serverId && task.serverId !== serverId)) continue;
      const step = task.steps.find((item) => item.id === `agent-${part.stepIndex}`);
      if (!step || !["success", "failed", "skipped"].includes(step.state)) continue;
      // 平台内部退回纠错从未触达服务器：不把内部噪声灌回后续轮次的模型上下文。
      if (step.category === "internal") continue;
      seenSteps.add(key);
      const status = en ? step.state : step.state === "success" ? "成功" : step.state === "failed" ? "失败" : "未执行";
      // Historical evidence only. Live results and explicitly quoted output stay intact.
      const excerpt = (value: string) => {
        const chars = Array.from(value);
        if (chars.length <= 480) return value;
        return chars.slice(0, 240).join("") + " … " + chars.slice(-240).join("");
      };
      const formatOutput = (label: string, value?: string) => {
        const text = value?.trim();
        if (!text) return "";
        const sample = excerpt(text);
        return `\n${label}：${sample}${sample !== text || step.truncated ? en ? "\n(truncated)" : "\n（输出已截断）" : ""}`;
      };
      const command = excerpt([step.server, step.cwd, step.command || step.title].filter(Boolean).join(" · "));
      facts.push(en ? `Operation (${status}): ${command}${step.exitCode != null ? ` · exit ${step.exitCode}` : ""}${formatOutput("stdout", step.stdout)}${formatOutput("stderr", step.stderr)}` : `操作记录（${status}）：${command}${step.exitCode != null ? ` · 退出码 ${step.exitCode}` : ""}${formatOutput("标准输出", step.stdout)}${formatOutput("错误输出", step.stderr)}`);
    }
  }
  return facts.join("\n\n");
}
