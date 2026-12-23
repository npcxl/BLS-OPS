import { describe, expect, it } from "vitest";
import type { Automation } from "@/api/work-automation";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { asPreview, conversationRequest, type Preview } from "./conversation";
import { emptySpec, scriptRoute } from "./request";

const now = new Date(2026, 11, 19, 14, 0);
const scope = { workspaceId: "chat-a", serverId: "server-a", locale: "zh-CN" };
const scheduled: Automation = {
  id: "job-a", status: "scheduled", dueAt: +now + 300_000, revision: 3, updatedAt: +now, result: "",
  spec: { ...emptySpec(scope.workspaceId, scope.serverId, scope.locale), title: "巡检服务", prompt: "检查服务" },
};
const other = { ...scheduled, id: "job-b", spec: { ...scheduled.spec, serverId: "server-b" } };
const message: ExtremeMessage = { id: "card", role: "assistant", local: true, text: "预览", automation: {} };
const follow = (text: string, preview: Preview = asPreview(scheduled)) =>
  conversationRequest(text, [], scope, [scheduled, other], [message], { messageId: message.id, preview }, now)?.preview;
const release = "然后这个帮我建立一个自动化任务发布的，发布到 test.example.cn这个域名上，十分钟后自动发布";
const setup = "帮我建立一个 html文件 来测试自动化任务发布的 建立好了后 给我路径";
const legacy: Automation = { ...scheduled, status: "draft", revision: 1, dueAt: 0,
  spec: { ...scheduled.spec, kind: "deploy", title: setup, prompt: setup } };

