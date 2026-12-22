/**
 * 超能对话单轮的**等待状态判定**、**内部计划话术过滤**与**未执行计划收束摘要**（纯函数）。
 *
 * 设计原则：
 * 1. 只表达后端可证实的运行事实：
 *    - 后端已确认排队 (`queued`) → 「等待执行…」
 *    - 已收到计划且后端正在请求模型决定下一步 (`model_requesting`) → 「正在准备执行…」
 *    - 仅能确认本轮仍在处理（含已收到计划但未确认模型请求 / 排队） → 「正在处理…」
 *    - 无计划时，明确请求模型决定下一步 → 「正在思考」；已完成计划 → 「正在整理结果」
 * 2. 同一轮任何时刻最多一个等待提示：已有运行中/待确认步骤、开放中的工具批次或待回答提问时一律撤掉。
 * 3. 计划登记属于内部过程，默认从正文省略，但保留有用的进度说明（如「我先并行检查服务状态和错误日志。」）。
 */

import type { AgentPlan, AgentRuntimePhase } from "@/api/types/agent";
import type { MessagePart } from "./message-parts";
import type { TaskCardModel } from "./task-view";

export type TurnWaitLabelKey =
  | "正在压缩上下文"
  | "正在重连模型服务…"
  | "服务器连接断开，正在重连…"
  | "正在思考"
  | "正在准备执行…"
  | "正在处理…"
  | "等待执行…"
  | "正在整理结果";

export interface TurnWaitInput {
  allowWait: boolean;
  streaming: boolean;
  taskEnded: boolean;
  hasActiveStep: boolean;
  /** 最后一个步骤组批次尚未收到 `tool_batch_finished`：此时步骤行自身承担执行中反馈，不重复出 loader。 */
  hasOpenStepBatch: boolean;
  betweenTools?: boolean;
  waitingQuestion: boolean;
  /** 前端分批渐显缓冲仍在吐字期间：保持正文状态，不切回等待提示。 */
  isRevealingText?: boolean;
  /** 当前末尾确实是正在持续追加/停顿的正文段（区别于此前已写完的进度说明）。 */
  isStreamingText?: boolean;
  hasVisibleContent: boolean;
  /**
   * 本轮是否有可见的任务步骤（任务列表里的执行项）。
   *
   * 只有确实跑过工具、留下步骤时，「工具批次结束」才意味着"在写结论"，
   * 这时才值得显示「正在整理结果」；纯文字回复没有步骤，该提示只会让
   * 收尾阶段空转闪烁。`undefined` 表示调用方不关心（保持旧行为）。
   */
  hasSteps?: boolean;
  plan?: AgentPlan | null;
  latestPartKind?: MessagePart["kind"] | null;
  runtimePhase?: AgentRuntimePhase | null;
}

const UNEXECUTED_PLAN_STATES = new Set(["pending", "waiting", "skipped"]);
const PENDING_PLAN_STATES = new Set(["pending", "waiting", "running", "verifying"]);
const PRIVATE_TEXT_PHASES = new Set(["analysis", "reasoning"]);

/**
 * 判断一段文本是否已包含对用户可见的有效正文：
 * - 私有推理（`analysis` / `reasoning`）、纯空白增量、被过滤掉的内部计划登记话术都不算正文开始。
 */
export function hasVisibleProse(
  text: string | null | undefined,
  options?: { verbose?: boolean; phase?: string | null },
): boolean {
  if (!text) return false;
  if (options?.phase && PRIVATE_TEXT_PHASES.has(options.phase)) return false;
  const cleaned = options?.verbose ? text : stripInternalPlanChatter(text);
  return cleaned.trim().length > 0;
}

/** 判断计划是否仍有尚未落定的步骤（忽略修订后被替换的 `superseded` 步骤）。 */
export function hasPendingPlanSteps(plan?: AgentPlan | null): boolean {
  if (!plan) return false;
  return plan.steps.some((step) => !step.superseded && PENDING_PLAN_STATES.has(step.state));
}

/** Only preview a pending successor of the displayed stage in the latest plan. */
export function nextPlannedAction(plan: AgentPlan, currentId?: string): string | undefined {
  if (!currentId) return;
  const steps = plan.steps.filter(step => !step.superseded);
  const index = steps.findIndex(step => step.id === currentId);
  if (index < 0 || !["running", "verifying", "done"].includes(steps[index].state)) return;
  // A parallel stage or outstanding decision does not establish a sequential next step.
  if (steps.some((step, i) => i !== index && ["running", "verifying", "waiting"].includes(step.state))) return;
  const next = steps.slice(index + 1).find(step => step.state === "pending");
  return next?.title.trim() || undefined;
}

