/**
 * Agent 事件 → 任务卡步骤的**唯一映射**（纯函数，便于单测）。
 *
 * 三个入口（实时事件、重进时的快照、历史记录）都收敛到同一套
 * `DeployStep[]`：卡片、历史详情、右栏读到的是同一个东西，不会出现
 * "聊天里 3 步、历史里 5 步"这种对不上的情况。
 */
import type {
  AgentEvent,
  AgentOutcome,
  AgentRuntimePhase,
  AgentSnapshot,
  AgentStep,
} from "@/api/types/agent";
import { commandPresentation } from "./command-presentation";
import type { DeployStep, StepState } from "./deploy-plan";
import { kindOfGoal, settleTerminalSteps, titleOf, type TaskCardModel } from "./task-view";
import { modelErrorLabel } from "./reply-recovery";
import { isTerminal, type TaskKind, type TaskStatus } from "./task";

export type Translate = (key: string, options?: Record<string, unknown>) => string;
export type StepCategory = "internal" | "executed" | "denied";

/**
 * 步骤类别（缺失 = 旧记录）。
 *
 * 缺字段时**不能**当成 `internal`：老数据没有分类，必须按"真实执行"保守展示，
 * 否则一次正常的历史失败会被当成平台内部纠错隐藏掉。
 */
export function stepCategory(step: Pick<AgentStep, "category"> | undefined): StepCategory | undefined {
  const value = step?.category;
  return value === "internal" || value === "executed" || value === "denied" ? value : undefined;
}

export function isInternalStep(step: Pick<AgentStep, "category"> | undefined): boolean {
  return stepCategory(step) === "internal";
}

/** 步骤在卡片上的状态（`waiting` 表示等用户确认）。 */
function stepState(state: string | undefined): StepState {
  switch (state) {
    case "running":
      return "running";
    case "waiting":
      return "waiting";
    case "success":
      return "success";
    case "failed":
      return "failed";
    case "skipped":
      return "skipped";
    default:
      return "pending";
  }
}

/** 一个空步骤（事件只给了 taskId / index 时兜底）。 */
function blankStep(index: number, event: AgentEvent): AgentStep {
  return {
    index,
    callId: event.callId ?? "",
    tool: event.tool ?? "",
    skillId: event.skillId,
    path: event.path ?? null,
    risk: event.risk ?? "read",
    state: event.state ?? "running",
    command: event.command ?? "",
    script: event.script ?? null,
    summary: event.summary ?? null,
    stdout: "",
    stderr: "",
    exitCode: null,
    cwd: event.cwd ?? "",
    truncated: false,
    backupPath: null,
    rollback: null,
    impact: event.impact ?? null,
    changeId: event.changeId ?? null,
    elapsedMs: 0,
    childUsage: event.childUsage ?? null,
    server: event.server ?? null,
    serverId: event.serverId ?? null,
    sessionId: event.sessionId ?? null,
    childId: event.childId ?? null,
    childRun: event.childRun,
    childGoal: event.childRun?.goal ?? null,
    childDependsOn: event.childRun?.dependsOn ?? [],
    stale: event.stale ?? false,
    planStepId: event.planStepId ?? null,
    groupId: event.groupId ?? null,
    category: stepCategory(event),
    blocked: event.blocked ?? null,
  };
}

/**
 * 把一条事件合并进步骤列表（返回新数组）。
 *
 * * `tool_started` / `approval_required`：新建或覆盖该 index 的元信息；
 * * `tool_output`：**追加** stdout / stderr（界面边收边长）；
 * * `tool_finished`：整条替换（后端有完整输出，避免增量和完整值对不上）。
 */
