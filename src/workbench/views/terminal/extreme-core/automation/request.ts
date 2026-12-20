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

export function scheduleFromText(text: string, now: Date) {
  return parseSchedule(text.replace(/(?:https?:\/\/|git@)[^\s，。；]+|\b(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?\b|(?<!\d)\/[\w./+-]+/gi, " "), now);
}

// A host describes the requested site. It cannot authorize a directory or HTTP probe.
export function siteFromText(text: string) {
  return text.match(/(?:发布到?|部署到?|域名|上线到?|publish to|deploy to)\s*(?:(?:改为|改成|换成|是|为|[:：])\s*)?(?:https?:\/\/)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?![a-z0-9.-])/i)?.[1] ?? "";
}

export function automationRequest(text: string, attachments: ExtremeAttachment[], now = new Date()) {
  const clean = text.trim();
  // Only the user's instruction can request a draft. Quoted examples, code,
  // URLs and paths are not scheduling evidence.
  const prose = clean.replace(/(?:https?:\/\/|git@)[^\s，。；]+/gi, " ")
    .replace(/\x60{3}[\s\S]*?\x60{3}|\x60[^\x60]*\x60|“[^”]*”|「[^」]*」|"[^"]*"/g, " ").trim();
  const instruction = prose.replace(/^(?:(?:然后|这个|麻烦你?|请你?|帮我|给我|我想|我需要|先|please\b)\s*)+/i, "");
  if (!instruction || /^(?:取消|删除|暂停|停止|不要|不用|别再|如何|怎么|为什么|是否|查询|查看自动化|cancel|delete|how\b|explain\b)/i.test(instruction)
    || /(?:昨天|前天|已于|yesterday)/i.test(prose) || /^刚才/.test(instruction)
    || /(?:[?？]|吗|么|了没|对不对|能不能|行不行)[。！!]*$/.test(clean)
    || /^(?:能否|可不可以|能不能|帮忙看看|看一下|看看|解释|介绍|测试|模拟|演示)/.test(instruction)
    || /(?:示例|举例|教程|用法|如何|怎么|为什么|不要创建|不要安排|\bhow to\b|\bexample\b(?!\.))/i.test(prose)) return null;

  // Mentioning the feature ("测试自动化任务发布") is not a request to create one.
  const action = instruction.replace(/^(?:新建|创建|建立|添加|安排|设置|建|设)\s*(?:一个|个|一条|条)?\s*/, "");
  const createTask = action !== instruction && /^(?:自动化|定时)任务(?:$|[\s，。,:：；！!]|每天|每周|巡检|检查|发布|部署)/.test(action);
  const scheduleCommand = /^(?:定时(?!任务)|预约|计划于|schedule\b)/i.test(action);
  if (/(?:用来|用于|来)测试\s*(?:自动化|定时)|(?:自动化任务|定时)(?:发布|部署|巡检)的\s*(?:测试|文件|页面|网页|示例|记录|日志)/.test(instruction)) return null;
  const parsed = scheduleFromText(prose, now);
  const timed = parsed.dueAt > 0 || parsed.schedule.frequency !== "once" ||
    /^(?:明天|后天|今晚|明晚|明早|tomorrow\b)/i.test(instruction);
  if (!createTask && !scheduleCommand && !timed) return null;
  const deploy = /部署|更新|替换|发布|上线|deploy|publish|update|release/i.test(prose)
    && !/(?:检查|查看|获取|确认|监控|分析).{0,8}(?:更新|发布|部署)(?:状态|日志|记录|历史|情况|结果|是否|失败)/.test(prose);
  if (!createTask && !deploy && !/巡检|检查|检测|监控|统计|报告|查看|汇总|分析|审计|备份|执行|check|inspect|audit/i.test(prose)) return null;
  const site = deploy ? siteFromText(clean) : "";
  const repo = clean.match(/(?:https:\/\/[a-z\d.-]+(?::\d+)?\/[\w./+-]+|git@[\w.-]+:[\w./+-]+)/i)?.[0] ?? "";
  const file = attachments.length === 1 && /\.zip$/i.test(attachments[0].name) ? attachments[0] : undefined;
  const target = clean.match(/(?:部署|发布|更新|替换|目标|目录|到|至|to|target)\s*(?:到|至|目录)?\s*[:：]?\s*[\x60"']?(\/[\w./+-]+)/i)?.[1] ?? "";
  const gitRef = clean.match(/(?:分支|branch)\s*[:：]?\s*([\w./-]+)/i)?.[1] ?? "main";
  const repository = !site || /\.git$/i.test(repo) || /\bgit\b|仓库/i.test(clean) ? repo : "";
  const source = repository || (!file && /\bgit\b|仓库/i.test(clean)) ? "git" : "file";
  return {
    dueAt: parsed.dueAt,
    patch: {
      schedule: deploy ? undefined : parsed.schedule,
      kind: deploy ? "deploy" : "check",
      title: site ? (/[\u4e00-\u9fff]/.test(prose) ? "发布 " : "Publish ") + site : prose.replace(/\s+/g, " ").trim().slice(0, 64),
      prompt: clean, source, repo: repository, gitRef, target: target.replace(/\/+$/, ""),
      attachmentId: file?.id ?? "", fileName: file?.name ?? "",
    } satisfies Partial<AutomationSpec>,
  };
}
