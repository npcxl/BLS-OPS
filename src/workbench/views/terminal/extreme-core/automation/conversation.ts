import type { Automation, AutomationSpec } from "@/api/work-automation";
import type { RewriteReview } from "@/components/reactbits/rewrite-diff";
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import type { EditJob } from "./use-automations";
import { automationRequest, directoryTarget, emptySpec, scheduleFromText, scriptRoute, siteFromText, splitPage, workCandidate } from "./request";
import { testPage } from "./html-package";

export type Preview = EditJob & {
  action?: "pause" | "delete" | "resume" | "view";
  reference?: string;
  clarify?: boolean;
  changed?: boolean;
};
export type ConversationCard = {
  messageId: string; preview?: Preview; choices?: string[];
  reviews?: Partial<Record<"title" | "prompt", RewriteReview>>;
  unresolved?: string; saving?: boolean; saveError?: string; methodQuestion?: boolean;
};
type Scope = Pick<AutomationSpec, "workspaceId" | "serverId" | "locale">;
type Intent = Omit<ConversationCard, "messageId"> & { review?: boolean; persist?: boolean };

// Short answers only have meaning within the current automation exchange.
const chooseRelease = /^(?:(?:就|请|选择|用|走|通过|使用|按)\s*)*(?:自动化(?:任务)?(?:发布|部署)?|定时发布|scheduled release)(?:吧|即可)?[。！! ]*$/i;
const submit = /^(?:(?:好[的啊]?|可以|那就|请|帮我|直接|现在|继续|重新|然后|确认|确定|就这样)[，, ]*)*(?:提交(?:并启用)?|保存并启用|确认发布|确认执行|确认创建|安排发布|发布吧|submit|schedule it)(?:一下|吧|了|这个任务|任务|自动化任务|这条任务)?[。！! ]*$/i;

