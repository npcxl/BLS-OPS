import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { automationApi, type Automation } from "@/api/work-automation";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { AutomationPage } from "../automation/AutomationPage";
import { emptySpec } from "../automation/request";
import { useAutomations, type AutomationController } from "../automation/use-automations";

let controller: AutomationController;
let root: Root;
let jobs: Automation[];
const openChat = vi.fn();
const initial = useExtremeStore.getState();
function TestPage() {
  controller = useAutomations();
  return <AutomationPage controller={controller} onChat={openChat} onNew={vi.fn()} />;
}
const find = (name: string) => Array.from(document.querySelectorAll("button"))
  .find((b) => b.textContent?.trim() === name || b.getAttribute("aria-label") === name);
const click = async (name: string) => {
  const button = find(name);
  if (!button) throw Error("Missing button " + name);
  await act(async () => button.click());
};

describe("自动化任务管理", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("zh-CN");
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 18, 16, 12, 10));
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    openChat.mockClear();
    useExtremeStore.setState({ workspaces: [{
      id: "chat", serverId: "server", server: "example", serverKey: "server", host: "example.test",
      title: "original", messages: [], updatedAt: Date.now(), draft: "", sessionId: "", folders: [],
    }] });
    const spec = { ...emptySpec("chat", "server", "zh-CN"), title: "日常巡检", prompt: "检查服务状态" };
    const job: Automation = {
      id: "a", spec, dueAt: Date.now() + 90_000, updatedAt: Date.now(), status: "scheduled", revision: 1, result: "",
    };
    jobs = [job, { ...job, id: "b", spec: { ...spec, title: "旧任务" }, status: "success", result: "运行正常" }];
    vi.spyOn(automationApi, "list").mockImplementation(async () => [...jobs]);
    vi.spyOn(automationApi, "change").mockImplementation(async (target, action) => {
      jobs = action === "delete" ? jobs.filter((j) => j.id !== target.id) :
        jobs.map((j) => j.id === target.id ? { ...j, status: "paused", revision: j.revision + 1 } : j);
    });
    vi.spyOn(automationApi, "run").mockResolvedValue(null);
    vi.spyOn(automationApi, "save").mockRejectedValue(new Error("Unexpected save"));
    root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () => root.render(<TestPage />));
  });
  afterEach(() => {
    act(() => root.unmount());
    useExtremeStore.setState(initial);
    document.body.replaceChildren();
    vi.restoreAllMocks();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("巡检和发布使用不同的线性图标，详情沿用任务类型，只有执行中显示旋转", async () => {
    jobs[1] = { ...jobs[1], spec: { ...jobs[1].spec, kind: "deploy", title: "发布站点" } };
    await act(async () => controller.refresh());
    const icon = (kind: string) => document.querySelector('[data-automation-kind="' + kind + '"] svg');
    expect(icon("check")).toBeTruthy();
    expect(icon("deploy")).toBeTruthy();
    expect(icon("check")?.innerHTML).not.toBe(icon("deploy")?.innerHTML);
    expect(document.querySelector('li [class*="animate-spin"]')).toBeNull();
    jobs[0] = { ...jobs[0], status: "running" };
    await act(async () => controller.refresh());
    expect(document.querySelectorAll('li [class*="animate-spin"]')).toHaveLength(1);
    await act(async () => icon("deploy")!.closest("button")!.click());
    expect(icon("deploy")).toBeTruthy();
    expect(icon("check")).toBeNull();
    expect(automationApi.run).not.toHaveBeenCalled();
    expect(automationApi.change).not.toHaveBeenCalled();
  });

  it("自动化筛选归零不跳回全部，恢复后沿用选择", async () => {
    await click("待执行1");
    const scheduled = jobs[0];
    jobs[0] = { ...scheduled, status: "running" };
    await act(async () => controller.refresh());
    expect(find("待执行0")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelectorAll("li")).toHaveLength(0);
    expect(find("全部2")).toBeDefined();
    jobs[0] = scheduled;
    await act(async () => controller.refresh());
    expect(document.querySelectorAll("li")).toHaveLength(1);
    expect(document.querySelector("li")?.textContent).toContain("日常巡检");
    expect(automationApi.run).not.toHaveBeenCalled();
  });

  it("自动化筛选计数跟随搜索，清除筛选恢复所有任务", async () => {
    await click("待执行1");
    const input = document.querySelector<HTMLInputElement>('input[aria-label="搜索任务、服务器或发布目录"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "旧任务");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(find("全部1")).toBeDefined();
    expect(find("历史记录1")).toBeDefined();
    expect(find("待执行0")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelectorAll("li")).toHaveLength(0);
    await click("清除筛选");
    expect(document.querySelectorAll("li")).toHaveLength(2);
    expect(input.value).toBe("");
    expect(automationApi.change).not.toHaveBeenCalled();
    expect(automationApi.run).not.toHaveBeenCalled();
  });

  it("按状态筛选，打开历史结果，重新安排保留原记录，返回保留筛选", async () => {
    await click("历史记录1");
    expect(document.querySelectorAll("li")).toHaveLength(1);
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(document.body.textContent).toContain("运行正常");
    expect(find("新建自动化任务")).toBeUndefined();
    await click("重新安排");
    expect(controller.editing).toEqual({ spec: jobs[1].spec, dueAt: 0 });
    await click("查看全部自动化任务");
    expect(find("历史记录1")?.getAttribute("aria-pressed")).toBe("true");
  });

  it("展示原巡检内容，暂停后停留在详情，删除需确认", async () => {
    await act(async () => controller.select("a"));
    expect(document.body.textContent).toContain("检查服务状态");
    expect(document.querySelector('[role="timer"]')?.textContent).toContain("00:01:30");
    await click("打开对话");
    expect(openChat).toHaveBeenCalledWith("chat");
    await click("暂停");
    expect(controller.selected).toBe("a");
    expect(document.querySelector('[role="timer"]')).toBeNull();
    expect(find("重新安排")).toBeDefined();
    await click("删除自动化任务");
    expect(document.querySelector('[role="dialog"]')).toBeTruthy();
    expect(automationApi.change).toHaveBeenCalledTimes(1);
    await click("取消");
    expect(controller.jobs).toHaveLength(2);
  });

  it("点时间只打开选择器，更改后必须回到编辑确认，不直接调度", async () => {
    await act(async () => controller.select("a"));
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-haspopup="dialog"]')!.click());
    await click("30 分钟后");
    await click("确定");
    expect(controller.editing?.original?.id).toBe("a");
    expect(controller.editing?.dueAt).toBe(new Date(2026, 11, 18, 16, 42).getTime());
    expect(automationApi.save).not.toHaveBeenCalled();
  });

  it("到点等待后端状态，不假定任务已经运行，执行时禁止更改", async () => {
    jobs[0] = { ...jobs[0], dueAt: Date.now() + 2000 };
    await act(async () => { await controller.refresh(); controller.select("a"); });
    await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
    expect(document.body.textContent).toContain("等待连接或执行");
    expect(document.querySelector('[role="timer"]')).toBeNull();
    jobs[0] = { ...jobs[0], status: "running" };
    await act(async () => controller.refresh());
    expect(document.body.textContent).toContain("执行中");
    expect(find("暂停")).toBeUndefined();
    expect(find("编辑")).toBeUndefined();
    expect(find("删除自动化任务")).toBeUndefined();
    jobs[0] = { ...jobs[0], status: "failed", result: "巡检未完成" };
    await act(async () => controller.refresh());
    expect(document.body.textContent).toContain("执行失败");
    expect(document.body.textContent).toContain("巡检未完成");
  });
});
