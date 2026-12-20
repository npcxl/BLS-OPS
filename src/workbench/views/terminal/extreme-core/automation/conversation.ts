import type { Automation, AutomationSpec } from "@/api/work-automation";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import type { EditJob } from "./use-automations";
import { automationRequest, emptySpec, scheduleFromText, siteFromText } from "./request";

export type Preview = EditJob & {
  action?: "pause" | "delete" | "resume" | "view";
  reference?: string;
  changed?: boolean;
};
export type ConversationCard = { messageId: string; preview?: Preview; choices?: string[] };
type Scope = Pick<AutomationSpec, "workspaceId" | "serverId" | "locale">;

export function hasSecret(text: string) {
  return /(?:https?:\/\/[^\s/]+@|(?:token|password|api[_-]?key|密码)\s*[:=：]|-----BEGIN .*PRIVATE KEY)/i.test(text);
}

export function asPreview(job: Automation): Preview {
  return { spec: job.spec, dueAt: job.dueAt, original: job, action: "view" };
}

function update(input: Preview, text: string, attachments: ExtremeAttachment[], now: Date): Preview {
  const spec = { ...input.spec };
  let dueAt = input.dueAt;
  // Keep times inside field values (e.g. "巡检内容改为检查每天的日志") out of the schedule.
  const scheduleText = text.split(/[，,。\n]/).filter(part =>
    !/(?:标题|名字|名称|内容|说明|要求|域名|仓库|分支|目录|健康检查|标签)/.test(part)).join(" ");
  const shift = scheduleText.match(/(推迟|延后|提前)\s*([一二两三四五六七八九十\d]+\s*(?:分钟|小时))(?!后)/);
  const parsed = scheduleFromText(scheduleText, now);
  if (shift && dueAt && !parsed.matched) {
    const delta = scheduleFromText(shift[2] + "后", now).dueAt - +now;
    if (delta > 0) dueAt = Math.max(0, dueAt + (shift[1] === "提前" ? -delta : delta));
  }
  if (parsed.matched) {
    if (parsed.dueAt || parsed.schedule.frequency === "once") dueAt = parsed.dueAt;
    if (spec.kind === "check" && parsed.schedule.frequency !== "once") spec.schedule = parsed.schedule;
  }
  if (/仅一次|只执行一次|不重复|取消重复/.test(scheduleText)) spec.schedule = undefined;
  const type = text.match(/(?:任务类型|类型)?\s*(?:改成|改为|切换到|换成)\s*(静态站点发布|发布任务|只读巡检|巡检任务)/)?.[1];
  if (type && (type.includes("发布") ? "deploy" : "check") !== spec.kind) {
    const { workspaceId, serverId, locale, title } = spec;
    Object.assign(spec, emptySpec(workspaceId, serverId, locale), {
      title, kind: type.includes("发布") ? "deploy" : "check", schedule: undefined, additional: [],
    });
  }
  const title = text.match(/(?:改名|重命名|名称|标题|名字)\s*(?:改成|改为|设为|换成|叫|为|[:：])\s*([^，,。\n]+)/)?.[1]?.trim();
  if (title) spec.title = title;
  const description = text.match(/(?:任务说明|要求|内容)\s*(?:改成|改为|换成|设为|为|[:：])\s*(.+)/s)?.[1];
  if (description) spec.prompt = description.trim();
  if (spec.kind === "check") {
    const prompt = text.match(/(?:改成|改为|换成)\s*((?:检查|巡检|监控|统计|查看).+)/s)?.[1];
    if (!description && prompt) spec.prompt = prompt.trim();
  } else {
    const target = text.match(/(?:发布到|部署到|线上静态目录|发布目录|目标目录|(?<!产物)目录)\s*(?:改成|改为|换成|设为|为|[:：])?\s*(\/[\w./+-]+)/)?.[1];
    const output = text.match(/产物目录\s*(?:改成|改为|换成|设为|为|[:：])?\s*([\w./+-]+)/)?.[1];
    const ref = text.match(/(?:分支|标签|branch)\s*(?:改成|改为|换成|设为|为|[:：])?\s*([\w./+-]+)/i)?.[1];
    const repo = text.match(/(?:仓库|repo|git)\s*(?:地址)?\s*(?:改成|改为|换成|设为|为|[:：])?\s*((?:https:\/\/|git@)[\w.:/+-]+)/i)?.[1];
    const health = text.match(/(?:健康检查|HTTP 检查)\s*(?:地址)?\s*(?:改成|改为|换成|设为|为|[:：])?\s*(https?:\/\/[\w.:/+-]+)/i)?.[1];
    const site = siteFromText(text);
    if (site && site !== siteFromText(spec.prompt)) {
      const previous = siteFromText(spec.prompt);
      spec.prompt = previous ? spec.prompt.replace(previous, site) : spec.prompt + "\n" + text;
      if (!title) spec.title = "发布 " + site;
      // A different domain invalidates the previous directory and health endpoint.
      spec.target = "";
      spec.health = "";
    }
    if (/改用 ZIP|切换到 ZIP|来源改为 ZIP/i.test(text)) {
      Object.assign(spec, { source: "file", repo: "", path: "", sha256: "", attachmentId: "", fileName: "" });
    }
    if (target) spec.target = target;
    if (output) spec.output = output;
    if (ref) spec.gitRef = ref;
    if (repo || /(?:改用|切换到|来源改为)\s*Git/i.test(text)) Object.assign(spec, { source: "git", repo: repo ?? "", attachmentId: "", fileName: "", path: "", sha256: "" });
    if (health) spec.health = health;
    if (/关闭健康检查|取消健康检查/.test(text)) spec.health = "";
    const file = attachments.length === 1 ? attachments[0] : undefined;
    if (file && /\.zip$/i.test(file.name)) {
      Object.assign(spec, { source: "file", repo: "", attachmentId: file.id, fileName: file.name, path: "", sha256: "" });
    }
  }
  if (/关闭通知|不通知/.test(text)) spec.notify = "off";
  else if (/仅失败通知|只在失败时通知/.test(text)) spec.notify = "errors";
  else if (/全部通知|每次通知/.test(text)) spec.notify = "all";
  const changed = dueAt !== input.dueAt || (Object.keys(spec) as (keyof AutomationSpec)[]).some(key => spec[key] !== input.spec[key]);
  return { ...input, spec, dueAt, changed, action: /恢复|重新安排|重新启用|继续执行/.test(text) ? "resume" : undefined };
}