export function mergeAgentStep(steps: AgentStep[], event: AgentEvent): AgentStep[] {
  if (event.stepIndex === undefined) return steps;
  const index = event.stepIndex;
  /*
   * 关联顺序：**步骤序号优先，调用 ID 作为兜底**。
   *
   * 后端在一条任务里递增分配 index（续跑从历史之后继续），所以 index 就是
   * 这一行的身份；事件里的 callId 可能来自更早的一次调用（重放 / 乱序），
   * 单凭它反而会把结果写到另一行。只有 index 找不到时才按 callId 认领。
   */
  const byIndex = steps.findIndex((step) => step.index === index);
  const byCall = event.callId
    ? steps.findIndex((step) => step.callId && step.callId === event.callId)
    : -1;
  const position = byIndex >= 0 ? byIndex : byCall;
  const current = position >= 0 ? steps[position] : blankStep(index, event);
  /*
   * 完成事件可能乱序 / 重复到达（子任务并发结束时尤其明显）：
   * * 终态之后不再接受 `tool_started` / `tool_output`，不能把完成改回运行中；
   * * 运行中收到旧的 `pending` 也不回退到队列；
   * * 已经确认的 success / failed 不被迟到的另一个终态改写。
   */
  const terminal = ["success", "failed", "skipped"].includes(current.state);
  if (position >= 0 && event.kind === "tool_started" &&
      (terminal || (current.state === "running" && event.state === "pending"))) return steps;
  if (position >= 0 && event.kind === "tool_output" && terminal) return steps;

  if (event.kind === "child_progress" && (terminal || !event.childRun)) return steps;
  if (event.childRun && current.childRun && position >= 0 &&
      (event.childRun.id !== current.childRun.id ||
        (event.kind !== "tool_finished" && event.childRun.revision < current.childRun.revision))) return steps;
  let next: AgentStep;
  if (event.kind === "tool_output") {
    next = {
      ...current,
      stdout: current.stdout + (event.stdout ?? ""),
      stderr: current.stderr + (event.stderr ?? ""),
    };
  } else if (event.kind === "tool_finished") {
    const category =
      event.category === undefined || event.category === null
        ? current.category
        : stepCategory(event);
    /*
     * 真正的执行结果到了：`skipped` 只是"没拿到结果"时的收尾，不是服务器事实。
     * 清掉中断留下的 stale / blocked，否则界面仍会把它当成"结果待核实"。
     * 权限拒绝 / 内部纠错仍保留各自的类别与原因。
     */
    const resolved =
      (event.state === "success" || event.state === "failed") &&
      event.category !== "denied" &&
      event.category !== "internal" &&
      !event.blocked;
    const confirmed =
      current.state === "success" || current.state === "failed"
        ? current.state
        : (event.state ?? "success");
    next = {
      ...current,
      tool: event.tool || current.tool,
      skillId: event.skillId ?? current.skillId,
      // 终态事件不能把步骤改回 running/pending（乱序 / 重复事件防护）。
      state:
        event.state === "running" || event.state === "pending"
          ? current.state
          : confirmed,
      stdout:
        event.stdout !== undefined && event.stdout !== null ? event.stdout : current.stdout,
      stderr:
        event.stderr !== undefined && event.stderr !== null ? event.stderr : current.stderr,
      exitCode: event.exitCode === undefined ? current.exitCode : event.exitCode,
      cwd: event.cwd ?? current.cwd,
      truncated: event.truncated ?? current.truncated,
      backupPath: event.backupPath ?? current.backupPath,
      rollback: event.rollback ?? current.rollback,
      impact: event.impact ?? current.impact,
      script: event.script ?? current.script,
      summary: event.summary ?? current.summary,
      changeId: event.changeId ?? current.changeId,
      elapsedMs: event.elapsedMs ?? current.elapsedMs,
      childUsage: event.childUsage ?? current.childUsage,
      server: event.server ?? current.server,
      serverId: event.serverId ?? current.serverId,
      sessionId: event.sessionId ?? current.sessionId,
      childId: event.childId ?? current.childId,
      stale: event.stale !== undefined ? event.stale : resolved ? false : current.stale,
      // 分类跟着终态事件走；旧后端没带就保留已有值（不猜成内部纠错）。
      category,
      // 同一条命令的终态才是"没执行"的权威来源；没带就保留原值。
      blocked: resolved ? null : event.blocked ?? current.blocked,
    };
  } else {
    next = {
      ...current,
      ...(event.tool ? { tool: event.tool } : {}),
      ...(event.skillId ? { skillId: event.skillId } : {}),
      ...(event.path !== undefined ? { path: event.path } : {}),
      ...(event.risk ? { risk: event.risk } : {}),
      ...(event.state ? { state: event.state } : {}),
      ...(event.command ? { command: event.command } : {}),
      ...(event.cwd ? { cwd: event.cwd } : {}),
      ...(event.impact !== undefined ? { impact: event.impact } : {}),
      ...(event.backupPath !== undefined ? { backupPath: event.backupPath } : {}),
      ...(event.rollback !== undefined ? { rollback: event.rollback } : {}),
      ...(event.script !== undefined ? { script: event.script } : {}),
      ...(event.summary !== undefined ? { summary: event.summary } : {}),
      // 预览换成新版本时，步骤上的标识要跟着走（旧标识只指向作废的那条）。
      ...(event.changeId ? { changeId: event.changeId } : {}),
      ...(event.planStepId ? { planStepId: event.planStepId } : {}),
      ...(event.groupId ? { groupId: event.groupId } : {}),
      ...(event.server ? { server: event.server } : {}),
      ...(event.serverId ? { serverId: event.serverId } : {}),
      ...(event.sessionId ? { sessionId: event.sessionId } : {}),
      ...(event.childId ? { childId: event.childId } : {}),
      ...(event.stale !== undefined ? { stale: event.stale } : {}),
      ...(event.category !== undefined && event.category !== null
        ? { category: stepCategory(event) }
        : {}),
      ...(event.blocked !== undefined ? { blocked: event.blocked } : {}),
    };
  }

  if (event.childRun) {
    next.childRun = event.childRun;
    next.childGoal = event.childRun.goal;
    next.childDependsOn = event.childRun.dependsOn;
  }
  if (position < 0) return [...steps, next];
  const copy = [...steps];
  copy[position] = next;
  return copy;
}

