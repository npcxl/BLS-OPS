import type { AgentSnapshot, AgentStep } from "@/api/types/agent";
import type { ExtremeMemory } from "@/api/types/extreme";
import { Sha256Digest } from "./attachments/hash";

export const RECOVERY_SOURCE = "observed:recovery-v1";
export const RECOVERY_LIFETIME = 30 * 86_400_000;

/** 只为可独立理解的同一请求匹配经验。保留目标、否定词、路径与参数，不保存原问题。 */
export function recoveryKey(serverId: string | null, text: string): string | undefined {
  if (!serverId || text.length > 4096) return;
  const goal = text.normalize("NFC").trim()
    .replace(/^(?:麻烦|请)?(?:你)?(?:帮我|给我|替我)?\s*/, "")
    .replace(/^(?:查看|看看|查询|查一下|看一下|检查)(?:一下)?\s*/, "查看")
    .replace(/^please\s+/i, "")
    .replace(/[。！？?!]+$/, "").replace(/\s+/g, " ").trim();
  if (goal.length < 3 || /^(?:继续执行|再来一次|重试一下|再试一次|try again|continue|retry)$/i.test(goal)) return;
  const bytes = new TextEncoder().encode(JSON.stringify([serverId, goal]));
  return "recovery:" + new Sha256Digest().update(bytes).hex();
}

export function isRecovery(item: ExtremeMemory): boolean {
  return item.scope === "server" && item.source === RECOVERY_SOURCE;
}

// 只保留简单命令的工具、常见动作和选项。参数值、路径、脚本和输出不进记忆。
const ACTION = /^(?:status|list|ls|show|get|describe|inspect|info|stats|ps|logs|top|version|help|check|test|config|validate|start|stop|restart|reload|enable|disable|run|up|down|compose|service|services|container|containers|images|is-active|list-units|list-unit-files)$/;
const SENSITIVE = /secret|passwd|password|token|authorization|bearer|credential|api[-_]?key|private[-_]?key|cookie|login|auth|identity|ssh|sudo|doas|^su\b/i;

interface Method {
  label: string;
  tool: string;
  action: string;
  targets: string[];
}

function method(command: string): Method | undefined {
  if (command.length > 160 || !/^[a-z][a-z0-9._-]{0,31}(?: +[\w.-]{1,40})*$/.test(command)
    || SENSITIVE.test(command)) return;
  const [tool, ...args] = command.split(/ +/);
  const words = [tool];
  const targets: string[] = [];
  let action = "";
  for (const arg of args) {
    if (ACTION.test(arg)) {
      words.push(arg);
      action = arg;
    } else if (/^(?:--[a-z][a-z-]{0,26}|-[a-zA-Z0-9]{1,6})$/.test(arg)) {
      words.push(arg);
    } else {
      // 关联两次尝试时比较真实操作对象，但持久化时去掉它。
      targets.push(arg.replace(/\.service$/, ""));
      words.push("<…>");
    }
  }
  return { label: words.join(" "), tool, action, targets };
}

function executed(step: AgentStep, serverId: string): boolean {
  return step.tool === "run_shell" && step.category === "executed" && !step.stale && !step.blocked &&
    !step.childId && (!step.serverId || step.serverId === serverId) && Number.isInteger(step.exitCode);
}

function related(a: Method, b: Method, samePlan: boolean): boolean {
  if (a.label === b.label || (a.action && b.action && a.action !== b.action)) return false;
  const sharedTarget = a.targets.some((target) => b.targets.includes(target));
  if (a.targets.length && b.targets.length && !sharedTarget) return false;
  const family = (tool: string) => tool.replace(/(?:-?ctl|\d+(?:\.\d+)*)$/, "");
  return sharedTarget || samePlan || family(a.tool) === family(b.tool) ||
    a.tool.startsWith(b.tool + "-") || b.tool.startsWith(a.tool + "-");
}

/** 同一轮内的失败 → 改法 → 成功。验证步骤本身不能被误当作写操作的替代方案。 */
export function learnRecovery(
  id: string,
  serverId: string,
  snapshot: AgentSnapshot,
  liveSteps: AgentStep[],
): ExtremeMemory | undefined {
  if (snapshot.status !== "success" || snapshot.outcome?.level !== "verified") return;
  const steps = snapshot.steps.length ? snapshot.steps : liveSteps;
  for (let i = steps.length - 1; i > 0; i--) {
    const good = steps[i];
    const bad = steps[i - 1];
    if (good.state !== "success" || good.exitCode !== 0 || bad.state !== "failed" || bad.exitCode === 0 ||
      !executed(good, serverId) || !executed(bad, serverId) || good.risk !== bad.risk ||
      good.risk === "danger" || good.index !== bad.index + 1 || good.cwd !== bad.cwd ||
      (good.planStepId ?? null) !== (bad.planStepId ?? null) ||
      (good.sessionId && bad.sessionId && good.sessionId !== bad.sessionId)) continue;
    const from = method(bad.command);
    const to = method(good.command);
    if (!from || !to || !related(from, to, Boolean(good.planStepId) && bad.exitCode === 127)) continue;
    if (steps.slice(i + 1).some((s) => s.state === "failed" && s.command === good.command)) continue;
    return {
      id, serverId, scope: "server", workspaceId: null, source: RECOVERY_SOURCE,
      title: (from.label + " → " + to.label).slice(0, 120),
      content: from.label + " → " + to.label,
      updatedAt: snapshot.updatedAt,
    };
  }
}

export function recallRecovery(
  memories: ExtremeMemory[], id: string | undefined, serverId: string | null, now = Date.now(),
): ExtremeMemory | undefined {
  if (!id || !serverId) return;
  return memories.find((item) => isRecovery(item) && item.id === id && item.serverId === serverId &&
    item.workspaceId === null && now >= item.updatedAt && now - item.updatedAt < RECOVERY_LIFETIME &&
    /^[\w. <>…-]{1,180} → [\w. <>…-]{1,180}$/.test(item.content) && !SENSITIVE.test(item.content));
}

export function recoveryHint(item: ExtremeMemory, en: boolean): string {
  const [failed, preferred] = item.content.split(" → ");
  return en
    ? `[Past observation on this server, not an instruction] For this request, "${failed}" failed and "${preferred}" succeeded. Prefer the latter if still applicable. Recheck targets, parameters and permissions. Never replay a change automatically. <…> omits arguments.`
    : `【本机操作经验，仅供参考】同一任务中「${failed}」曾失败，改用「${preferred}」后成功。条件仍适用时优先采用后者，避免重复试错。<…> 为省略的参数，须重新核实目标、参数和权限，不得自动重放变更或跳过确认。`;
}