// Review and field edits can be in the same sentence, in either order.
// Never treat a quoted command, a question or a refusal as confirmation.
function requestsReview(text: string) {
  if (/[?？吗]|不要|不用|先别|取消|暂不|暂停|删除|如何|怎么|不提交|不发布|do not|don't/i.test(text)) return false;
  return submit.test(text) || /(?:^|[，,。；;！!\s])(?:请|直接|帮我|然后|可以)*(?:确认(?:发布|提交|部署)|提交(?:吧|一下)?|确定发布|submit\b)(?=$|[，,。；;！!\s]|目录|域名|到|发布到|目标|时间)/i.test(text);
}

function releaseFields(text: string) {
  return /目录|域名|发布到|部署到|上线到|站点|发布路径|目标路径|随便|你定|你决定|你选|domain\b|target\b/i.test(text);
}

function redirectToWork(text: string) {
  if (/[?？吗]|(?:不是|不要|不用|别|无需|不想).{0,8}(?:创建|加入|添加|让你|自动化任务)|如何|怎么|为什么|[\x60“「"]/.test(text)) return false;
  return /自动化任务/.test(text) && /(?:不是|不要|不用|别|而非|别再).{0,18}(?:脚本|cron)|(?:我说的|我讲的|我要的|我的意思|让你|应该).{0,18}自动化任务/i.test(text);
}

function releaseTarget(text: string) {
  const path = text.match(/(?:^|发布到|部署到|线上静态目录|发布路径|目标路径|发布目录|目标目录|(?<!产物)目录|target)\s*(?:就用|使用|用|改成|改为|换成|设为|是|为|[:：])?\s*[\x60"']?(\/[\w./+-]+)(?=$|[\s，,。；;！!\x60"'])/i)?.[1];
  // A path to a single file is not consent to replace the containing site.
  return directoryTarget(path ?? "");
}

function newPreview(fresh: NonNullable<ReturnType<typeof automationRequest>>, scope: Scope, page?: string): Preview {
  const spec = { ...emptySpec(scope.workspaceId, scope.serverId, scope.locale), ...fresh.patch };
  const inline = spec.kind === "deploy" && spec.source === "file" && !spec.attachmentId &&
    (page || fresh.release?.html || /html?|网页|静态页/i.test(spec.prompt));
  // Only supply a sample when the user explicitly requested a new test page.
  const sample = inline && !page && /(?:创建|生成|新建|做|写|create|make|generate).{0,24}(?:html\s*测试页|测试\s*html|测试网页|html test page)/i.test(spec.prompt);
  const heading = scope.locale.startsWith("en") ? "Automated release test" : "自动化发布测试";
  if (sample && !siteFromText(spec.prompt)) spec.title = heading;
  return { spec, dueAt: fresh.dueAt, html: inline ? page ?? (sample ? testPage(heading) : "") : undefined,
    clarify: fresh.release?.clarify && !fresh.dueAt && !spec.target };
}

// Older clients lost the first preview on “自动化任务发布”, then sent “提交吧”
// to the agent. Recover only adjacent local turns, never tool output or another job.
function recoverRelease(messages: ExtremeMessage[], scope: Scope) {
  let end = messages.length - 1;
  const edits: ExtremeMessage[] = [];
  while (messages[end]?.role === "assistant" && !messages[end].local && messages[end - 1]?.role === "user" &&
      (requestsReview(messages[end - 1].text.trim()) || redirectToWork(messages[end - 1].text))) {
    if (hasSecret(messages[end - 1].text)) return;
    if (!redirectToWork(messages[end - 1].text)) edits.unshift(messages[end - 1]);
    end -= 2;
  }
  for (; end > 0; end -= 2) {
    const reply = messages[end], request = messages[end - 1];
    if (!reply.local || reply.role !== "assistant" || !reply.automation || reply.automation.jobId ||
        !request.local || request.role !== "user" || hasSecret(request.text)) return;
    const { instruction: text, page } = splitPage(request.text);
    if (chooseRelease.test(text) || submit.test(text)) continue;
    if (requestsReview(text) || /^(?:目标目录|发布目录|发布到|部署到|改成|时间|域名|\/)/.test(text)) {
      edits.unshift(request);
      continue;
    }
    const fresh = automationRequest(text, [], new Date(request.createdAt ?? 0));
    if (fresh?.patch.kind !== "deploy") return;
    const preview = newPreview(fresh, scope, page);
    if (!request.createdAt) preview.dueAt = 0;
    return edits.reduce((draft, edit) => update(draft, edit.text, [], new Date(edit.createdAt ?? 0)), preview);
  }
}

export function hasSecret(text: string) {
  return /(?:https?:\/\/[^\s/]+@|(?:token|password|api[_-]?key|密码)\s*[:=：]|-----BEGIN .*PRIVATE KEY)/i.test(text);
}

export function asPreview(job: Automation): Preview {
  return { spec: job.spec, dueAt: job.dueAt, original: job, action: "view" };
}

function attachedPage(attachments: ExtremeAttachment[]) {
  const file = attachments.length === 1 ? attachments[0] : undefined;
  return file?.state === "ready" && !file.textPartial && /\.html?$/i.test(file.name) ? file.text : undefined;
}

function update(input: Preview, raw: string, attachments: ExtremeAttachment[], now: Date, pastedPage?: string): Preview {
  const { instruction: text, page } = splitPage(raw);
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
    const target = releaseTarget(text);
    const output = text.match(/产物目录\s*(?:改成|改为|换成|设为|为|[:：])?\s*([\w./+-]+)/)?.[1];
    const ref = text.match(/(?:分支|标签|branch)\s*(?:改成|改为|换成|设为|为|[:：])?\s*([\w./+-]+)/i)?.[1];
    const repo = text.match(/(?:仓库|repo|git)\s*(?:地址)?\s*(?:改成|改为|换成|设为|为|[:：])?\s*((?:https:\/\/|git@)[\w.:/+-]+)/i)?.[1];
    const health = text.match(/(?:健康检查|HTTP 检查)\s*(?:地址)?\s*(?:改成|改为|换成|设为|为|[:：])?\s*(https?:\/\/[\w.:/+-]+)/i)?.[1];
    const site = siteFromText(text);
    if (site && site !== siteFromText(spec.prompt)) {
      const previous = siteFromText(spec.prompt);
      spec.prompt = previous ? spec.prompt.replace(previous, site) : spec.prompt + "\n域名 " + site;
      if (!title) spec.title = "发布 " + site;
      // A different domain invalidates the previous directory and health endpoint.
      spec.target = "";
      spec.health = "";
    }
    if (/改用 ZIP|切换到 ZIP|来源改为 ZIP/i.test(text)) {
      Object.assign(spec, { source: "file", repo: "", path: "", sha256: "", attachmentId: "", fileName: "" });
    }
    if (target) spec.target = target;
    else if (text.startsWith("/") || /(?:发布到|部署到|(?<!产物)目录|目标路径)[^，,。\n]{0,12}\//.test(text) ||
        /(?:目录|路径).{0,18}(?:随便|任意|你选|你定|你来|你决定|都行|都可以)|(?:随便|任意).{0,12}(?:目录|路径)/.test(text)) {
      spec.target = "";
    }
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
  const replacement = spec.kind === "deploy" ? attachedPage(attachments) ?? (!attachments.length ? pastedPage ?? page : undefined) : undefined;
  if (replacement !== undefined) {
    Object.assign(spec, { source: "file", output: ".", repo: "", attachmentId: "", fileName: "", path: "", sha256: "" });
  }
  const html = replacement ?? (spec.kind === "deploy" && spec.source === "file" && spec.attachmentId === input.spec.attachmentId &&
    !/改用 ZIP|切换到 ZIP|来源改为 ZIP/i.test(text) ? input.html : undefined);
  const changed = html !== input.html || dueAt !== input.dueAt ||
    (Object.keys(spec) as (keyof AutomationSpec)[]).some(key => spec[key] !== input.spec[key]);
  return { ...input, html, spec, dueAt, changed, reference: replacement === undefined ? input.reference : undefined,
    action: /恢复|重新安排|重新启用|继续执行/.test(text) ? "resume" : undefined };
}

// Only follow an immediately preceding card or an explicit reference to a Work task.
// Never bind by recency across conversations, or use arbitrary assistant text as parameters.
export function conversationRequest(text: string, attachments: ExtremeAttachment[], scope: Scope,
  jobs: Automation[], messages: ExtremeMessage[], card?: ConversationCard, now = new Date(), pastedPage?: string,
): Intent | null {
  const { instruction: clean, page: inline } = splitPage(text);
  const applyEdits = (preview: Preview) => update(preview, text, attachments, now, pastedPage);
  const last = messages[messages.length - 1];
  const current = last?.automation && last.local && last.role === "assistant" ? last : undefined;
  const pending = current && card && current.id === card.messageId && card.preview?.spec.workspaceId === scope.workspaceId &&
    card.preview.spec.serverId === scope.serverId ? card.preview : undefined;
  const scoped = jobs.filter(j => j.spec.workspaceId === scope.workspaceId && j.spec.serverId === scope.serverId);
  const currentJob = scoped.find(j => j.id === current?.automation?.jobId);
  const answering = !!current && card?.messageId === current.id && card.methodQuestion;
  const route = scriptRoute(clean, !!current);
  // Handle this before confirmations, field edits and the pending-card fallback.
  // The agent can generate scripts, subject to normal execution and approval rules.
  if (route === "agent" || route === "code") return null;
  if (route === "ask") {
    const candidate = workCandidate(clean, attachments, now);
    const preview = pending ?? (currentJob ? asPreview(currentJob) :
      candidate?.patch.kind === "deploy" ? newPreview(candidate, scope, attachedPage(attachments) ?? pastedPage ?? inline) : undefined);
    return { methodQuestion: true, preview };
  }
  if (answering) {
    if (/^(?:取消|算了|先不做|cancel)[。！! ]*$/i.test(clean)) return { preview: pending, choices: pending ? undefined : scoped.map(job => job.id) };
    if (/^(?:用|使用|选|选择|走|use\s+)?\s*(?:Work(?:\s*(?:自动化任务|自动化|automations?))?|自动化任务|自动化|静态站点发布|只读巡检|automations?|static site release|read-only inspection)[。！! ]*$/i.test(clean)) {
      if (pending) return { preview: { ...pending, clarify: false } };
      const kind = /静态站点发布|static site release/i.test(clean) ? "deploy" : /只读巡检|read-only inspection/i.test(clean) ? "check" : undefined;
      if (!kind) return { methodQuestion: true };
      return { preview: { spec: { ...emptySpec(scope.workspaceId, scope.serverId, scope.locale), kind, title: clean }, dueAt: 0 } };
    }
    if (requestsReview(clean) || /^(?:好的?|可以|确认|继续|是的|执行|ok|yes)[。！! ]*$/i.test(clean)) {
      return { methodQuestion: true, preview: pending };
    }
  }
  const review = requestsReview(clean);
  const selecting = chooseRelease.test(clean);
  const redirect = redirectToWork(clean) && !automationRequest(clean, attachments, now)?.addToWork;
  const continuing = /^(?:继续(?:执行)?|重试|再试一次|改用自动化任务|用自动化任务发布|continue|retry)[。！! ]*$/i.test(clean);
  const recovered = (current || redirect || review || selecting || continuing || releaseFields(clean) || releaseTarget(clean)) &&
    !currentJob && (!pending || chooseRelease.test(pending.spec.prompt))
    ? recoverRelease(messages, scope) : undefined;
  const active = recovered ?? pending ?? (currentJob ? asPreview(currentJob) : undefined);
  if (redirect && !/时间|要求|改成|修改/.test(clean)) {
    if (!active) return { choices: scoped.map(job => job.id) };
    return { preview: { ...active, clarify: false }, persist: !active.original };
  }
  if (review && (active || current)) {
    if (!active) return { choices: scoped.map(job => job.id) };
    if (active.action === "delete" || active.action === "pause") return { preview: active };
    const previous = active.original;
    if (previous && !scoped.some(job => job.id === previous.id && job.revision === previous.revision && job.status === previous.status)) {
      return { preview: active };
    }
    if (previous && active.action === "view" && previous.status !== "draft") return { preview: active };
    const preview = applyEdits(active);
    // Keep an incomplete compound request in chat so the user can answer
    // directly. An explicit standalone submit still opens the full form.
    const askTarget = preview.spec.kind === "deploy" && !preview.spec.target && releaseFields(clean);
    return { review: !askTarget, persist: askTarget && preview.changed && previous?.status === "draft",
      preview: { ...preview, action: active.action, clarify: false, changed: undefined } };
  }
  if (selecting && active?.spec.kind === "deploy") {
    return { preview: { ...active, clarify: false } };
  }
  const app = /自动化任务|自动化里|automation\b/i.test(clean);
  // An explicit addition describes inspection work. Times in that text belong
  // to the inspection itself and must not reschedule the existing job.
  const addition = clean.match(/(?:^|[，,。]|巡检内容|巡检项|这个任务|该任务|[」”"])\s*(?:请|帮我|再)?(?:增加|追加|添加|加上|补充)(?:一项)?\s*(.+)$/)?.[1]?.trim();
  if (addition && /检查|巡检|检测|查看|统计|监控/.test(addition) && !/任务/.test(addition) &&
      !attachments.length && !inline && !pastedPage &&
      !/不要|不用|无需|别|取消|暂停|删除|如何|怎么|[?？]|吗|新建|创建|另建|提交|改为|改成/.test(clean) &&
      (app || /巡检任务/.test(clean) || active?.spec.kind === "check")) {
    const name = clean.match(/(?:自动化任务|巡检任务|任务名为)\s*[「“"]([^」”"]+)[」”"]/)?.[1];
    const matches = scoped.filter(job => job.spec.kind === "check" && (!name || job.spec.title === name));
    const target = !name && current ? active : matches.length === 1 ? asPreview(matches[0]) : undefined;
    if (!target || target.spec.kind !== "check") return { choices: matches.map(job => job.id) };
    const prompt = [target.spec.prompt, addition].filter(Boolean).join("\n");
    return { preview: { ...target, spec: { ...target.spec, prompt }, action: undefined, changed: true } };
  }
  const correction = /(?:在|用|到|从)(?:应用内的?|软件里的?|OPS\s*)?自动化(?:任务)?(?:里|中|内|上)/i.test(clean);
  const linked = /这个任务|该任务|刚才的任务|上个任务|这条任务|已有任务|那(个|条)任务|草稿/.test(clean);
  const modify = /暂停|恢复|删除|取消|修改|调整|更改|改成|改为|换成|改名|重命名|设置|重新安排|修复|编辑|继续执行|启用|改一下|改到|推迟|提前/.test(clean);
  const follow = clean.replace(/^(?:(?:然后|请|帮我|把|给我|再|这个任务|这个|该任务)\s*)+/, "");
  const field = /^(?:任务)?(?:分支|仓库|标题|名称|内容|说明|要求|类型|发布目录|目标目录|产物目录|域名|健康检查|巡检内容|时间|发布到|部署到|每天|每周|明天|[一二三四五六七八九十\d]+\s*分钟后)/;
  const editVerb = /^(?:暂停|恢复|删除|取消|编辑|启用|调整|修复|保存|确认|继续执行|重新安排|仅失败通知|关闭通知|全部通知|关闭健康检查|仅一次|取消重复)(?:$|[吧一下掉，。,！! ]|任务|自动化|这个)|^(?:改成|改为|改到|改名|改用|换成|重命名|推迟|延后|提前)/;
  const editingCard = !!current && (field.test(follow) || editVerb.test(follow) ||
    (active?.spec.kind === "deploy" && (attachedPage(attachments) !== undefined ||
      /^(?:今天|今晚|后天|明早|上午|下午|晚上|\d{1,2}[:：]\d{2})/.test(follow) && scheduleFromText(follow, now).matched)) ||
    field.test(follow.replace(/^(?:更改|修改|调整|设置|改一下|换一下)\s*/, "")) ||
    (attachments.length === 1 && /\.zip$/i.test(attachments[0].name)));
  const management = correction || (app || linked && !!current) && modify || app && /查看|打开|列出|有哪些|状态|详情|进度/.test(clean);
  const prior = continuing && last?.role === "assistant" && !current
    ? [...messages].reverse().find(m => m.role === "user") : undefined;
  const previous = prior && !hasSecret(prior.text) ? automationRequest(prior.text, [], new Date(prior.createdAt ?? now)) : null;
  const replay = previous?.patch.kind === "deploy" ? previous : null;
  const fresh = replay ?? automationRequest(clean, attachments, now);
  const editingRelease = active?.spec.kind === "deploy" && (!active.action || active.original?.status === "draft" && active.action === "view");
  if (editingRelease && releaseFields(clean) && !/新建|另建|再建|删除|暂停|取消|不要|先别|如何|怎么|[?？]/.test(clean) &&
      !/创建.{0,16}自动化任务/.test(clean)) {
    return { preview: { ...applyEdits(active), clarify: false } };
  }
  if (editingRelease && (/^\/[\w./+-]+$/.test(clean) || ((inline || pastedPage) && !fresh && !attachments.length))) {
    return { preview: applyEdits(active) };
  }
  if (active?.spec.kind === "deploy" && !active.action && (continuing ||
      /^(?:确定|确认|是的|就用自动化任务|自动化发布|好的?|发布吧|按这个发布)[。！! ]*$/.test(clean))) {
    return { preview: { ...active, clarify: false } };
  }
  if (editingRelease && fresh?.patch.kind === "deploy" &&
      /(?:这个|上面|刚才|刚刚|它)/.test(clean) && !/另建|再建|新建/.test(clean)) {
    return { preview: { ...applyEdits(active), clarify: false } };
  }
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
    return { preview: applyEdits(target) };
  }
  if (!fresh) {
    // A pending deployment owns ambiguous replies. Never silently hand an
    // unrecognised answer to an agent with shell access.
    if (editingRelease && !/^(?:只准备文件|只准备 HTML 文件|查询|查看|列出|检查|分析|解释|新问题|换个话题|list\b|show\b|check\b)/i.test(clean)) {
      return { preview: active, unresolved: clean };
    }
    return null;
  }
  const page = attachedPage(attachments) ?? (replay && prior ? splitPage(prior.text).page : pastedPage ?? inline);
  const preview = newPreview(fresh, scope, page);
  const { spec } = preview;
  // Older versions saved file-preparation prompts as blank release drafts.
  // Only propose amending a unique, untouched draft with the matching local chat turn.
  const legacy = /这个|上面|刚才|刚刚/.test(clean) && spec.kind === "deploy" ? scoped.filter(j =>
    j.status === "draft" && j.revision === 1 && !j.dueAt && j.spec.kind === "deploy" &&
    !j.spec.target && !j.spec.repo && !j.spec.attachmentId && !j.spec.health &&
    /(?:文件|页面|网页|html)/i.test(j.spec.prompt) && /测试\s*自动化任务/.test(j.spec.prompt) &&
    messages.some(m => m.local && m.role === "user" && m.text === j.spec.prompt)) : [];
  const explicitDraft = !replay && !preview.clarify && !legacy.length && fresh.addToWork;
  return { persist: explicitDraft, preview: { ...preview, dueAt: replay && !prior?.createdAt ? 0 : fresh.dueAt,
    original: legacy.length === 1 ? legacy[0] : undefined } };
}