/**
 * 事件 / 快照 → 这一步之后的完整步骤列表。
 *
 * **空快照不能清空已有步骤**：终态事件会顺带生成一份 `steps: []` 的事件快照，
 * 唤醒 `waitForAgentRun` 后又走一遍终态快照；无条件采用它会把刚执行完的命令
 * 全部抹掉，展开明细只剩下消息标题、整组退化成「结果待核实」。
 */
export function stepsForEvent(
  current: AgentStep[],
  snapshot: AgentSnapshot | undefined,
  event: AgentEvent,
): AgentStep[] {
  const snapshotSteps = snapshot?.steps ?? [];
  return snapshotSteps.length > 0 ? snapshotSteps : mergeAgentStep(current, event);
}

/** 快照里的步骤 → 内部步骤（字段补齐，防止旧记录缺字段）。 */
export function stepsFromSnapshot(steps: AgentStep[] | undefined): AgentStep[] {  return (steps ?? []).map((step) => ({
    ...blankStep(step.index, {} as AgentEvent),
    ...step,
    path: step.path ?? null,
    backupPath: step.backupPath ?? null,
    rollback: step.rollback ?? null,
    impact: step.impact ?? null,
    script: step.script ?? null,
    summary: step.summary ?? null,
    changeId: step.changeId ?? null,
    blocked: step.blocked ?? null,
    server: step.server ?? null,
    serverId: step.serverId ?? null,
    sessionId: step.sessionId ?? null,
    childId: step.childId ?? null,
    childGoal: step.childGoal ?? null,
    childDependsOn: step.childDependsOn ?? [],
    stale: step.stale ?? false,
  }));
}

/** 步骤标题：一句话摘要 > 命令本身 > 工具名，都不要"执行命令"这种空话。 */
export function stepTitle(step: AgentStep, t: Translate): string {
  const path = step.path ?? "";
  if (step.summary?.trim()) return commandPresentation(step.summary, step.impact, t).title;
  switch (step.tool) {
    case "read_file":
      return t("读取 {{path}}", { path });
    case "list_dir":
      return t("列出目录 {{path}}", { path });
    case "write_file":
      return t("写入 {{path}}", { path });
    case "run_shell": {
      const first = step.command.split("\n").find((line) => line.trim())?.trim() ?? "";
      return first.length > 0 ? truncate(first, 90) : t("执行命令");
    }
    default:
      return step.tool || t("工具调用");
  }
}

function truncate(value: string, limit: number): string {
  return value.length <= limit ? value : `${value.slice(0, limit)}…`;
}

/** 风险的中文标签（确认框与卡片共用）。 */
export function riskLabel(risk: string | undefined, t: Translate): string {
  switch (risk) {
    case "danger":
      return t("危险");
    case "write":
      return t("写入");
    default:
      return t("只读");
  }
}

/**
 * "没有执行"的原因代码 → 一句用户能行动的话。
 *
 * 键是后端 `AgentStep.blocked` 的取值；未登记的代码不外露原文，统一说
 * 「未执行」——宁可少说，也不把内部代码或猜测写给用户。
 */
