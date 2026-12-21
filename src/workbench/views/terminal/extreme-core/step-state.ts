/**
 * 一步操作**到底发生了什么**的唯一判定。
 *
 * 后端只有 `running / waiting / success / failed / skipped`，历史记录里还可能是
 * 缺字段的旧数据；界面要回答的是另一个问题：
 *
 * * 命令**确认没发出**（权限 / 用户拒绝 / 待确认时取消）→ 未执行；
 * * 命令**可能已经发出**，但没有可信结果（断线 / 超时 / 旧记录缺证据）→ 结果待核实；
 * * 真的跑过 → 成功 / 失败。
 *
 * 以前把 `skipped` 一律当成「已跳过」并算进"已执行"，才会出现
 * 「已执行 6 个步骤 · 6 个未执行」这种自相矛盾的标题。这里把来源、转移与
 * 文案分开：**只有能证明没发出才叫未执行**，其余按未知收尾。
 */
import type { DeployStep } from "./deploy-plan";
import type { MessageStepPart } from "./message-parts";
import type { ApprovalEntry } from "./view/types";
import { blockedNote, type Translate } from "./agent-steps";

/** 一行在界面上的真实状态（`pending` / `waiting` / `approved` / `running` 是过程态）。 */
export type StepOutcome =
  | "pending"
  | "waiting"
  | "approved"
  | "running"
  | "success"
  | "failed"
  | "unexecuted"
  | "unverified";

/** 这些代码能证明「命令没有发出」，界面可以据此说未执行并保留原因。 */
const UNEXECUTED_CODES = new Set([
  "read_only",
  "query_only",
  "user_denied",
  "expired",
  "cancelled",
  "not_started",
  "sudo",
  "permission",
  "withdrawn",
  "dependency",
  "preview_stale",
  "duplicate",
  "server_disconnected",
  "mcp_unavailable",
  "interrupted_pending",
]);

/** 这些代码说明「已经发出 / 无法确认」，只能收尾成结果待核实。 */
const UNKNOWN_CODES = new Set(["uncertain", "interrupted_unknown"]);

export interface StepOutcomeInput {
  step?: DeployStep;
  part: MessageStepPart;
  approval?: ApprovalEntry;
  /** 所属任务已进入终态：不允许再显示运行中。 */
  taskEnded?: boolean;
  /** 事件流对不上（断线 / 快照超时）：实时消息也不能当成完成。 */
  uncertain?: boolean;
}

/** 这条代码是否属于「结果未知」。 */
export function isUnknownBlocked(code: string | null | undefined): boolean {
  return Boolean(code && UNKNOWN_CODES.has(code.trim()));
}

/** 这条代码是否属于「命令确认没有发出」。 */
export function isUnexecutedBlocked(code: string | null | undefined): boolean {
  return Boolean(code && UNEXECUTED_CODES.has(code.trim()));
}

/**
 * 有没有「真的执行过」的痕迹。
 *
 * `elapsedMs > 0` / 有脚本 / 有输出 / 有退出码都只可能来自一次真实下发；
 * 它们出现时，`skipped` 只能解释成「结果后来丢了」，不能当成没执行。
 */
export function hasRunEvidence(step: DeployStep | undefined): boolean {
  if (!step) return false;
  return Boolean(
    step.script ||
      step.stdout ||
      step.stderr ||
      step.exitCode != null ||
      (step.elapsedMs ?? 0) > 0 ||
      step.category === "executed",
  );
}

function isDenied(input: StepOutcomeInput): boolean {
  return Boolean(
    input.part.denied ||
      input.part.internal ||
      input.step?.category === "denied" ||
      input.step?.category === "internal" ||
      input.approval?.phase === "denied",
  );
}

/**
 * 判定一行步骤的状态。
 *
 * 顺序有意为之：先处理**能证明没发出**的来源，再看是否已有终态结果，
 * 最后才按运行中 / 等待确认等过程态展示。
 */
export function stepOutcome(input: StepOutcomeInput): StepOutcome {
  const { step, approval, taskEnded = false, uncertain = false } = input;
  if (isDenied(input)) return "unexecuted";
  const blocked = step?.blocked;
  const unknown = isUnknownBlocked(blocked);
  // 中断前的完成结果只能当线索：服务器状态可能已经变化。
  if (step?.stale) return "unverified";
  if (unknown) return "unverified";
  /*
   * 结束 / 事件不可信时，没有任何终态证据的步骤不能留着"运行中"：
   * 有下发痕迹 → 待核实；连痕迹都没有但状态是 running，同样按未知处理。
   */
  if ((taskEnded || uncertain) && !step && !approval) return "unverified";
  if ((taskEnded || uncertain) && (step?.state === "running" || (!step && approval?.phase === "allowed"))) {
    return "unverified";
  }
  // 还在等用户确认：任务结束时可以确认命令没发出。
  if (approval && (approval.phase === "pending" || approval.phase === "sending" || approval.phase === "failed")) {
    return taskEnded || uncertain ? "unexecuted" : "waiting";
  }
  if (approval?.phase === "allowed" && (!step || step.state === "waiting" || step.state === "pending")) {
    return taskEnded || uncertain ? "unverified" : "approved";
  }
  const raw = step?.state ?? "pending";
  switch (raw) {
    case "success":
      return "success";
    case "failed":
      return "failed";
    case "running":
      return taskEnded || uncertain ? "unverified" : "running";
    case "waiting":
      return taskEnded || uncertain ? "unexecuted" : "waiting";
    case "pending":
      return taskEnded || uncertain ? "unexecuted" : "pending";
    case "skipped":
      if (isUnexecutedBlocked(blocked) && !hasRunEvidence(step)) return "unexecuted";
      // 旧记录没有分类也没有原因：不能替它断言"没执行"。
      return "unverified";
    default:
      return "unverified";
  }
}