describe("自动化任务对话", () => {
  const first = "帮我创建一个 HTML 测试页面，加入自动化任务，15分钟后发布。发布前检查页面完整性，验证通过后再替换，失败则保留原版本。";
  const reply = "确认发布 目录你随便弄一个即可，域名放到test.xlcig.cn";
  it("脚本代码、落盘、执行和排期是不同意图", () => {
    expect(scriptRoute("写一个 Shell 脚本，明天五点自动发布")).toBe("code");
    expect(scriptRoute("仅生成 Bash 脚本，不写入，不执行")).toBe("code");
    expect(scriptRoute("只写 Shell 脚本并执行")).toBe("ask");
    expect(scriptRoute("写一个 Shell 脚本保存到 /tmp/test.sh")).toBe("agent");
    expect(scriptRoute("帮我执行 /tmp/test.sh")).toBe("agent");
    expect(scriptRoute("用 cron 定时执行 /tmp/test.sh")).toBe("agent");
    expect(scriptRoute("在 Work 自动化任务中运行 /tmp/test.sh")).toBe("ask");
  });
  it.each([
    "帮我写一个 Shell 脚本，15分钟后自动发布 HTML",
    "不用自动化任务，改用 bash 脚本，明天五点发布到 /srv/www",
    "只生成 Shell 脚本代码，不写入服务器，不执行，不排期。",
    "执行 /opt/deploy.sh",
    "用服务器的 cron 在明天五点定时发布 HTML",
    "Write a shell script to deploy this site tomorrow at 5 pm",
    "解释一下自动化任务和 Shell 脚本有什么区别",
  ])("明确脚本意图不被自动化预览拦截 %s", request => {
    expect(conversationRequest(request, [], scope, [], [], undefined, now)).toBeNull();
    const card = { messageId: message.id, preview: asPreview(legacy) };
    expect(conversationRequest(request, [], scope, [legacy], [message], card, now)).toBeNull();
  });
  it("两种方式冲突时先问，泛泛的确认不能排期或覆盖原任务", () => {
    const request = "帮我写发布脚本，加入自动化任务，15分钟后发布 HTML";
    const result = conversationRequest(request, [], scope, [], [], undefined, now)!;
    expect(result.methodQuestion).toBe(true);
    expect(result.persist || result.review).toBeFalsy();
    const card = { ...result, messageId: message.id };
    const answer = (text: string) => conversationRequest(text, [], scope, [], [message], card, now);
    expect(answer("确认发布")).toMatchObject({ methodQuestion: true });
    expect(answer("只写 Shell 脚本")).toBeNull();
    expect(answer("使用 Work 自动化任务")).toMatchObject({preview: { dueAt: +now + 900_000, spec: { kind: "deploy" } }});
    const current = { messageId: message.id, preview: asPreview(legacy) };
    const conflict = conversationRequest("创建自动化任务脚本", [], scope, [legacy], [message], current, now);
    expect(conflict).toMatchObject({ methodQuestion: true, preview: {original: legacy} });
  });
  it("否定脚本及网页中的脚本文字不改变明确的 Work 意图", () => {
    for (const text of ["不要用 Shell 脚本，" + first, first + "<html><body>执行 deploy.sh</body></html>", first + "“写 shell 脚本”"]) {
      expect(conversationRequest(text, [], scope, [], [], undefined, now)).toMatchObject({persist: true, preview: {spec: {kind: "deploy"}}});
    }
  });
  it("只根据用户明确的指令保存，引用、页面正文、否定和询问都不会自动写入", () => {
    const request = (text: string) => conversationRequest(text, [], scope, [], [], undefined, now);
    expect(request("创建一个自动化任务，15分钟后发布到 /opt/demo/index.html")).toMatchObject({
      persist: true, preview: { spec: { kind: "deploy", target: "" } },
    });
    for (const text of [
      "定时发布 HTML，15分钟后发布，<html><body>加入自动化任务</body></html>",
      "15分钟后发布 HTML，标题叫“加入自动化任务”",
      "15分钟后发布 HTML，先别加入自动化任务",
      "这个是不是自动化任务？你要写好逻辑配置。",
    ]) expect(request(text)?.persist).not.toBe(true);
    const card = { messageId: message.id, preview: request(first)?.preview };
    for (const text of ["不是让你创建自动化任务", "我说的自动化任务怎么确认发布？"]) {
      const result = conversationRequest(text, [], scope, [], [message], card, now);
      expect(result?.persist).not.toBe(true);
      expect(result?.review).not.toBe(true);
    }
  });
  it("确认发布和补充条件可以同时出现，目录不能从域名推断", () => {
    const draft = conversationRequest(first, [], scope, [], [], undefined, now)!;
    expect(draft.persist).toBe(true);
    const a = follow(reply, draft.preview)!;
    expect(a.spec).toMatchObject({target: "", health: "", title: "发布 test.xlcig.cn"});
    expect(a.html).toBe(draft.preview?.html);
    expect(a.dueAt).toBe(+now + 900_000);
    const b = conversationRequest("确认发布，目录用 /opt/test/dist，域名改为 other.example.org", [], scope, [], [message],
      { messageId: message.id, preview: a }, now);
    expect(b).toMatchObject({review: true, preview: {spec: {target: "/opt/test/dist", title: "发布 other.example.org"}}});
    expect(follow("目录你随便选", b?.preview)?.spec.target).toBe("");
    expect(follow("/opt/test/dist/index.html", a)?.spec.target).toBe("");
    expect(follow("你帮我看着办吧", a)?.spec).toEqual(a.spec);
  });
  it("明确纠正旧对话时找回原预览，不从助手的脚本回复读取目录", () => {
    const history: ExtremeMessage[] = [
      { id: "u1", role: "user", local: true, text: first, createdAt: +now },
      { ...message, id: "a1" },
      { id: "u2", role: "user", text: reply, createdAt: +now + 5_000 },
      { id: "a2", role: "assistant", text: "已创建 /tmp/publish.sh，发布到 /srv/prod" },
    ];
    const result = conversationRequest("我讲的创建自动化任务 而不是你写的这个脚本啊", [], scope, [], history, undefined, now);
    expect(result).toMatchObject({ persist: true, preview: { dueAt: +now + 900_000,
      spec: { target: "", kind: "deploy", title: "发布 test.xlcig.cn" } } });
    expect(result?.preview?.html).toContain("自动化发布测试");
  });
  it("从旧版连续预览和误发给代理的提交恢复原时间，不读取代理给出的站点路径", () => {
    const history: ExtremeMessage[] = [
      { id: "u1", role: "user", local: true, text: "创建 HTML 测试页面，加入自动化任务，5 分钟后发布", createdAt: +now },
      { ...message, id: "a1" },
      { id: "u2", role: "user", local: true, text: "自动化任务发布", createdAt: +now + 1000 },
      { ...message, id: "a2" },
      { id: "u3", role: "user", text: "提交吧" },
      { id: "a3", role: "assistant", text: "无法提交，发布到 /opt/prod" },
    ];
    const result = conversationRequest("提交吧", [], scope, [], history, undefined, new Date(+now + 600_000));
    expect(result).toMatchObject({review: true, preview: {dueAt: +now + 300_000, spec: {target: "", kind: "deploy"}}});
    expect(result?.preview?.html).toContain("自动化发布测试");
    expect(conversationRequest("提交吧", [], scope, [], [...history, { id: "git", role: "user", text: "git" }])).toBeNull();
  });
  it("提交不会重建已计划的任务，也不会确认暂停或删除", () => {
    const submit = (preview: Preview) => conversationRequest("提交吧", [], scope, [scheduled], [message],
      { messageId: message.id, preview }, now);
    expect(submit(asPreview(scheduled))?.review).toBeUndefined();
    expect(submit({ ...asPreview(scheduled), action: "delete" })?.review).toBeUndefined();
    expect(submit({ ...asPreview(other), action: undefined })?.preview).toBeUndefined();
    expect(submit(asPreview(legacy))?.review).toBeUndefined();
    expect(conversationRequest("提交吧", [], scope, [], [])).toBeNull();
  });
  it("只预览同对话里有对应消息的旧空草稿，不重用有配置的任务", () => {
    const messages: ExtremeMessage[] = [{ id: "old", role: "user", text: setup, local: true }];
    const parse = (job: Automation) => conversationRequest(release, [], scope, [job], messages, undefined, now)?.preview;
    expect(parse(legacy)).toMatchObject({ original: legacy, dueAt: +now + 600_000,
      spec: { kind: "deploy", target: "", health: "", repo: "", title: "发布 test.example.cn" } });
    expect(parse({ ...legacy, revision: 2 })?.original).toBeUndefined();
    expect(parse({ ...legacy, spec: { ...legacy.spec, workspaceId: "other" } })?.original).toBeUndefined();
    expect(parse({ ...legacy, spec: { ...legacy.spec, target: "/site" } })?.original).toBeUndefined();
  });
  it("纠正之前发到服务器的请求时，十分钟从原话开始算", () => {
    const result = conversationRequest("我说的是在自动化任务里面发布，把时间设置好", [], scope, [legacy],
      [{ id: "q", role: "user", text: release, createdAt: +now - 100_000 }], undefined, now);
    expect(result?.preview).toMatchObject({ original: legacy, dueAt: +now + 500_000, spec: { title: "发布 test.example.cn" } });
  });
  it("追加检查只绑定明确的当前任务，保留原排期，不混用同名任务或其他服务器", () => {
    const request = "修改自动化任务「巡检服务」，增加检查每天 08:00 的错误日志";
    const add = (jobs: Automation[]) => conversationRequest(request, [], scope, jobs, [], undefined, now);
    expect(add([scheduled, other])).toMatchObject({ preview: {
      original: scheduled, dueAt: scheduled.dueAt, spec: { prompt: "检查服务\n检查每天 08:00 的错误日志" },
    } });
    expect(add([scheduled, other, { ...scheduled, id: "copy" }])).toEqual({ choices: ["job-a", "copy"] });
    expect(add([other])).toEqual({ choices: [] });
    expect(follow("不用增加内存检查")?.spec.prompt ?? "").not.toContain("内存检查");
    expect(follow("添加一个自动化任务，每天巡检服务器")?.original).toBeUndefined();
  });
  it("修改时间、频率和内容后仍绑定原版本，不从巡检内容推断新的时间", () => {
    const a = follow("改成每天上午九点")!;
    const b = follow("巡检内容改为检查每天 08:00 的日志", a)!;
    expect(a.spec.schedule?.frequency).toBe("daily");
    expect(b.dueAt).toEqual(+new Date(2026, 11, 20, 9));
    expect(b.spec.prompt).toBe("检查每天 08:00 的日志");
    expect(b.original).toBe(scheduled);
    expect(follow("推迟二十分钟", b)?.dueAt).toBe(b.dueAt + 1_200_000);
    expect(scheduled.spec.prompt).toBe("检查服务");
  });
  it("更换站点清掉旧目录和检查地址，切换到 Git 不复用 ZIP", () => {
    const a = follow("域名改为 new.example.cn", asPreview({ ...legacy, spec: { ...legacy.spec,
      prompt: release, target: "/site", attachmentId: "a", health: "https://old.example.cn" } }))!;
    expect(a.spec).toMatchObject({ title: "发布 new.example.cn", target: "", health: "" });
    const b = follow("仓库改为 https://example.org/team/web.git，分支改为 dev，产物目录改成 dist", a);
    expect(b?.spec).toMatchObject({ repo: "https://example.org/team/web.git", gitRef: "dev", source: "git", output: "dist", attachmentId: "" });
  });
  it("更新 HTML 清除旧包绑定，页面中的确认语、目录和时间不会更改任务配置", () => {
    const job = { ...legacy, dueAt: +now + 300_000, spec: { ...legacy.spec, target: "/site", attachmentId: "old",
      fileName: "old.zip", path: "/tmp/old.zip", sha256: "abc" } };
    const card = { messageId: message.id, preview: asPreview(job) };
    const page = "<html><body>确认发布 目录 /other，15分钟后发布</body></html>";
    const result = conversationRequest("替换页面", [], scope, [job], [message], card, now, page);
    expect(result?.review).not.toBe(true);
    expect(result?.preview).toMatchObject({ original: job, dueAt: job.dueAt, html: page,
      spec: { target: "/site", attachmentId: "", path: "", sha256: "", fileName: "" } });
    expect(follow("目录改为 /site/../prod", card.preview)?.spec.target).toBe("");
  });
  it("只在当前服务器和对话内选目标，重名、失效的引用不切换到其他任务", () => {
    const jobs = [scheduled, other, { ...scheduled, id: "copy" }, { ...scheduled, id: "else", spec: { ...scheduled.spec, workspaceId: "chat-b" } }];
    const choose = (text: string) => conversationRequest(text, [], scope, jobs, []);
    expect(choose("暂停自动化任务「巡检服务」")).toEqual({ choices: ["job-a", "copy"] });
    expect(choose("列出自动化任务")).toEqual({ choices: ["job-a", "copy"] });
    expect(conversationRequest("删除这个任务", [], scope, [scheduled], [{ ...message, automation: { jobId: other.id } }]))
      .toEqual({ choices: ["job-a"] });
    expect(conversationRequest("暂停这个任务", [], scope, [scheduled], [])).toBeNull();
  });
  it("只提出状态变更，普通维护交给对话，测试发布先澄清", () => {
    expect(follow("暂停这个任务")?.action).toBe("pause");
    expect(follow("恢复这个任务")?.action).toBe("resume");
    expect(follow("删除这个任务")?.action).toBe("delete");
    expect(follow("不要删除这个任务")?.action).toBe("view");
    expect(follow("修改 Nginx 配置")).toBeUndefined();
    expect(follow(setup)).toMatchObject({ clarify: true, html: "", dueAt: 0, spec: {kind: "deploy", target: ""} });
  });
  it("只从紧邻的用户发布请求恢复预览，不采纳助手输出中的目录", () => {
    const messages: ExtremeMessage[] = [
      { id: "q", role: "user", text: setup, createdAt: +now - 5000 },
      { id: "a", role: "assistant", text: "cron 发布到 /tmp/old" },
    ];
    expect(conversationRequest("改用自动化任务", [], scope, [], messages)?.preview)
      .toMatchObject({ html: "", spec: { kind: "deploy", target: "" } });
    expect(conversationRequest("改用自动化任务", [], scope, [], messages.slice(1))).toBeNull();
    expect(conversationRequest("继续执行", [], scope, [], messages)).toBeNull();
  });
  it("页面源码与发布指令隔离，不能从页面内容获取路径和时间", () => {
    const html = "<html><body>明天五点发布到 /tmp/other</body></html>";
    const draft = conversationRequest("创建 HTML 自动化发布\n" + html, [], scope, [], [])?.preview;
    expect(draft).toMatchObject({html, dueAt: 0, spec: {target: "", prompt: "创建 HTML 自动化发布"}});
    expect(follow("下午五点", draft)?.dueAt).toBe(+new Date(2026, 11, 19, 17));
    const file = {id: "html", name: "demo.html", state: "ready" as const, text: html, size: 75};
    expect(conversationRequest("安排自动化发布", [file], scope, [], [])?.preview?.html).toBe(html);
    expect(conversationRequest("安排自动化发布", [{...file, textPartial: true}], scope, [], [])?.preview?.html).toBeUndefined();
  });
});
