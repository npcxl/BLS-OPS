import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { automationApi, type Automation } from "@/api/work-automation";
import { compareRewrite } from "@/components/reactbits/rewrite-diff";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { AutomationChatCard, AutomationChatContext } from "../automation/AutomationChatCard";
import { AutomationEditor } from "../automation/AutomationEditor";
import { emptySpec } from "../automation/request";
import { useAutomations, type AutomationController } from "../automation/use-automations";

let control: AutomationController;
let root: Root;
let job: Automation;
let holder: HTMLDivElement;
const state = useExtremeStore.getState;
const before = state();
const previousMotion = useExtremeSettingsStore.getState().motion;
const language = i18n.language;
const openTask = vi.fn();

function Preview() {
  control = useAutomations();
  const messages = useExtremeStore(s => s.messages);
  const message = messages[messages.length - 1];
  return <AutomationChatContext.Provider value={{ ...control, setDraft: vi.fn(), openTask }}>
    {message && <AutomationChatCard message={message} />}
    {control.editing && <AutomationEditor initial={control.editing} controller={control} />}
  </AutomationChatContext.Provider>;
}

beforeEach(async () => {
  openTask.mockClear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ motion: "reduced" });
  state().enter("server-1", "dev", "session-1");
  const owner = state().ensureWorkspace()!;
  job = {
    id: "a", revision: 3, dueAt: Date.now() + 3600000, updatedAt: Date.now(), status: "scheduled", result: "",
    spec: { ...emptySpec(owner, "server-1", "zh-CN"), title: "日常巡检", prompt: "检查磁盘，汇总服务日志，核对内存。" },
  };
  vi.spyOn(automationApi, "list").mockImplementation(async () => [job]);
  vi.spyOn(automationApi, "change").mockResolvedValue();
  vi.spyOn(automationApi, "run").mockResolvedValue(null);
  vi.spyOn(automationApi, "save").mockImplementation(async (spec, dueAt) => ({ ...job, spec, dueAt, revision: 4 }));
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
  await act(async () => root.render(<Preview />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  useExtremeStore.setState(before, true);
  useExtremeSettingsStore.setState({ motion: previousMotion });
  await i18n.changeLanguage(language);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function say(text: string) {
  await act(async () => { expect(control.capture(text, [], vi.fn())).toBe(true); });
}
async function click(label: string, parent: ParentNode = document) {
  const button = Array.from(parent.querySelectorAll("button")).find(b =>
    b.textContent?.trim() === label || b.getAttribute("aria-label") === label);
  expect(button?.disabled, label).toBe(false);
  await act(async () => button!.click());
}
const editor = () => document.querySelector<HTMLElement>('[role="dialog"]')!;
const review = () => holder.querySelector<HTMLElement>('.rewrite-diff[aria-label="巡检内容"]')!;
const draft = () => control.cards[state().workspaceId!].preview!.spec;

it("查看中的计划随调度状态更新，执行中不显示确认入口", async () => {
  await say("查看自动化任务「日常巡检」");
  expect(holder.textContent).toContain("已计划");
  job = { ...job, status: "running", revision: job.revision + 1 };
  await act(async () => control.refresh());
  expect(holder.textContent).toContain("执行中");
  expect(holder.querySelector('[class*="animate-spin"]')).toBeTruthy();
  expect(holder.textContent).not.toContain("编辑并确认");
  await click("任务详情");
  expect(openTask).toHaveBeenCalledExactlyOnceWith(job.id);
  expect(automationApi.save).not.toHaveBeenCalled();
});

it("已排期的回执和查看请求直接进原任务，明确改期才需要确认", async () => {
  job.spec.title = "磁盘检查";
  await act(async () => control.show(job));
  expect(holder.textContent).toContain("已计划");
  expect(holder.textContent).not.toContain("编辑并确认");
  expect(holder.querySelector('[data-automation-kind="check"] .lucide-hard-drive')).toBeTruthy();
  expect(holder.querySelector(".lucide-calendar-clock")).toBeTruthy();
  await click("任务详情");
  expect(openTask).toHaveBeenCalledExactlyOnceWith(job.id);
  expect(editor()).toBeNull();
  await say("查看自动化任务「磁盘检查」");
  const { messages } = state();
  expect(messages[messages.length - 1].text).toContain("已计划");
  expect(holder.textContent).not.toContain("编辑并确认");
  await say("提交吧");
  expect(editor()).toBeNull();
  expect(holder.textContent).not.toContain("编辑并确认");
  await say("改成 30 分钟后");
  expect(holder.textContent).toContain("待确认");
  expect(holder.textContent).toContain("确认更改前，原计划仍然有效");
  await click("编辑并确认");
  expect(control.editing?.original?.id).toBe(job.id);
  expect(automationApi.save).not.toHaveBeenCalled();
  expect(automationApi.run).not.toHaveBeenCalled();
});

it("核对巡检内容时可逐处接受、拒绝和撤销，点编辑或回复提交都使用同一草稿", async () => {
  const next = "检查网络，汇总服务日志，核对端口。";
  await say("修改自动化任务「日常巡检」，巡检内容改为" + next);
  expect(review().querySelectorAll("[data-edit]")).toHaveLength(2);
  expect(review().querySelector(".rewrite-diff__removed")?.textContent).toBe("磁盘");
  expect(review().getAttribute("data-reduced")).toBe("true");
  await click("下一处改动", review());
  await click("拒绝改动", review());
  expect(draft().prompt).toBe("检查网络，汇总服务日志，核对内存。");
  await click("撤销", review());
  expect(draft().prompt).toBe(next);
  await click("拒绝改动", review());
  await click("接受改动", review());
  expect(review().textContent).toContain("已核对");
  await click("编辑并确认");
  expect(editor().querySelector("textarea")?.value).toBe(draft().prompt);
  await click("取消", editor());
  await say("提交吧");
  expect(editor().querySelector("textarea")?.value).toBe("检查网络，汇总服务日志，核对内存。");
  expect(automationApi.save).not.toHaveBeenCalled();
  await click("确认并定时巡检", editor());
  expect(automationApi.save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    prompt: "检查网络，汇总服务日志，核对内存。",
  }), job.dueAt, true, expect.anything(), job);
  expect(job.spec.prompt).toBe("检查磁盘，汇总服务日志，核对内存。");
  expect(automationApi.run).not.toHaveBeenCalled();
  expect(automationApi.change).not.toHaveBeenCalled();
});

