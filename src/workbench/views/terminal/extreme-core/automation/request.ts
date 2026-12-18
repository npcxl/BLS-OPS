import { parseSchedule } from "./schedule";
import type { AutomationSpec } from "@/api/work-automation";
import type { ExtremeAttachment } from "@/stores/extreme-store";

export function emptySpec(workspaceId: string, serverId: string, locale: string): AutomationSpec {
  return {
    workspaceId, serverId, locale, kind: "check", title: "", prompt: "", source: "file",
    repo: "", gitRef: "main", attachmentId: "", fileName: "", path: "", sha256: "",
    target: "", output: ".", health: "",
  };
}

export function automationRequest(text: string, attachments: ExtremeAttachment[], now = new Date()) {
  const clean = text.trim();
  // URLs contain ports and paths that look like clock times.
  const prose = clean.replace(/(?:https?:\/\/|git@)[^\s，。；]+/gi, " ");
  if (!prose || /^(?:请)?(?:取消|删除|暂停|停止|不要|不用|别再|如何|怎么|为什么|是否|查询|查看自动化|cancel|delete|how\b)/i.test(prose)
    || /(?:昨天|前天|刚才|已于|[?？]$|了吗$|了没$|yesterday)/i.test(prose)) return null;
  const parsed = parseSchedule(prose.replace(/\b(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?\b|(?<!\d)\/[\w./+-]+/g, " "), now);
  const explicit = /定时|自动化任务|预约|计划于|每天|每周|明天|后天|今晚|明晚|明早|schedule|tomorrow/i.test(prose);
  // A log timestamp or historical range alone is not a request to schedule work.
  const scheduled = explicit || (parsed.matched && (parsed.dueAt > 0 || parsed.schedule.frequency !== "once"));
  const deploy = /部署|更新|替换|发布|上线|deploy|publish|update|release/i.test(prose)
    && !/(?:检查|查看|获取|确认|监控|分析).{0,8}(?:更新|发布|部署)(?:状态|日志|记录|历史|情况|结果|是否|失败)/.test(prose);
  if (!scheduled || (!deploy && !/巡检|检查|检测|监控|统计|报告|查看|汇总|分析|审计|备份|执行|自动化任务|check|inspect|audit/i.test(prose))) return null;
  const repo = clean.match(/(?:https:\/\/[a-z\d.-]+(?::\d+)?\/[\w./+-]+|git@[\w.-]+:[\w./+-]+)/i)?.[0] ?? "";
  const file = attachments.length === 1 ? attachments[0] : undefined;
  const target = clean.match(/(?:部署|发布|更新|替换|目标|目录|到|至|to|target)\s*(?:到|至|目录)?\s*[:：]?\s*[\x60"']?(\/[\w./+-]+)/i)?.[1] ?? "";
  const gitRef = clean.match(/(?:分支|branch)\s*[:：]?\s*([\w./-]+)/i)?.[1] ?? "main";
  const source = repo || (!file && /\bgit\b|仓库/i.test(clean)) ? "git" : "file";
  return {
    dueAt: parsed.dueAt,
    patch: {
      schedule: deploy ? undefined : parsed.schedule,
      kind: deploy ? "deploy" : "check",
      title: prose.replace(/\s+/g, " ").trim().slice(0, 64),
      prompt: clean, source, repo, gitRef, target: target.replace(/\/+$/, ""),
      attachmentId: file?.id ?? "", fileName: file?.name ?? "",
    } satisfies Partial<AutomationSpec>,
  };
}