/** 计算本轮回复唯一有效的等待提示文案键；返回 `null` 表示当前不应显示等待 loader。 */
function betweenToolWait(runtimePhase?: string | null): TurnWaitLabelKey {
  if (runtimePhase === "compacting") return "正在压缩上下文";
  if (runtimePhase === "model_reconnecting") return "正在重连模型服务…";
  if (runtimePhase === "ssh_reconnecting") return "服务器连接断开，正在重连…";
  if (runtimePhase === "model_requesting") return "正在思考";
  return runtimePhase === "queued" ? "等待执行…" : "正在处理…";
}

export function resolveTurnWaitLabel(input: TurnWaitInput): TurnWaitLabelKey | null {
  if (
    !input.allowWait ||
    !input.streaming ||
    input.taskEnded ||
    input.hasActiveStep ||
    input.waitingQuestion ||
    input.isRevealingText ||
    input.isStreamingText
  ) {
    return null;
  }

  if (input.hasOpenStepBatch) return input.betweenTools ? betweenToolWait(input.runtimePhase) : null;
  if (input.runtimePhase === "compacting") return "正在压缩上下文";
  if (input.runtimePhase === "model_reconnecting") return "正在重连模型服务…";
  if (input.runtimePhase === "ssh_reconnecting") return "服务器连接断开，正在重连…";
  const pendingPlan = hasPendingPlanSteps(input.plan);

  if (input.runtimePhase === "queued") {
    return "等待执行…";
  }

  if (!input.hasVisibleContent) {
    if (pendingPlan) {
      return input.runtimePhase === "model_requesting" ? "正在准备执行…" : "正在处理…";
    }
    return "正在思考";
  }

  if (pendingPlan) {
    return input.runtimePhase === "model_requesting" ? "正在准备执行…" : "正在处理…";
  }

  // 已结束一批工具不代表不会再调用工具。下一次模型请求在没有明确计划时保持思考态。
  if (input.runtimePhase === "model_requesting" && !input.plan?.steps.length) {
    return "正在思考";
  }

  // 无待执行计划且末尾是正文：
  // - 同一段正文流式输出或中途短暂停顿时，runtimePhase 为空，保持正文态、绝不靠静默计时重新挂提示；
  // - 只有收到新一轮明确的模型请求阶段事件（runtimePhase === "model_requesting"）才在旧正文下方展示下一阶段等待提示。
  if (input.latestPartKind === "text") {
    if (input.runtimePhase !== "model_requesting") return null;
    return input.hasSteps ? "正在整理结果" : "正在思考";
  }

  // A service card can arrive after the batch boundary, before the closing reply.
  if (input.latestPartKind === "service-list" && input.runtimePhase === "model_requesting") {
    return input.hasSteps ? "正在整理结果" : "正在思考";
  }

  if (input.latestPartKind === "tool-batch-end") {
    // 纯文字轮次没有任务步骤：不再挂「正在整理结果」，避免收尾时反复闪动。
    return input.hasSteps === false ? null : "正在整理结果";
  }

  return null;
}

/** 整句仅在播报内部计划登记的句子（中/英文）。 */
const STANDALONE_PLAN_REGISTER =
  /^(?:(?:我)?(?:先|已)?(?:为本轮|为您|帮你|为你)?(?:登记|注册|提交)(?:一下|了)?(?:执行)?计划|计划已(?:登记|注册|提交)(?:[（(][^）)\n]{0,80}[）)])?(?:[：:][^\n。！？!?]{0,80})?|plan\s+(?:recorded|registered|submitted)(?:\s*\([^)\n]{0,80}\))?(?:\s*:[^\n.!?]{0,80})?)[。．.!！；;]*$/i;

/** 句首带内部计划登记前缀、后接真实进度说明（例如「计划已登记，我先并行检查服务状态和错误日志。」或「先登记计划，然后并行排查」）。 */
const LEADING_PLAN_REGISTER =
  /^(?:(?:我)?(?:先|已)?(?:为本轮|为您|帮你|为你)?(?:登记|注册|提交)(?:一下|了)?(?:执行)?计划|计划已(?:登记|注册|提交)(?:[（(][^）)\n]{0,80}[）)])?(?:[：:][^\n。！？!?，,;；]{0,80})?|plan\s+(?:recorded|registered|submitted)(?:\s*\([^)\n]{0,80}\))?)(?:[，,、；;。．.：:\s]+(?:然后|接着|随后|接下来|再|and\s+then|then)?[，,\s]*)/i;

