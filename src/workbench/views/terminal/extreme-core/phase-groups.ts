import type { AgentPlan } from "@/api/types/agent";
import type { AgentStepItem } from "./AgentStepRow";
import type { MessageNotePart, MessageQuestionPart, MessageServiceListPart, MessageTextPart } from "./message-parts";
import { progressNote } from "./step-progress";
import type { Translate } from "./agent-steps";

export type TurnBlock =
  | { kind: "text"; part: MessageTextPart }
  | { kind: "note"; part: MessageNotePart }
  | { kind: "question"; part: MessageQuestionPart }
  | { kind: "database-card"; part: import("./database-turn").DatabasePart }
  | { kind: "service-list"; part: MessageServiceListPart }
  | { kind: "steps"; items: AgentStepItem[]; closed?: boolean; sections?: AgentStepItem[][]; objective?: string }
  /** 平台内部纠错：命令没有执行，收纳成一条可展开的记录。 */
  | { kind: "internal"; items: AgentStepItem[] };


type Run = Extract<TurnBlock, { kind: "steps" }>;

// Flat historical plans have no parent identity. Keep their sequence, using
// only explicit probe/action transitions, never a guessed command boundary.
function objectiveIndex(plan?: AgentPlan) {
  const index = new Map<string, string>();
  for (const step of plan?.steps ?? []) {
    if (step.superseded) continue;
    const title = progressNote(step.phase);
    if (title) index.set(step.id, title);
    else if (step.kind === "probe" || step.kind === "action") index.set(step.id, "#" + step.kind);
  }
  return index;
}

function description(run: Run, key: string | undefined, plan: AgentPlan | undefined, t: Translate, afterProse: boolean) {
  if (key && key !== "#probe" && key !== "#action") return key;
  const first = run.items[0];
  const stepId = first.part.planStepId;
  if (stepId && run.items.every(item => item.part.planStepId === stepId)) {
    const step = plan?.steps.find(item => item.id === stepId && !item.superseded);
    const title = progressNote(step?.title);
    if (title) return title;
  }
  // A group note is reliable only within its own group. Never let the first
  // command or tool name become the heading of an entire historic turn.
  if (!afterProse && first.part.groupId && run.items.every(item => item.part.groupId === first.part.groupId)) {
    const note = progressNote(first.note, first.step);
    if (note) return note;
  }
  if (!run.sections) return;
  if (key === "#action") return t("执行变更");
  if (key === "#probe" || run.items.every(item => item.step?.risk === "read")) {
    return run.items.some(item => ["read_file", "list_dir"].includes(item.step?.sourceTool ?? ""))
      ? t("检查文件与运行环境") : t("核对运行状态");
  }
  if (plan && !plan.steps.some(step => step.phase && !step.superseded)) {
    return progressNote(plan.summary);
  }
}

// Keep the original execution groups as drill-down sections. A tool batch,
// change of risk or parallel dispatch should not create another top-level row.
export function compactTimeline(blocks: TurnBlock[], plan: {taskId: string; value: AgentPlan} | undefined, t: Translate) {
  const objectives = objectiveIndex(plan?.value);
  let current: string | undefined;
  const finish = () => {
    if (!run) return;
    const prose = result[result.length - 2];
    const matchingPlan = plan?.taskId === run.items[0].part.taskId ? plan.value : undefined;
    const title = description(run, current, matchingPlan, t, prose?.kind === "text");
    if (title && !(prose?.kind === "text" && prose.part.text.includes(title))) run.objective = title;
  };
  const result: TurnBlock[] = [];
  let run: Run | undefined;
  for (const block of blocks) {
    if (block.kind !== "steps" || block.items[0].part.databaseStep ||
        block.items.some(item => item.step?.state === "waiting" || (item.approval && !item.approval.closed))) {
      finish();
      result.push(block);
      run = undefined;
      continue;
    }
    const { taskId, planStepId } = block.items[0].part;
    const key = plan?.taskId === taskId && planStepId ? objectives.get(planStepId) : undefined;
    const server = block.items[0].step?.serverId;
    const priorServer = run?.items[0].step?.serverId;
    if (!run || run.items[0].part.taskId !== taskId || (key && key !== current) ||
        (server && priorServer && server !== priorServer)) {
      finish();
      current = key;
      run = { ...block };
      result.push(run);
      continue;
    }
    if (!run.sections) {
      run.sections = [run.items];
      run.items = run.items.slice();
    }
    run.sections.push(block.items);
    run.items.push(...block.items);
    run.closed = block.closed;
  }
  finish();
  return result;
}
