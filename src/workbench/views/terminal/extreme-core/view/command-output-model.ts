/**
 * 右栏「终端 → 执行输出」的数据分组、类型分类、失败分层与计划同步（纯函数）。
 *
 * 与对话区共用同一份 `DeployStep[]`，确保：
 * - 并行检查（`parallel_readonly_agents`）作为分组承载其归属的子任务（`child_agent`）；
 * - 只有真实 Shell 命令才带 `$` 前缀；
 * - 失败说明明确区分「子任务 / 模型层」「MCP 层」「权限/平台拦截层」「服务器命令层」；
 * - 计划步骤在已有真实关联的子任务开始执行时同步为「执行中」。
 */
import type { AgentPlan } from "@/api/types/agent";
import { partialChild } from "../step-state";
import type { DeployStep } from "../deploy-plan";
import type { Translate } from "../agent-steps";

export type OutputRecordKind =
  | "parallel-group"
  | "child-agent"
  | "shell"
  | "mcp"
  | "file"
  | "tool";

export interface OutputTreeEntry {
  kind: "group" | "item";
  step: DeployStep;
  children: DeployStep[];
}

export interface OutputTreeResult {
  entries: OutputTreeEntry[];
  /** 子步骤 id → 所属并行分组步骤 id（定位子任务时用来先展开父组）。 */
  parentByStepId: Map<string, string>;
}

export interface FailureLayerInfo {
  /** 用户一眼能看懂的失败层级结论（如「子任务失败 · 模型响应异常」「服务器命令失败（退出码 1）」）。 */
  headline: string;
  /** 详情区错误块标题（子任务为「技术错误详情」，Shell 命令才标「错误输出 (stderr)」）。 */
  detailLabel: string;
  /** 原始技术错误文本（优先 stderr，无则回退 stdout/detail）。 */
  technicalDetail: string;
  /** 视觉语气：内部/权限拦截用弱化色，真实失败用危险色。 */
  tone: "danger" | "muted";
}

const FILE_TOOLS = new Set(["read_file", "list_dir", "write_file"]);
const MODEL_DECODE_PATTERN =
  /(解码|decode|json|unexpected eof|eof|model|模型|响应|provider|api error|rate limit|timeout|deadline exceeded)/i;

/** 识别步骤的实际运行类型。 */
export function classifyOutputStep(step: DeployStep): OutputRecordKind {
  const tool = step.sourceTool?.trim() ?? "";
  if (tool === "parallel_readonly_agents") return "parallel-group";
  if (tool === "child_agent") return "child-agent";
  if (tool.startsWith("mcp__")) return "mcp";
  if (FILE_TOOLS.has(tool)) return "file";
  if (tool === "run_shell") return "shell";
  if (!tool && step.kind === "tool" && Boolean(step.command) && !step.childId) {
    return "shell";
  }
  return "tool";
}

/** 只有实际 Shell 命令才显示 `$` 提示符。 */
export function isShellCommandStep(step: DeployStep): boolean {
  return classifyOutputStep(step) === "shell";
}

/**
 * 把扁平 `DeployStep[]` 按并行检查分组组装成展示树：
 * - 有匹配 `groupId` 的 `parallel_readonly_agents` 父步骤时，把同组 `child_agent` 缩进挂到其下；
 * - 其余步骤（包括无父组的独立子任务或普通命令）按原顺序保留在顶层。
 */
export function buildOutputTree(steps: DeployStep[]): OutputTreeResult {
  const parentByGroupId = new Map<string, DeployStep>();
  for (const step of steps) {
    if (step.sourceTool === "parallel_readonly_agents" && step.groupId) {
      parentByGroupId.set(step.groupId, step);
    }
  }

  const childrenByParentId = new Map<string, DeployStep[]>();
  const parentByStepId = new Map<string, string>();
  const attachedChildIds = new Set<string>();

  for (const step of steps) {
    if (step.sourceTool !== "child_agent" || !step.groupId) continue;
    const parent = parentByGroupId.get(step.groupId);
    if (!parent) continue;
    const bucket = childrenByParentId.get(parent.id) ?? [];
    bucket.push(step);
    childrenByParentId.set(parent.id, bucket);
    parentByStepId.set(step.id, parent.id);
    attachedChildIds.add(step.id);
  }

  const entries: OutputTreeEntry[] = [];
  for (const step of steps) {
    if (attachedChildIds.has(step.id)) continue;
    if (step.sourceTool === "parallel_readonly_agents") {
      entries.push({
        kind: "group",
        step,
        children: childrenByParentId.get(step.id) ?? [],
      });
    } else {
      entries.push({
        kind: "item",
        step,
        children: [],
      });
    }
  }

  return { entries, parentByStepId };
}

