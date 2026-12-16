import { describe, expect, it } from "vitest";
import type { AgentSnapshot, AgentStep } from "@/api/types/agent";
import { learnRecovery, recallRecovery, recoveryHint, recoveryKey } from "../recovery-memory";

const now = Date.now();
const id = recoveryKey("a", "查看 atlas-worker 状态")!;
function step(index: number, command: string, exitCode: number, patch: Partial<AgentStep> = {}): AgentStep {
  return { index, callId: String(index), tool: "run_shell", risk: "read", category: "executed",
    command, exitCode, state: exitCode ? "failed" : "success", cwd: "/private", groupId: "p-1",
    stdout: "private output", stderr: "private error", truncated: false, elapsedMs: 25, ...patch };
}
const failed = step(0, "systemctl status atlas-worker", 1);
const success = step(1, "service atlas-worker status", 0);
const snap: AgentSnapshot = {
  taskId: "t", status: "success", server: "A", sessionId: "s", cwd: "/", model: "test", content: "OK",
  outcome: { level: "verified", evidence: [], reason: "checked" }, steps: [], updatedAt: now,
};

describe("服务器操作经验", () => {
  it("同一请求匹配礼貌用语和常见问法，不混用目标、主机或动作", () => {
    expect(recoveryKey("a", "请帮我查一下 atlas-worker 状态。")).toBe(id);
    expect(recoveryKey("a", "重启 atlas-worker")).not.toBe(id);
    expect(recoveryKey("a", "查看 other 状态")).not.toBe(id);
    expect(recoveryKey("b", "查看 atlas-worker 状态")).not.toBe(id);
    expect(recoveryKey(null, "查看服务")).toBeUndefined();
    expect(recoveryKey("a", "继续")).toBeUndefined();
  });

  it("从真实结果提取替代方法，跨对话可用，参数、输出和请求不持久化", () => {
    const memory = learnRecovery(id, "a", snap, [failed, success])!;
    expect(memory.content).toBe("systemctl status <…> → service <…> status");
    expect(JSON.stringify(memory)).not.toMatch(/private|atlas-worker/);
    expect(recallRecovery([memory], id, "a", now)).toBe(memory);
    expect(recallRecovery([memory], id, "b", now)).toBeUndefined();
    expect(recallRecovery([memory], "other", "a", now)).toBeUndefined();
    expect(recallRecovery([memory], id, "a", now + 30 * 86_400_000)).toBeUndefined();
    expect(recoveryHint(memory, false)).toContain("不得自动重放");
  });

  it("多次报错后只保留最后一次有效纠正，重复保存使用同一 ID", () => {
    const steps = [step(0, "docker-compose ps -a", 127), step(1, "docker-compose ps", 127), step(2, "docker compose ps", 0)];
    const learned = learnRecovery(id, "a", { ...snap, steps }, []);
    expect(learned?.content).toBe("docker-compose ps → docker compose ps");
    expect(learned?.id).toBe(id);
    expect(learnRecovery(id, "a", { ...snap, status: "cancelled" }, steps)).toBeUndefined();
    expect(learnRecovery(id, "a", { ...snap, outcome: { ...snap.outcome!, level: "partial" } }, steps)).toBeUndefined();
  });

  it("不会把拒绝、旧结果、无关成功、跨服务器和敏感命令学成替代方法", () => {
    for (const patch of [
      { blocked: "user_denied" }, { stale: true }, { category: "internal" }, { exitCode: null },
      { childId: "child" }, { serverId: "b" }, { risk: "write" as const }, { planStepId: "other" },
    ]) expect(learnRecovery(id, "a", snap, [{ ...failed, ...patch }, success])).toBeUndefined();
    for (const command of ["df -h", "service another status", "service atlas-worker stop",
      "service atlas-worker status; echo ok", "service atlas-worker --token secret", "systemctl status atlas-worker"]) {
      expect(learnRecovery(id, "a", snap, [failed, { ...success, command }])).toBeUndefined();
    }
  });
});
