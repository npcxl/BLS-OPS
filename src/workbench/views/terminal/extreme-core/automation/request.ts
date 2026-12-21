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
  return text.match(/(?:发布到?|部署到?|域名|上线到?|publish to|deploy to|domain)\s*(?:(?:放到|放在|用|改为|改成|换成|设置为|设为|是|为|[:：])\s*)?(?:https?:\/\/)?((?:[a-z0-9-]+\.)+[a-z]{2,})(?![a-z0-9.-])/i)?.[1] ?? "";
}

// A pasted page, code block or quoted example is data, never a scheduling instruction.
function instructionText(text: string) {
  return text.replace(/(?:https?:\/\/|git@)[^\s，。；]+/gi, " ")
    .replace(/\x60{3}[\s\S]*?\x60{3}|\x60[^\x60]*\x60|“[^”]*”|「[^」]*」|"[^"]*"/g, " ")
    .replace(/(?:不要|不用|无需|别再?|不是|而非|without|do not use)\s*(?:使用|用|写|配置|生成|创建|你写的这个)?\s*(?:(?:shell|bash|sh)\s*)?(?:cron(?:tab)?|SQL\s*脚本|脚本|scripts?\b|shell\b|bash\b)[，,\s]*/gi, "").trim();
}

// Choose a conversation route only. A request for code never grants permission
// to install or run it, and Work's release workflow cannot run arbitrary scripts.
export function scriptRoute(text: string, editing = false): "agent" | "code" | "ask" | undefined {
  const prose = instructionText(splitPage(text).instruction);
  const shell = /\b(?:shell|bash|powershell|sh)\b|\.sh\b/i.test(prose);
  const external = /\b(?:cron(?:tab)?|systemd\s*timer)\b|SQL\s*脚本/i.test(prose);
  const script = /脚本|\bscripts?\b/i.test(prose.replace(/(?:本地|页面|引用的|JS|JavaScript)\s*脚本(?:和样式)?/gi, ""));
  if (!shell && !script && !external) return;
  if (/^(?:请|帮我)?(?:解释|分析|查看|对比|比较|为什么|怎么|如何|explain\b|compare\b)/i.test(prose)) return "agent";
  const work = /自动化任务|Work\s*(?:内置|内|里)|\bWork automations?\b/i.test(prose);
  const noWork = /(?:不要|不用|别|无需|不走|而非|不是).{0,10}(?:自动化任务|Work\b)/i.test(prose);
  const explicit = /(?:写|生成|给我|提供|编写|改用|改成|使用|换成|用|运行|执行|调试|修改|检查|配置|创建|部署).{0,18}(?:脚本|shell|bash|\.sh\b|cron)|\b(?:write|generate|use|run|execute)\b.{0,28}\b(?:shell|bash|script|cron)\b/i.test(prose);
  const generate = /(?:写|生成|给我|提供|编写).{0,32}(?:脚本|shell|bash|\.sh\b)|\b(?:write|generate|provide)\b.{0,32}\b(?:shell|bash|script)\b/i.test(prose);
  const only = /(?:只写|只生成|仅生成|仅写|只要|只给|仅提供|only generate|only write|code only)/i.test(prose);
  const operations = prose.replace(/(?:不要|不|无需|别|do not |don't )\s*(?:写入|保存|执行|运行|安装|排期|run|execute|write|schedule)/gi, "");
  const act = /(?:保存到?|写入|写到|放到|上传|落盘|安装|配置定时|加入定时|部署到|并执行|并运行|直接执行|直接运行|执行一下|运行一下|[，,。]\s*(?:再|然后)?(?:执行|运行)|\b(?:save|install|and run|and execute|write to)\b)/i.test(operations);
  if (only && act) return "ask";
  if (work && !noWork && !only) return "ask";
  if ((shell || script) && (only || generate) && !act) return "code";
  if (noWork) return "agent";
  if (shell || external || explicit) return "agent";
  return editing || /自动化|定时|发布|部署|schedule|deploy/i.test(prose) ? "ask" : "agent";
}

export function directoryTarget(value: string) {
  const path = value.replace(/\/+$/, "");
  return path.startsWith("/") && !path.startsWith("//") && !/\.html?$/i.test(path) &&
    !path.split("/").some(part => part === "." || part === "..") ? path : "";
}

function releaseIntent(prose: string) {
  const publish = /发布|部署|上线|publish|deploy|release/i.test(prose);
  const html = /html?|网页|静态页/i.test(prose);
  const automatic = /自动化|自动(?:发布|部署|上线)|定时|预约|scheduled?\b|automat(?:ed|ic|ion)/i.test(prose);
  if (!automatic || !(publish || (html && /创建|生成|写|建立|做|create|write/i.test(prose)))) return null;
  if (/(?:发布|部署)(?:记录|日志|状态|历史|结果)/.test(prose)) return null;
  return { html, clarify: /测试|试一下|试试|\btest\b/i.test(prose) || !publish };
}

const pagePattern = /(?:<!doctype\s+html|<html\b)[\s\S]*?(?:<\/html>|$)|<body\b[\s\S]*?(?:<\/body>|$)/gi;

export function splitPage(text: string) {
  return { instruction: text.replace(pagePattern, " ").trim(), page: text.match(pagePattern)?.[0] };
}

export function automationRequest(text: string, attachments: ExtremeAttachment[], now = new Date()) {
  if (scriptRoute(text)) return null;
  return workCandidate(text, attachments, now);
}

// Also usable for a tentative preview behind the method question, never to
// infer that choosing Work authorizes the script mentioned in that question.
export function workCandidate(text: string, attachments: ExtremeAttachment[], now: Date) {
  const { instruction: clean } = splitPage(text);
  const prose = instructionText(clean);
  const instruction = prose.replace(/^(?:(?:然后|这个|麻烦你?|请你?|帮我|给我|我想|我需要|先|please\b)\s*)+/i, "");
  if (!instruction || /^(?:取消|删除|暂停|停止|不要|不用|别再|如何|怎么|为什么|是否|查询|查看自动化|只(?:创建|生成|写|准备)|cancel|delete|how\b|explain\b)/i.test(instruction)
    || /(?:昨天|前天|已于|yesterday)/i.test(prose) || /^刚才/.test(instruction)
    || /(?:[?？]|吗|么|了没|对不对|能不能|行不行)[。！!]*$/.test(clean)
    || /^(?:能否|可不可以|能不能|帮忙看看|看一下|看看|解释|介绍|模拟|演示)/.test(instruction)
    || /(?:示例|举例|教程|用法|如何|怎么|为什么|\bhow to\b|\bexample\b(?!\.))/i.test(prose)
    || /(?:不(?:用|要|需要)|别|无需)\s*(?:创建|安排|自动化|发布|部署)/.test(prose)
    || /(?:使用|用|写|配置|创建|设置|via|using)\s*(?:服务器(?:上)?的?)?\s*(?:cron(?:tab)?\b|systemd\s*timer|SQL\s*脚本)/i.test(prose)) return null;
  const release = /^(?:分析|检查|查看)/.test(instruction) ? null : releaseIntent(prose);
  if (!release && /^测试/.test(instruction)) return null;

  // Only the user can confirm a deployment. An ambiguous release opens a preview.
  const action = instruction.replace(/^(?:新建|创建|建立|添加|安排|设置|建|设)\s*(?:一个|个|一条|条)?\s*/, "");
  const createTask = action !== instruction && /^(?:自动化|定时)任务(?:$|[\s，。,:：；！!]|每天|每周|巡检|检查|发布|部署)/.test(action);
  const scheduleCommand = /^(?:定时(?!任务)|预约|计划于|schedule\b)/i.test(action);
  if (!release && /(?:用来|用于|来)测试\s*(?:自动化|定时)|(?:自动化任务|定时)(?:发布|部署|巡检)的\s*(?:测试|文件|页面|网页|示例|记录|日志)/.test(instruction)) return null;
  const parsed = scheduleFromText(prose, now);
  const timed = parsed.dueAt > 0 || parsed.schedule.frequency !== "once" ||
    /^(?:明天|后天|今晚|明晚|明早|tomorrow\b)/i.test(instruction);
  if (!release && !createTask && !scheduleCommand && !timed) return null;
  const deploy = !!release || /部署|更新|替换|发布|上线|deploy|publish|update|release/i.test(prose)
    && !/(?:检查|查看|获取|确认|监控|分析).{0,8}(?:更新|发布|部署)(?:状态|日志|记录|历史|情况|结果|是否|失败)/.test(prose);
  if (!createTask && !deploy && !/巡检|检查|检测|监控|统计|报告|查看|汇总|分析|审计|备份|执行|check|inspect|audit/i.test(prose)) return null;
  const site = deploy ? siteFromText(clean) : "";
  const repo = clean.match(/(?:https:\/\/[a-z\d.-]+(?::\d+)?\/[\w./+-]+|git@[\w.-]+:[\w./+-]+)/i)?.[0] ?? "";
  const file = attachments.length === 1 && /\.zip$/i.test(attachments[0].name) ? attachments[0] : undefined;
  const target = clean.match(/(?:部署|发布|更新|替换|目标|目录|到|至|to|target)\s*(?:到|至|目录)?\s*[:：]?\s*[\x60"']?(\/[\w./+-]+)/i)?.[1] ?? "";
  const gitRef = clean.match(/(?:分支|branch)\s*[:：]?\s*([\w./-]+)/i)?.[1] ?? "main";
  const repository = !site || /\.git$/i.test(repo) || /\bgit\b|仓库/i.test(clean) ? repo : "";
  const source = repository || (!file && /\bgit\b|仓库/i.test(clean)) ? "git" : "file";
  // A page or a quoted example can contain the words “加入自动化任务”.
  // Decide whether to save only from the user's own instructions.
  const addToWork = !/[?？]|不要|不用|无需|先别|暂不|别再|不想|不需要|解释|举例|仅预览|只预览|暂时别|别加入/.test(prose) &&
    (/(?:加入|添加到|保存到|放到|放入)\s*(?:Work\s*(?:的)?)?自动化任务/i.test(prose) ||
      (createTask && /^自动化任务/.test(action) && timed));
  return {
    release,
    addToWork,
    dueAt: parsed.dueAt,
    patch: {
      schedule: deploy ? undefined : parsed.schedule,
      kind: deploy ? "deploy" : "check",
      title: site ? (/[\u4e00-\u9fff]/.test(prose) ? "发布 " : "Publish ") + site : prose.replace(/\s+/g, " ").trim().slice(0, 64),
      prompt: clean, source, repo: repository, gitRef, target: directoryTarget(target),
      attachmentId: file?.id ?? "", fileName: file?.name ?? "",
    } satisfies Partial<AutomationSpec>,
  };
}