const BLOCKED_HINT: Record<string, string> = {
  read_only: "当前是只读模式，写操作没有执行",
  query_only: "这次只做查询，写操作没有执行",
  user_denied: "你拒绝了这个操作，没有执行",
  expired: "等待确认超时，没有执行",
  cancelled: "任务已停止，没有执行",
  not_started: "任务结束时这一步没有开始，命令没有发出",
  sudo: "这一步需要提权（sudo），当前未允许，没有执行",
  permission: "权限或授权不足，没有执行",
  withdrawn: "已按你补充的新要求撤回，没有执行",
  dependency: "前置子任务未完成，未执行",
  preview_stale: "确认期间文件被改动，这次写入没有执行",
  duplicate: "同一操作已连续失败两次，没有再重试",
  uncertain: "上一处写入结果未知，先核对再继续",
  interrupted_pending: "任务中断，子任务未开始",
  interrupted_unknown: "任务中断，子任务结果未知；恢复后先核实服务器状态",
  server_disconnected: "目标服务器已断开，子任务没有执行",
  mcp_unavailable: "MCP 服务或配置当前不可用，这次调用没有执行（不是权限拒绝）",
};

/** 未执行原因的那一句（没有代码 / 代码未登记时返回空串）。 */
export function blockedNote(
  step: Pick<AgentStep, "blocked"> | undefined,
  t: Translate,
): string {
  const code = step?.blocked?.trim();
  if (!code) return "";
  const hint = BLOCKED_HINT[code];
  return hint ? t(hint) : "";
}

/** 步骤状态的一句话（卡片上区分"已确认 / 已拒绝 / 等待确认"）。 */
function stateNote(state: string, t: Translate): string {
  switch (state) {
    case "waiting":
      return t("等待你的确认");
    case "failed":
      return t("执行失败");
    case "success":
      return t("已完成");
    case "running":
      return t("执行中");
    // `skipped` 只代表「没有拿到成功/失败」：是否真的没发出由 `blocked` 证明。
    case "skipped":
      return t("未执行");
    default:
      return "";
  }
}

/** 这些代码说明命令可能已经发出：历史卡片不能写成「未执行」。 */
function unknownBlocked(step: Pick<AgentStep, "blocked"> | undefined): boolean {
  const code = step?.blocked?.trim();
  return code === "uncertain" || code === "interrupted_unknown";
}

/** Agent 步骤 → 任务卡步骤。 */
export function toDeploySteps(steps: AgentStep[], t: Translate): DeployStep[] {
  return steps.map((step) => {
    const category = stepCategory(step);
    /*
     * 内部纠错 / 被拦下都不是"执行失败"：状态文案按类别说人话。
     * 具体原因优先用后端的结构化代码（只读 / 只查询 / 用户拒绝 / 超时…），
     * 没有代码时退到类别说明；给模型看的完整原因仍留在 stderr 里，
     * 展开就能看到（审计不丢）。
     */
    const note =
      category === "internal"
        ? blockedNote(step, t) || t("Work 模式在执行前退回了这一步，命令没有发到服务器")
        : category === "denied"
          ? blockedNote(step, t) || t("未执行（权限或确认拦住）")
          : unknownBlocked(step)
            ? t("结果待核实")
            : step.stale
              ? t("结果来自中断前，需要重新核实")
              : stateNote(step.state, t);
    const waiting = step.state === "waiting";
    /*
     * 待确认的那一步：完整命令与影响都在确认卡里，链上只留一句"在下方确认"，
     * 否则同一份内容会在操作链、卡片和回复里铺三遍。
     *
     * `write_file` 的命令体是整段 base64：原样展示会把卡片刷成几万字符，
     * 也等于把文件内容重复存一份。这里只给目标路径与备份位置。
     */
    const command = waiting || step.tool === "write_file" ? undefined : step.command || undefined;
    const detail = waiting
      ? [riskLabel(step.risk, t), t("在下方确认后才会执行")].filter(Boolean).join(" · ")
      : [riskLabel(step.risk, t), step.path ?? "", note, commandPresentation(step.summary, step.impact, t).detail]
          .filter(Boolean)
          .join(" · ");
    return {
      id: `agent-${step.index}`,
      kind: "tool",
      groupId: step.groupId ?? undefined,
      planStepId: step.planStepId ?? undefined,
      sourceTool: step.tool,
      skillId: step.skillId,
      childUsage: step.childUsage ?? undefined,
      server: step.server ?? undefined,
      cwd: step.cwd || undefined,
      serverId: step.serverId ?? undefined,
      sessionId: step.sessionId ?? undefined,
      childId: step.childId ?? undefined,
      childRun: step.childRun ?? undefined,
      childGoal: step.childGoal ?? undefined,
      childDependsOn: step.childDependsOn ?? undefined,
      stale: step.stale ?? undefined,
      title: stepTitle(step, t),
      detail,
      command,
      // `cd` 包装与内部标记只进调试详情；待确认的那一步整块交给确认卡。
      script: waiting ? undefined : step.script ?? undefined,
      remotePath: step.tool === "write_file" ? step.path ?? undefined : undefined,
      risk: step.risk,
      backupPath: step.backupPath ?? undefined,
      rollback: step.rollback ?? undefined,
      state: stepState(step.state),
      category,
      // 历史 / 恢复要保留同一个"没执行"原因，否则重开后就只剩一句"未执行"。
      blocked: step.blocked ?? undefined,
      stdout: step.stdout,
      stderr: step.stderr,
      exitCode: step.exitCode ?? null,
      elapsedMs: step.elapsedMs > 0 ? step.elapsedMs : undefined,
      truncated: step.truncated,
    };
  });
}

