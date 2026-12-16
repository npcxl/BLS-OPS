import { describe, expect, it } from "vitest";
import type { ActionScope } from "../action-scope";
import { buildMessages } from "../view/prompt";
import {
  SECURITY_SKILL_ID,
  builtinsForTurn,
  isSecurityAuditRequest,
  securityAuditEnabled,
} from "../security-audit";
import { BUILTIN_MCP_SKILLS } from "../mcp-capabilities";

const scope = (): ActionScope => ({
  workspaceId: "ws-a",
  serverId: "srv-a",
  server: "A",
  sessionId: "sess-a",
  requestId: 1,
  home: "/root",
  permission: "readonly",
  preflight: null,
  envChecks: [],
  attachments: [],
  prefs: { context: "session", output: "auto", picked: [] },
  focusId: null,
  selectedAttachmentIds: [],
  plan: null,
  planSession: null,
  planTaskId: null,
  candidates: null,
});

const promptText = (text: string, locale: string, builtins?: string[]) =>
  buildMessages(
    { id: "m1", role: "user", text },
    scope(),
    [{ id: "m1", role: "user", text }],
    { locale, builtins },
  )
    .map((turn) => turn.content)
    .join("\n");

describe("安全巡检意图", () => {
  it("识别安全巡检请求，普通检查不会误判", () => {
    expect(isSecurityAuditRequest("检查一下这台服务器的安全")).toBe(true);
    expect(isSecurityAuditRequest("帮我做一次安全审计")).toBe(true);
    expect(isSecurityAuditRequest("run a security audit on this host")).toBe(true);
    expect(isSecurityAuditRequest("查看 nginx 配置")).toBe(false);
    expect(isSecurityAuditRequest("检查一下磁盘空间")).toBe(false);
  });

  it("按需使用技能，尊重手动关闭", () => {
    expect(builtinsForTurn([], "检查一下这台服务器的安全")).toEqual([]);
    expect(builtinsForTurn(undefined, "检查一下这台服务器的安全")).toEqual([SECURITY_SKILL_ID]);
    expect(builtinsForTurn(["inspect"], "检查一下磁盘")).toEqual(["inspect"]);
    // 用户已经勾选时不会重复。
    expect(builtinsForTurn([SECURITY_SKILL_ID], "检查一下这台服务器的安全")).toEqual([
      SECURITY_SKILL_ID,
    ]);
    expect(securityAuditEnabled(undefined, "检查一下这台服务器的安全")).toBe(true);
  });

  it("技能出现在列表里，SSH 连通即可用", () => {
    const skill = BUILTIN_MCP_SKILLS.find((item) => item.id === SECURITY_SKILL_ID);
    expect(skill?.name).toBe("服务器安全巡检");
    expect(skill?.requires).toBeUndefined();
  });
});

describe("巡检提示词", () => {
  it("普通对话不会带上巡检指令", () => {
    const text = promptText("这台机器还有多少磁盘空间？", "zh-CN");
    expect(text).not.toContain("内置技能：服务器安全巡检");
  });

  it("按意图启用时包含范围、证据与报告格式", () => {
    const text = promptText("检查一下这台服务器的安全", "zh-CN");
    expect(text).toContain("内置技能：服务器安全巡检");
    expect(text).toContain("只检查相关范围");
    expect(text).toContain("已确认");
    expect(text).toContain("未验证");
    expect(text).toContain("监听 0.0.0.0 不能证明公网可达");
    expect(text).toContain("凭证不进入回复");
    expect(text).toContain("只读");
  });

  it("英文界面使用英文巡检指令", () => {
    const text = promptText("run a security audit", "en-US");
    expect(text).toContain("server security audit");
    expect(text).toContain("inspect only that scope");
    expect(text).toContain("listening on 0.0.0.0 does not prove public reachability");
  });

  it("全选状态下普通请求不触发专项流程", () => {
    const selected = BUILTIN_MCP_SKILLS.map((skill) => skill.id);
    expect(promptText("查看所有服务", "zh-CN", selected)).not.toContain("内置技能：服务器安全巡检");
    expect(promptText("检查一下这台服务器的安全", "zh-CN", [])).not.toContain("内置技能：服务器安全巡检");
  });
});