// Only follow an immediately preceding card or an explicit reference to a Work task.
// Never bind by recency across conversations, or use arbitrary assistant text as parameters.
export function conversationRequest(text: string, attachments: ExtremeAttachment[], scope: Scope,
  jobs: Automation[], messages: ExtremeMessage[], card?: ConversationCard, now = new Date(),
): Omit<ConversationCard, "messageId"> | null {
  const clean = text.trim();
  const last = messages[messages.length - 1];
  const current = last?.automation && last.local && last.role === "assistant" ? last : undefined;
  const pending = current && card && current.id === card.messageId ? card.preview : undefined;
  const scoped = jobs.filter(j => j.spec.workspaceId === scope.workspaceId && j.spec.serverId === scope.serverId);
  const currentJob = scoped.find(j => j.id === current?.automation?.jobId);
  const active = pending ?? (currentJob ? asPreview(currentJob) : undefined);
  const app = /自动化任务|自动化里|automation\b/i.test(clean);
  const correction = /(?:在|用|到|从)(?:应用内的?|软件里的?|OPS\s*)?自动化(?:任务)?(?:里|中|内|上)/i.test(clean);
  const linked = /这个任务|该任务|刚才的任务|上个任务|这条任务|已有任务|那(个|条)任务|草稿/.test(clean);
  const modify = /暂停|恢复|删除|取消|修改|调整|更改|改成|改为|换成|改名|重命名|设置|重新安排|修复|编辑|继续执行|启用|改一下|改到|推迟|提前/.test(clean);
  const follow = clean.replace(/^(?:(?:然后|请|帮我|把|给我|再|这个任务|这个|该任务)\s*)+/, "");
  const field = /^(?:任务)?(?:分支|仓库|标题|名称|内容|说明|要求|类型|发布目录|目标目录|产物目录|域名|健康检查|巡检内容|时间|发布到|部署到|每天|每周|明天|[一二三四五六七八九十\d]+\s*分钟后)/;
  const editVerb = /^(?:暂停|恢复|删除|取消|编辑|启用|调整|修复|保存|确认|继续执行|重新安排|仅失败通知|关闭通知|全部通知|关闭健康检查|仅一次|取消重复)(?:$|[吧一下掉，。,！! ]|任务|自动化|这个)|^(?:改成|改为|改到|改名|改用|换成|重命名|推迟|延后|提前)/;
  const editingCard = !!current && (field.test(follow) || editVerb.test(follow) ||
    field.test(follow.replace(/^(?:更改|修改|调整|设置|改一下|换一下)\s*/, "")) ||
    (attachments.length === 1 && /\.zip$/i.test(attachments[0].name)));
  const management = correction || (app || linked && !!current) && modify || app && /查看|打开|列出|有哪些|状态|详情|进度/.test(clean);
  const fresh = automationRequest(clean, attachments, now);
  const create = fresh && /(?:新建|创建|建立|添加|新增|再建|设置|安排)(?:一个|个|一条|条)?\s*(?:自动化|定时)任务/.test(clean);
  const choices = () => ({ choices: scoped.map(j => j.id) });
  const discussion = /^(?:怎么|如何|为什么|解释|测试|帮我测试|帮我做|帮我建)|(?:教程|举例|用来测试|来测试)/.test(clean);
  const explicitPlan = fresh && !active && !linked && !modify && (!correction || !scoped.length);
  if (!create && !explicitPlan && (management || editingCard) && !discussion) {
    if (/全部任务|所有任务|哪些|列出|所有自动化/.test(clean)) return choices();
    const name = clean.match(/(?:自动化任务|任务名为)\s*[「“"]([^」”"]+)[」”"]/)?.[1];
    const named = name ? scoped.filter(j => j.spec.title === name) : [];
    const onlyJob = app && scoped.length === 1 && !current ? asPreview(scoped[0]) : undefined;
    const target = name ? (named.length === 1 ? asPreview(named[0]) : undefined) : active ?? onlyJob;
    if (!target) return choices();
    if (/(?:不要|别|不用|如何|怎么|能否|可否|不想|[?？]|吗)/.test(clean) && !correction) {
      return { preview: { ...target, action: "view" } };
    }
    if (/删除|暂停|取消计划/.test(clean) && !correction && !/(?:内容|要求|标题|名称|说明)/.test(clean)) {
      return { preview: { ...target, action: clean.includes("删除") ? "delete" : "pause" } };
    }
    if (correction && !pending && target.original?.status === "draft" && target.spec.kind === "deploy") {
      const prior = [...messages].reverse().find(m => m.role === "user" && !m.local);
      // Anchor relative time to the actual request, never restart a countdown on correction.
      if (prior?.createdAt && !hasSecret(prior.text)) {
        const earlier = automationRequest(prior.text, [], new Date(prior.createdAt));
        if (earlier?.patch.kind === "deploy" && earlier.dueAt && !target.dueAt) {
          return { preview: update({ ...target, dueAt: earlier.dueAt }, prior.text, [], new Date(prior.createdAt)) };
        }
      }
    }
    if (!modify && !editingCard && !correction) return { preview: { ...target, action: "view" } };
    return { preview: update(target, clean, attachments, now) };
  }
  if (!fresh) return null;
  const spec = { ...emptySpec(scope.workspaceId, scope.serverId, scope.locale), ...fresh.patch };
  // Older versions saved file-preparation prompts as blank release drafts.
  // Only propose amending a unique, untouched draft with the matching local chat turn.
  const legacy = /这个|上面|刚才|刚刚/.test(clean) && spec.kind === "deploy" ? scoped.filter(j =>
    j.status === "draft" && j.revision === 1 && !j.dueAt && j.spec.kind === "deploy" &&
    !j.spec.target && !j.spec.repo && !j.spec.attachmentId && !j.spec.health &&
    /(?:文件|页面|网页|html)/i.test(j.spec.prompt) && /测试\s*自动化任务/.test(j.spec.prompt) &&
    messages.some(m => m.local && m.role === "user" && m.text === j.spec.prompt)) : [];
  return { preview: { spec, dueAt: fresh.dueAt, original: legacy.length === 1 ? legacy[0] : undefined } };
}