it("拒绝整段追加后仍可撤销，任务版本变化时旧卡片禁用", async () => {
  await say("把之前的巡检任务改一下，增加内存检查");
  expect(draft().prompt).toBe(job.spec.prompt + "\n内存检查");
  await click("拒绝改动", review());
  expect(draft().prompt).toBe(job.spec.prompt);
  await click("撤销", review());
  expect(draft().prompt).toContain("内存检查");
  await click("接受改动", review());
  await say("推迟 10 分钟");
  expect(draft().prompt).toContain("内存检查");
  expect(review().textContent).toContain("已核对");
  await click("撤销", review());
  expect(review().querySelector("[data-edit]")).toBeTruthy();
  expect(control.cards[state().workspaceId!].preview?.dueAt).toBe(job.dueAt + 600000);
  job = { ...job, revision: 4 };
  await act(async () => control.refresh());
  expect(review()).toBeNull();
  expect(holder.textContent).toContain("任务状态已变化");
  await say("提交吧");
  expect(editor()).toBeNull();
  expect(automationApi.save).not.toHaveBeenCalled();
});

it("手工编辑已有名称可对比和返回编辑，时间变化与新建不显示对比", async () => {
  await say("修改自动化任务「日常巡检」，推迟十分钟");
  expect(holder.querySelector(".rewrite-diff")).toBeNull();
  await click("编辑并确认");
  const input = () => editor().querySelector<HTMLInputElement>('input[placeholder="例如，更新官网前端"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input(), "夜间巡检");
    input().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click("对比修改", editor());
  await click("拒绝改动", editor());
  await click("返回编辑", editor());
  expect(input().value).toBe(job.spec.title);
  await click("取消", editor());
  await act(async () => control.edit({ spec: job.spec, dueAt: job.dueAt }));
  expect(editor().textContent).not.toContain("对比修改");
  expect(automationApi.save).not.toHaveBeenCalled();
});

it("中英文、换行和表情的差异能完整还原两份文本，超长粘贴只生成一处改动", () => {
  const a = "巡检 nginx 服务\n并核对 CPU 负载 👩‍💻";
  const b = "巡检 redis 服务\n核对磁盘和 CPU 负载 📈";
  const { parts } = compareRewrite(a, b);
  expect(parts.map(p => p.before).join("")).toBe(a);
  expect(parts.map(p => p.after).join("")).toBe(b);
  expect(compareRewrite(a, a).count).toBe(0);
  expect(compareRewrite("A".repeat(9000), b).count).toBe(1);
});
