import { COMMAND_NAMES } from "../completion/providers/command";
import type { Translate } from "./agent-steps";
import { genericCommandTitle } from "./command-presentation";
import type { DeployStep } from "./deploy-plan";
import type { MessageStepPart } from "./message-parts";
import { stripInternalPlanChatter } from "./turn-wait-state";

const descriptions = new Map(COMMAND_NAMES.map(({ name, about }) => [name, about]));

// Mirror runner/stages.rs for old snapshots and models that reuse one step.
// This is a presentation limit, never a new plan step or an execution result.
const MAX_STAGE_ACTIONS = 8;
type Operation = { part: MessageStepPart; step?: DeployStep };

export function continuesStage(rows: Operation[], next: Operation) {
  const first = rows[0].part;
  if (rows.length >= MAX_STAGE_ACTIONS || first.groupId !== next.part.groupId ||
      first.planStepId !== next.part.planStepId) return false;
  const step = next.step;
  if (!step) return true;
  return !rows.some(({ step: prior }) =>
    (prior?.serverId && step.serverId && prior.serverId !== step.serverId) ||
    (prior?.risk && step.risk && (prior.risk === "read") !== (step.risk === "read")));
}

// A note belongs to the whole operation group. Only use a short, public
// description here. The runner also produces notes that just echo a script.
export function progressNote(note: string | undefined, step?: DeployStep) {
  if (!note) return;
  const text = stripInternalPlanChatter(note).trim();
  if (!text || text.length > 120 || /[\r\n`]|&&|\|\||[<>]|\$\(|\b(?:intent|taskId|stepIndex|callId)\b/i.test(text)) return;
  if (/^(?:先执行|先无法判断|Running .* first$|This step:|这一步要做|内部调整)/i.test(text)) return;
  const title = step?.title.trim();
  const command = step?.command?.trim();
  if (text === title || text === "先" + title || (command && (text.includes(command) || command.startsWith(text)))) return;
  return text;
}

// Display only. Never use the command dictionary to determine permissions,
// actual command effects or results. Compound scripts don't have a single purpose.
export function compactStepTitle(label: string, step: DeployStep | undefined, t: Translate) {
  const command = step?.command?.trim();
  if (!command || (step?.sourceTool && !["shell", "run_shell"].includes(step.sourceTool))) return label;
  const prefix = label.trim().replace(/(?:…|\.\.\.)$/, "");
  const executable = command.match(/^([a-zA-Z][\w.-]{0,30})(?:\s|$)/)?.[1];
  if (!command.startsWith(prefix) && !genericCommandTitle(label) &&
      !(executable && (label === "执行 " + executable || label === "Run " + executable))) return label;

  const simple = !/[;&|`\n]|\$\(/.test(command);
  const about = simple && executable && descriptions.get(executable);
  const description = about ? t(about) : t("执行命令");
  if (!executable) return description;
  // A short flag such as uname -a is useful. Keep arguments, paths and
  // pipeline contents in the expandable record.
  const hint = simple && /^[\w.-]+(?:\s+--?[a-zA-Z]{1,6})?$/.test(command) ? command : executable;
  return description + " · " + hint;
}