function stripPlanChatterInLine(line: string): string {
  const trimmed = line.trim();
  if (!trimmed) return line;
  if (STANDALONE_PLAN_REGISTER.test(trimmed)) return "";
  const leading = LEADING_PLAN_REGISTER.exec(trimmed);
  if (leading) {
    const rest = trimmed.slice(leading[0].length).trimStart();
    if (!rest) return "";
    // 保留原行缩进（若有）与后续真实进度说明。
    const indent = line.slice(0, line.length - line.trimStart().length);
    return `${indent}${rest}`;
  }
  return line;
}

/**
 * 默认正文省略「计划已登记」等内部过程播报，同时保留后续有用的进度说明，
 * 且绝不触碰代码围栏（``` / ~~~）内的任何内容。
 */
export function stripInternalPlanChatter(text: string): string {
  if (!text) return text;
  // 快速路径：不含相关关键字时直接返回原字符串引用，零额外分配。
  if (
    !text.includes("计划") &&
    !/plan\s+(?:recorded|registered|submitted)/i.test(text)
  ) {
    return text;
  }

  const lines = text.split("\n");
  const out: string[] = [];
  let openFence: string | null = null;

  for (const line of lines) {
    const fenceMatch = /^[ \t]{0,3}(`{3,}|~{3,})([^\n]*)$/.exec(line);
    if (fenceMatch) {
      const marker = fenceMatch[1];
      const rest = fenceMatch[2] ?? "";
      if (!openFence) {
        openFence = marker;
      } else if (
        marker[0] === openFence[0] &&
        marker.length >= openFence.length &&
        rest.trim() === ""
      ) {
        openFence = null;
      }
      out.push(line);
      continue;
    }

    if (openFence) {
      out.push(line);
      continue;
    }

    const cleaned = stripPlanChatterInLine(line);
    if (cleaned === "" && line.trim() !== "") {
      // 该行整行都是内部计划登记播报：直接省略，不留多余空行。
      continue;
    }
    out.push(cleaned);
  }

  return out.join("\n").replace(/^\n+/, "").replace(/\n{3,}/g, "\n\n");
}

export interface UnfinishedPlanSummary {
  attempted?: boolean;
  count: number;
  reason: string | null;
}

function firstNonEmptyLine(value: string | null | undefined): string {
  if (!value) return "";
  for (const line of value.split("\n")) {
    const trimmed = line.trim();
    if (trimmed) return trimmed;
  }
  return "";
}

/**
 * 本轮结束但计划仍有待执行步骤时，统计未执行步数并提取真实的阻塞原因（绝不编造）。
 */
export function summarizeUnfinishedPlan(input: {
  plan?: AgentPlan | null;
  streaming: boolean;
  taskEnded: boolean;
  task?: TaskCardModel;
  interruptReason?: string | null;
}): UnfinishedPlanSummary | null {
  if (input.streaming || !input.taskEnded || !input.plan) return null;
  const activeSteps = input.plan.steps.filter((step) => !step.superseded);
  if (activeSteps.length === 0) return null;

  const unexecuted = activeSteps.filter((step) => UNEXECUTED_PLAN_STATES.has(step.state));
  if (unexecuted.length === 0) return null;

  const explicitInterrupt = firstNonEmptyLine(input.interruptReason);
  const outcomeReason =
    input.task?.outcome && input.task.outcome.level !== "verified"
      ? firstNonEmptyLine(input.task.outcome.reason)
      : "";
  const blockedStepReason = (() => {
    const steps = input.task?.steps ?? [];
    for (let i = steps.length - 1; i >= 0; i -= 1) {
      const step = steps[i];
      if (step.category === "internal") continue;
      if (step.state === "failed" || step.category === "denied") {
        const line = firstNonEmptyLine(step.stderr) || firstNonEmptyLine(step.detail);
        if (line) return line;
      }
    }
    return "";
  })();
  const terminalResultReason =
    input.task &&
    (input.task.status === "failed" ||
      input.task.status === "interrupted" ||
      input.task.status === "cancelled")
      ? firstNonEmptyLine(input.task.result)
      : "";

  const reason =
    explicitInterrupt || outcomeReason || blockedStepReason || terminalResultReason || null;
  const attempted = unexecuted.some((item) => input.task?.steps.some((step) =>
    step.planStepId === item.id && step.category !== "internal" && step.category !== "denied" &&
    (step.state === "success" || step.state === "failed" || step.stale)));
  return { count: unexecuted.length, reason, ...(attempted ? { attempted: true } : {}) };
}