/** Agent 运行状态 → 卡片状态。 */
export function taskStatusOf(status: string): TaskStatus {
  switch (status) {
    case "waiting":
      return "confirming";
    case "success":
      return "done";
    case "failed":
      return "failed";
    case "cancelled":
      return "cancelled";
    default:
      return "running";
  }
}

/**
 * 有一处**真正执行过**的写 / 危险操作就是"自动化"任务，全只读则是"检测"。
 *
 * 内部纠错与被拦下的步骤没有真正改动服务器，不能拿它们把任务归成自动化。
 */
export function kindOfSteps(steps: AgentStep[]): TaskKind {
  return steps.some(
    (step) =>
      stepCategory(step) !== "internal" &&
      stepCategory(step) !== "denied" &&
      step.risk !== "read",
  )
    ? "automation"
    : "probe";
}

/** 卡片上那句话：说清现在卡在哪、下一步是什么。 */
export function agentSummary(
  steps: AgentStep[],
  status: string,
  error: string | null | undefined,
  t: Translate,
): string {
  /** 只算真正执行过的步骤：内部纠错 / 被拦下的不是"第 N 步失败"。 */
  const executed = steps.filter(
    (step) => stepCategory(step) !== "internal" && stepCategory(step) !== "denied",
  );
  const failed = [...executed].reverse().find((step) => step.state === "failed");
  const waiting = [...steps].reverse().find((step) => step.state === "waiting");
  const running = [...steps].reverse().find((step) => step.state === "running");
  // 只有内部纠错时退回最后一步，别显示"停在「」"。
  const last = executed[executed.length - 1] ?? steps[steps.length - 1];
  switch (status) {
    case "waiting":
      return t("等待你确认：{{command}}", {
        command: truncate(waiting ? stepTitle(waiting, t) : "", 80),
      });
    case "success": {
      const completed = executed.filter((step) => step.state === "success" && !step.stale);
      if (completed.length > 0) return t("已完成 {{n}} 步", { n: completed.length });
      /*
       * 有步骤但一步都没真正完成（全被拦下 / 中断收尾）：不能写「已完成」。
       * 纯聊天没有步骤，仍按正常完成处理。
       */
      const notRun = steps.filter(
        (step) => step.state === "skipped" || step.state === "waiting" || step.state === "pending",
      ).length;
      if (notRun > 0) return t("没有步骤完成：{{n}} 步未执行", { n: notRun });
      return t("已完成");
    }
    case "failed": {
      // 这里只承担"第一层摘要"：完整原因在展开的步骤详情里，不把整段错误铺进卡片。
      const reason = error?.trim();
      if (reason) return truncate(modelErrorLabel(reason, t), 240);
      return failed
        ? t("第 {{n}} 步失败：{{detail}}", {
            n: failed.index + 1,
            detail: truncate(firstLine(failed.stderr) || firstLine(failed.stdout), 140),
          })
        : t("执行失败");
    }
    case "cancelled":
      return t("已停止（停在「{{step}}」）", {
        step: truncate(last ? stepTitle(last, t) : "", 80),
      });
    default:
      return running
        ? t("正在执行：{{command}}", {
            command: truncate(stepTitle(running, t), 80),
          })
        : t("执行中…");
  }
}