/**
 * 按失败发生的真实层级生成说明：
 * - 模型响应解码失败 / 子任务异常归入「子任务失败」，技术细节放「技术错误详情」，不当作服务器 stderr；
 * - MCP 失败归入「MCP 工具调用失败」；
 * - 权限/平台拦截明确标明「未执行」；
 * - 真正跑在服务器上的 Shell 命令才标注退出码与「错误输出 (stderr)」。
 */
export function describeFailureLayer(
  step: DeployStep,
  t: Translate,
): FailureLayerInfo | null {
  const kind = classifyOutputStep(step);
  const rawError = (step.stderr ?? "").trim() || (step.state === "failed" ? (step.stdout ?? "").trim() : "");

  if (step.category === "internal") {
    return {
      headline: t("Work 模式内部调整 · 未执行"),
      detailLabel: t("诊断详情"),
      technicalDetail: rawError || step.detail || "",
      tone: "muted",
    };
  }

  if (step.category === "denied") {
    return {
      headline: t("权限或确认拦截 · 未执行"),
      detailLabel: t("拦截说明"),
      technicalDetail: rawError || step.detail || "",
      tone: "muted",
    };
  }

  if (step.state !== "failed") return null;

  if (partialChild(step)) {
    return {
      headline: t("已取得部分证据，仍有项目未核实"),
      detailLabel: t("证据与未核实项"),
      technicalDetail: rawError,
      tone: "muted",
    };
  }

  if (kind === "child-agent") {
    const modelLayer = MODEL_DECODE_PATTERN.test(rawError);
    return {
      headline: modelLayer
        ? `${t("子任务失败")} · ${t("模型响应异常")}`
        : t("子任务失败"),
      detailLabel: t("技术错误详情"),
      technicalDetail: rawError,
      tone: "danger",
    };
  }

  if (kind === "parallel-group") {
    return {
      headline: t("并行检查存在失败"),
      detailLabel: t("汇总详情"),
      technicalDetail: rawError,
      tone: "danger",
    };
  }

  if (kind === "mcp") {
    return {
      headline: t("MCP 工具调用失败"),
      detailLabel: t("技术错误详情"),
      technicalDetail: rawError,
      tone: "danger",
    };
  }

  if (kind === "file") {
    return {
      headline: t("文件操作失败"),
      detailLabel: t("错误详情"),
      technicalDetail: rawError,
      tone: "danger",
    };
  }

  return {
    headline:
      step.exitCode != null
        ? t("服务器命令失败（退出码 {{code}}）", { code: step.exitCode })
        : t("服务器命令执行失败"),
    detailLabel: t("错误输出 (stderr)"),
    technicalDetail: rawError,
    tone: "danger",
  };
}

/** 构造「复制本条输出」的纯文本内容（只有 Shell 命令带 `$ `）。 */
export function formatStepCopyText(step: DeployStep, t: Translate): string {
  const lines: string[] = [];
  if (isShellCommandStep(step) && step.command) {
    lines.push(`$ ${step.command}`);
  } else {
    lines.push(step.title || step.command || t("工具调用"));
  }
  if (step.exitCode != null) {
    lines.push(`exit ${step.exitCode}`);
  }
  const stdout = (step.stdout ?? "").trim();
  const stderr = (step.stderr ?? "").trim();
  if (stdout) lines.push(stdout);
  if (stderr && stderr !== stdout) lines.push(stderr);
  return lines.join("\n");
}

/**
 * 按真实的 `planStepId` 关联把计划步骤与执行步骤同步：
 * 当计划步骤当前仍为 `pending`，但同任务中已有绑定到该 `planStepId` 的步骤或子任务
 * 开始运行（或已有子任务先启动/产生结果且任务仍在运行），将其同步为 `running`（执行中）。
 */
export function syncPlanWithSteps(
  plan: AgentPlan,
  steps: DeployStep[] | undefined,
  taskEnded: boolean,
): AgentPlan {
  if (taskEnded || !steps || steps.length === 0) return plan;

  const activePlanIds = new Set<string>();
  for (const step of steps) {
    const planStepId = step.planStepId?.trim();
    if (!planStepId || step.category === "internal") continue;
    if (step.state === "running" || step.state === "waiting") {
      activePlanIds.add(planStepId);
      continue;
    }
    // 关联到该计划步骤的子任务已经启动（即便其中某个先结束，整体阶段也已进入执行中）
    if (
      step.sourceTool === "child_agent" &&
      (step.state === "success" || step.state === "failed")
    ) {
      activePlanIds.add(planStepId);
    }
  }

  if (activePlanIds.size === 0) return plan;

  let changed = false;
  const nextSteps = plan.steps.map((step) => {
    if (step.superseded || step.state !== "pending") return step;
    if (!activePlanIds.has(step.id)) return step;
    changed = true;
    return { ...step, state: "running" as const };
  });

  return changed ? { ...plan, steps: nextSteps } : plan;
}