/** 任务卡 / 历史列表（没有消息与审批上下文）用的同一套判定。 */
export function deployStepOutcome(
  step: DeployStep,
  options: { ended?: boolean; uncertain?: boolean } = {},
): StepOutcome {
  return stepOutcome({
    step,
    part: { kind: "step", id: step.id, taskId: "", stepIndex: 0 },
    taskEnded: options.ended ?? true,
    uncertain: options.uncertain ?? false,
  });
}

export interface StepTally {
  total: number;
  /** 确认执行过（成功 + 失败）。 */
  executed: number;
  success: number;
  failed: number;
  unexecuted: number;
  unverified: number;
  /** 仍在进行（运行中 / 待确认 / 已批准 / 待执行）。 */
  active: number;
}

/** A failed investigation may still have verified evidence. It remains
 * unsuccessful for execution and recovery decisions. */
export function partialChild(step?: DeployStep): boolean {
  return step?.sourceTool === "child_agent" && step.state === "failed" &&
    (step.childRun?.partial ?? Boolean(step.stderr?.startsWith("Partial result:")));
}

export function tallyOutcomes(outcomes: StepOutcome[]): StepTally {
  const tally: StepTally = {
    total: outcomes.length,
    executed: 0,
    success: 0,
    failed: 0,
    unexecuted: 0,
    unverified: 0,
    active: 0,
  };
  for (const outcome of outcomes) {
    switch (outcome) {
      case "success":
        tally.success += 1;
        tally.executed += 1;
        break;
      case "failed":
        tally.failed += 1;
        tally.executed += 1;
        break;
      case "unexecuted":
        tally.unexecuted += 1;
        break;
      case "unverified":
        tally.unverified += 1;
        break;
      default:
        tally.active += 1;
    }
  }
  return tally;
}

/** 已收尾的项数（成功 + 失败 + 未执行 + 待核实）。 */
export function settledCount(tally: StepTally): number {
  return tally.success + tally.failed + tally.unexecuted + tally.unverified;
}

/**
 * 展开详情时的真实分布，例如「2 项成功 · 1 项失败 · 3 项未执行」。
 *
 * 顺序固定：成功 → 失败 → 未执行 → 待核实。为 0 的项不出现；全为 0 时为空。
 */
export function distributionLabels(tally: StepTally, t: Translate): string[] {
  return [
    tally.success > 0 ? t("{{count}} 项成功", { count: tally.success }) : "",
    tally.failed > 0 ? t("{{count}} 项失败", { count: tally.failed }) : "",
    ...attentionLabels(tally, t),
  ].filter(Boolean);
}

/** 收起阶段时仍需区分未执行和结果未知，避免误以为操作已经生效。 */
export function attentionLabels(tally: StepTally, t: Translate): string[] {
  return [
    tally.unexecuted > 0 ? t("{{count}} 项未执行", { count: tally.unexecuted }) : "",
    tally.unverified > 0 ? t("{{count}} 项结果待核实", { count: tally.unverified }) : "",
  ].filter(Boolean);
}

/** 一行状态文案。`denied` 时明确写「已拒绝 · 未执行」。 */
export function outcomeStatusText(
  outcome: StepOutcome,
  input: { step?: DeployStep; part: MessageStepPart; approval?: ApprovalEntry },
  t: Translate,
): string {
  if (outcome === "unverified") return t("结果待核实");
  if (outcome === "unexecuted") {
    if (input.step?.blocked === "withdrawn") return `${t("已撤回")} · ${t("未执行")}`;
    const userDenied = Boolean(input.part.denied || input.approval?.phase === "denied");
    if (userDenied) return `${t("已拒绝")} · ${t("未执行")}`;
    return t("未执行");
  }
  switch (outcome) {
    case "approved":
      return t("已批准，等待执行");
    case "waiting":
      return t("等待你的确认");
    case "success":
      return t("已完成");
    case "failed":
      return t("失败");
    case "pending":
      return input.step ? t("待执行") : "";
    default:
      return "";
  }
}

/**
 * 「未执行」的具体原因（收起状态也露出一行）。
 *
 * 只写**有来源**的原因：后端结构化 `blocked` 代码、用户拒绝、待确认时结束。
 * 旧记录没有证据时返回空串，不编理由 —— 状态本身已经说「结果待核实」。
 */
export function unexecutedReason(
  input: { step?: DeployStep; part: MessageStepPart; approval?: ApprovalEntry },
  t: Translate,
): string {
  if (input.approval?.phase === "denied" || input.part.denied) {
    return t("你拒绝了这个操作，没有执行");
  }
  const note = blockedNote(input.step, t);
  if (note) return note;
  if (
    input.approval &&
    (input.approval.phase === "pending" ||
      input.approval.phase === "sending" ||
      input.approval.phase === "failed")
  ) {
    return t("等待确认时任务结束，命令没有发出");
  }
  if (input.step?.category === "internal" || input.part.internal) {
    return t("Work 模式在执行前退回了这一步，命令没有发到服务器");
  }
  if (input.step?.state === "pending" || input.step?.state === "waiting") {
    return t("任务结束前没有开始执行，命令没有发出");
  }
  return "";
}