function firstLine(value: string): string {
  return value.split("\n").map((line) => line.trim()).find(Boolean) ?? "";
}

export function normalizeRuntimePhase(
  value: string | null | undefined,
): AgentRuntimePhase | null {
  if (
    value === "compacting" ||
    value === "model_requesting" ||
    value === "model_reconnecting" ||
    value === "ssh_reconnecting" ||
    value === "queued" ||
    value === "executing" ||
    value === "waiting"
  ) {
    return value;
  }
  return null;
}

/** 用事件 / 快照重建卡片（保留发起消息、创建时间与用户改的名称）。 */
export function cardFromAgent(input: {
  taskId: string;
  server: string;
  sessionId: string;
  /** 归属：哪条对话发起的（后台任务回写与渲染都按它判定）。 */
  workspaceId?: string | null;
  serverId?: string | null;
  originMessageId?: string;
  goal: string;
  steps: AgentStep[];
  status: string;
  error?: string | null;
  cwd?: string;
  /** 终态验证结论（由后端按真实步骤判定）。 */
  outcome?: AgentOutcome | null;
  /** 后端确认的实时运行阶段（仅非终态保留）。 */
  runtimePhase?: AgentRuntimePhase | string | null;
  existing?: TaskCardModel;
  now?: number;
  t: Translate;
}): TaskCardModel {
  const now = input.now ?? Date.now();
  // 类型看用户目标；没有目标（旧路径）才退回步骤风险，避免"查服务"被归成自动化。
  const kind = input.goal.trim() ? kindOfGoal(input.goal) : kindOfSteps(input.steps);
  /*
   * 快照里的 `status` 可能是 `running`，但某一步正挂着等确认（老快照 / 后端刚
   * 挂起的那一瞬间）。卡片必须显示"等你确认"，否则重进会以为它还在跑。
   */
  const status =
    input.status === "running" &&
    input.steps.some((step) => step.state === "waiting")
      ? "waiting"
      : input.status;
  const taskStatus = taskStatusOf(status);
  const deploySteps = toDeploySteps(input.steps, input.t);
  return {
    id: input.taskId,
    source: "agent",
    kind,
    workspaceId: input.existing?.workspaceId ?? input.workspaceId ?? null,
    serverId: input.existing?.serverId ?? input.serverId ?? null,
    title: input.existing?.title ?? titleOf(kind, input.server),
    originMessageId: input.existing?.originMessageId ?? input.originMessageId,
    goal: input.existing?.goal || input.goal,
    status: taskStatus,
    result: status === "success" && input.outcome && input.outcome.level !== "verified"
      ? input.outcome.reason
      : agentSummary(input.steps, status, input.error, input.t),
    server: input.server,
    sessionId: input.sessionId,
    cwd: input.cwd ?? input.existing?.cwd,
    createdAt: input.existing?.createdAt ?? now,
    updatedAt: now,
    steps: isTerminal(taskStatus)
      ? settleTerminalSteps(deploySteps, taskStatus, input.t)
      : deploySteps,
    // 终态才带结论；执行中被清掉，避免旧结论挂在新一轮上。
    outcome:
      input.status === "success" || input.status === "failed"
        ? input.outcome ?? input.existing?.outcome ?? null
        : null,
    runtimePhase: isTerminal(taskStatus)
      ? null
      : input.runtimePhase !== undefined
        ? normalizeRuntimePhase(input.runtimePhase)
        : input.existing?.runtimePhase ?? null,
    // 写过的文件直接给预览入口：用户能立刻对照备份看到改成了什么。
    artifacts: input.steps
      .filter((step) => step.state === "success" && step.tool === "write_file" && step.path)
      .map((step) => ({
        name: (step.path ?? "").split("/").filter(Boolean).pop() ?? step.path ?? "",
        path: step.path ?? "",
      }))
      .filter(
        (artifact, index, list) =>
          artifact.path !== "" &&
          list.findIndex((item) => item.path === artifact.path) === index,
      ),
  };
}
