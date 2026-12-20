import { describe, expect, it } from "vitest";
import type { Automation } from "@/api/work-automation";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { asPreview, conversationRequest, type Preview } from "./conversation";
import { emptySpec } from "./request";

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
  it("只在当前服务器和对话内选目标，重名、失效的引用不切换到其他任务", () => {
    const jobs = [scheduled, other, { ...scheduled, id: "copy" }, { ...scheduled, id: "else", spec: { ...scheduled.spec, workspaceId: "chat-b" } }];
    const choose = (text: string) => conversationRequest(text, [], scope, jobs, []);
    expect(choose("暂停自动化任务「巡检服务」")).toEqual({ choices: ["job-a", "copy"] });
    expect(choose("列出自动化任务")).toEqual({ choices: ["job-a", "copy"] });
    expect(conversationRequest("删除这个任务", [], scope, [scheduled], [{ ...message, automation: { jobId: other.id } }]))
      .toEqual({ choices: ["job-a"] });
    expect(conversationRequest("暂停这个任务", [], scope, [scheduled], [])).toBeNull();
  });
  it("只提出状态变更，普通维护和测试素材仍交给对话", () => {
    expect(follow("暂停这个任务")?.action).toBe("pause");
    expect(follow("恢复这个任务")?.action).toBe("resume");
    expect(follow("删除这个任务")?.action).toBe("delete");
    expect(follow("不要删除这个任务")?.action).toBe("view");
    expect(follow("修改 Nginx 配置")).toBeUndefined();
    expect(follow(setup)).toBeUndefined();
  });
});
