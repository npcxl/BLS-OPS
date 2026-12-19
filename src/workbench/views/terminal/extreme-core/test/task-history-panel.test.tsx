/**
 * 任务历史面板回归与交互测试：
 * 1. 切换多条任务时「给这个任务起个名字」表单严格唯一（不再因同级 key 冲突叠加多行）；
 * 2. 库里失联的 running / waiting 在左右两侧均统一为「已中断」，可被「已中断」筛出；
 * 3. 手动中止（cancelled）与已中断（interrupted）任务支持直接继续执行与补充需求继续；
 * 4. 已完成（success）任务支持基于原任务加需求发起新一轮，并准确提示原对话 / 新开对话归属。
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import type { ExtremeTaskRecord } from "@/api/types/extreme";
import { useExtremeStore } from "@/stores/extreme-store";
import { TaskHistoryPanel } from "../TaskHistoryPanel";
import { cardFromPlan } from "../task-view";

(
  globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }
).IS_REACT_ACT_ENVIRONMENT = true;

const TOOL_STEP_JSON = JSON.stringify([
  { id: "agent-0", kind: "tool", title: "执行 ls", detail: "ok", state: "success", risk: "read" },
]);

function makeRecord(patch: Partial<ExtremeTaskRecord>): ExtremeTaskRecord {
  return {
    id: "t-1",
    kind: "automation",
    server: "prod-a",
    serverId: "srv-a",
    workspaceId: "ws-existing",
    sessionId: "ssh-old",
    status: "success",
    name: "",
    goal: "清理临时目录",
    risk: "write",
    summary: "已完成",
    planJson: TOOL_STEP_JSON,
    createdAt: 1_700_000_000_000,
    ...patch,
  };
}

describe("TaskHistoryPanel 任务历史修复与续跑交互", () => {
  let holder: HTMLDivElement;
  let root: Root;

  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  beforeEach(() => {
    holder = document.createElement("div");
    document.body.appendChild(holder);
    root = createRoot(holder);
    useExtremeStore.setState({
      tasks: {},
      workspaces: [
        {
          id: "ws-existing",
          serverId: "srv-a",
          server: "prod-a",
          host: "10.0.0.1",
          serverKey: '["prod-a","10.0.0.1"]',
          sessionId: "ssh-live",
          folders: [],
          draft: "",
          messages: [],
          updatedAt: 1_700_000_000_000,
        },
      ],
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    act(() => root.unmount());
    holder.remove();
    document.body.innerHTML = "";
    useExtremeStore.setState({ tasks: {}, workspaces: [] });
  });

  describe("历史刷新顺序", () => {
    beforeEach(() => {
      vi.useFakeTimers();
      vi.spyOn(opsApi, "aiAgentOperationList").mockResolvedValue([]);
    });
    afterEach(() => { vi.useRealTimers(); });

    function delayedList() {
      let resolve!: (rows: ExtremeTaskRecord[]) => void;
      let reject!: (cause: Error) => void;
      const promise = new Promise<ExtremeTaskRecord[]>((done, fail) => { resolve = done; reject = fail; });
      return { promise, resolve, reject };
    }

    const renderPanel = (open = true) => act(async () => {
      root.render(<TaskHistoryPanel open={open} onClose={vi.fn()} onOpenWorkspace={vi.fn()} />);
    });
    const tick = () => act(async () => { await vi.advanceTimersByTimeAsync(4000); });
    const rows = () => Array.from(document.querySelectorAll<HTMLButtonElement>('[role="dialog"] ul li button'));
    const retry = () => act(async () => {
      Array.from(document.querySelectorAll("button")).find(button => button.textContent === "重试")!.click();
    });

    it.each(["成功", "失败"])("旧加载迟到%s不覆盖轮询的新状态、筛选与已选详情", async late => {
      const first = delayedList();
      const record = makeRecord({ goal: "合成任务", summary: "已更新", status: "success" });
      const list = vi.spyOn(opsApi, "extremeTaskList")
        .mockReturnValueOnce(first.promise)
        .mockResolvedValueOnce([record])
        .mockResolvedValue([{ ...record, status: "failed", summary: "下一轮结果" }]);
      await renderPanel();
      await tick();
      expect(rows()[0].textContent).toContain("已更新");
      await act(async () => rows()[0].click());
      const success = Array.from(document.querySelectorAll<HTMLButtonElement>("button[aria-pressed]"))
        .find(b => b.textContent === "成功")!;
      await act(async () => success.click());
      await act(async () => {
        if (late === "成功") first.resolve([{ ...record, status: "failed", summary: "过时的失败" }]);
        else first.reject(new Error("过时的错误"));
      });
      expect(document.body.textContent).not.toMatch(/过时的|读取中…/);
      expect(rows()).toHaveLength(1);
      expect(rows()[0].textContent).toContain("已更新");
      expect(success.getAttribute("aria-pressed")).toBe("true");
      expect(document.querySelector('input[placeholder="给这个任务起个名字"]')).toBeTruthy();
      await tick();
      expect(list).toHaveBeenCalledTimes(3);
      expect(rows()).toHaveLength(0);
      expect(document.body.textContent).toContain("当前筛选无匹配任务");
      expect(document.body.textContent).toContain("下一轮结果");
      expect(success.getAttribute("aria-pressed")).toBe("true");
    });

    it("轮询缺少所选服务器时保留范围，重新出现后只显示符合联合筛选的记录", async () => {
      const a = makeRecord({ id: "a", server: "A", goal: "检查甲", summary: "甲的结果" });
      const b = makeRecord({ id: "b", server: "B", serverId: "srv-b", goal: "检查乙", summary: "乙的结果" });
      const list = vi.spyOn(opsApi, "extremeTaskList")
        .mockResolvedValueOnce([a, b])
        .mockResolvedValueOnce([b])
        .mockResolvedValueOnce([])
        .mockResolvedValueOnce([{ ...a, status: "failed" }, b])
        .mockResolvedValueOnce([b, { ...a, summary: "甲的新结果" }])
        .mockResolvedValue([b]);
      const action = vi.fn();
      await act(async () => root.render(
        <TaskHistoryPanel open onClose={action} onOpenWorkspace={action} onOpenTask={action}
          onPreview={action} onResumeTask={action} onFollowUpTask={action} />,
      ));
      const server = () => document.querySelector<HTMLButtonElement>('[data-testid="history-server-filter"]')!;
      const choose = async (name: string) => {
        await act(async () => server().click());
        const options = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]'));
        expect(options.filter(option => option.textContent === name)).toHaveLength(1);
        await act(async () => options.find(option => option.textContent === name)!.click());
      };
      const filter = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>("button[aria-pressed]"))
        .find(button => button.textContent === name)!;
      await choose("A");
      await act(async () => filter("检测").click());
      await act(async () => filter("成功").click());
      expect(rows()).toHaveLength(1);
      await act(async () => rows()[0].click());
      expect(document.body.textContent).toContain("甲的结果");

      // 依次只返回 B、返回空集合、A 回来但状态不匹配。
      for (let i = 0; i < 3; i++) {
        await tick();
        expect(server().textContent).toBe("A");
        expect(rows()).toHaveLength(0);
        expect(document.body.textContent).toContain("当前筛选无匹配任务");
        expect(document.body.textContent).toContain("最多 200 条");
        expect(document.body.textContent).not.toMatch(/还没有任务记录|乙的结果/);
        expect(filter("检测").getAttribute("aria-pressed")).toBe("true");
        expect(filter("成功").getAttribute("aria-pressed")).toBe("true");
        if (i < 2) expect(document.body.textContent).toContain("选一条任务查看详情");
      }
      await tick();
      expect(server().textContent).toBe("A");
      expect(rows()).toHaveLength(1);
      expect(rows()[0].textContent).toContain("甲的新结果");
      expect(document.body.textContent).not.toContain("乙的结果");
      await tick();
      await choose("全部服务器");
      expect(rows()).toHaveLength(1);
      expect(rows()[0].textContent).toContain("乙的结果");
      expect(document.body.textContent).toContain("选一条任务查看详情");
      expect(list).toHaveBeenCalledTimes(6);
      expect(list.mock.calls.every(([options]) => options?.limit === 200)).toBe(true);
      expect(action).not.toHaveBeenCalled();
    });

    it("慢轮询仍能更新，迟到的旧列表不能清掉较新的失败提示", async () => {
      const slow = delayedList();
      const late = delayedList();
      const list = vi.spyOn(opsApi, "extremeTaskList")
        .mockResolvedValueOnce([])
        .mockReturnValueOnce(slow.promise)
        .mockReturnValueOnce(late.promise)
        .mockRejectedValueOnce(new Error("本轮读取失败"))
        .mockResolvedValue([]);
      await renderPanel();
      await tick();
      await tick();
      await act(async () => slow.resolve([makeRecord({ goal: "慢轮询已返回" })]));
      expect(rows()[0].textContent).toContain("慢轮询已返回");
      await tick();
      await act(async () => late.resolve([]));
      expect(document.body.textContent).toContain("本轮读取失败");
      expect(rows()[0].textContent).toContain("慢轮询已返回");
      await tick();
      expect(list).toHaveBeenCalledTimes(5);
      expect(document.querySelector('[role="alert"]')).toBeNull();
      expect(document.body.textContent).toContain("还没有任务记录");
    });

    it("关闭后停止轮询，重开时旧轮的完成不能结束新加载或写入旧列表", async () => {
      const old = delayedList();
      const current = delayedList();
      const list = vi.spyOn(opsApi, "extremeTaskList")
        .mockReturnValueOnce(old.promise).mockReturnValueOnce(current.promise);
      await renderPanel();
      await renderPanel(false);
      await tick();
      expect(list).toHaveBeenCalledTimes(1);
      await renderPanel();
      await act(async () => old.resolve([makeRecord({ goal: "上次打开" })]));
      expect(document.body.textContent).toContain("读取中…");
      expect(rows()).toHaveLength(0);
      await act(async () => current.resolve([]));
      expect(document.body.textContent).not.toContain("读取中…");
      expect(document.body.textContent).toContain("还没有任务记录");
    });

    it("连续手动重试时，旧成功不能结束新加载或覆盖较新的错误", async () => {
      const older = delayedList();
      const newer = delayedList();
      vi.spyOn(opsApi, "extremeTaskList")
        .mockRejectedValueOnce(new Error("读取异常"))
        .mockReturnValueOnce(older.promise)
        .mockReturnValueOnce(newer.promise)
        .mockResolvedValue([makeRecord({ goal: "刷新恢复" })]);
      await renderPanel();
      await retry();
      await retry();
      await act(async () => older.resolve([makeRecord({ goal: "旧的结果" })]));
      expect(document.body.textContent).toContain("读取中…");
      expect(rows()).toHaveLength(0);
      await act(async () => newer.reject(new Error("新请求失败")));
      expect(document.body.textContent).toContain("新请求失败");
      expect(document.body.textContent).not.toContain("读取中…");
      await tick();
      expect(document.querySelector('[role="alert"]')).toBeNull();
      expect(rows()[0].textContent).toContain("刷新恢复");
    });
  });

  it("连续切换 4 条任务不会叠出多个重命名输入框，且孤儿 running/waiting 统一标为「已中断」", async () => {
    const records: ExtremeTaskRecord[] = [
      makeRecord({ id: "t-orphan-run", status: "running", goal: "任务一（失联运行）", summary: "执行中…", createdAt: 400 }),
      makeRecord({ id: "t-orphan-wait", status: "waiting", goal: "任务二（失联等待）", summary: "等待确认", createdAt: 300 }),
      makeRecord({ id: "t-cancelled", status: "cancelled", goal: "任务三（手动中止）", summary: "已停止", createdAt: 200 }),
      makeRecord({ id: "t-done", status: "success", goal: "任务四（已完成）", summary: "已完成", createdAt: 100 }),
    ];
    vi.spyOn(opsApi, "extremeTaskList").mockResolvedValue(records);

    await act(async () => {
      root.render(
        <TaskHistoryPanel
          open
          onClose={() => undefined}
          onOpenWorkspace={() => undefined}
          onResumeTask={() => undefined}
          onFollowUpTask={() => undefined}
        />,
      );
    });

    const dialog = document.querySelector('[role="dialog"]')!;
    const itemButtons = () =>
      Array.from(dialog.querySelectorAll<HTMLButtonElement>("ul li button"));

    expect(itemButtons().length).toBe(4);
    // 左侧失联的 running 与 waiting 均已收敛为「已中断」，不再伪装为「执行中 / 等待用户」
    expect(itemButtons()[0].textContent).toContain("已中断");
    expect(itemButtons()[1].textContent).toContain("已中断");

    // 连续点击 4 条不同任务，右侧始终只能有 1 个重命名输入框
    for (let i = 0; i < 4; i += 1) {
      await act(async () => {
        itemButtons()[i].click();
      });
      const inputs = dialog.querySelectorAll('input[placeholder="给这个任务起个名字"]');
      expect(inputs.length).toBe(1);
    }

    // 「已中断」筛选能精确筛出 2 条失联任务，「执行中」筛选为 0 条
    const filterButtons = Array.from(dialog.querySelectorAll<HTMLButtonElement>("button[aria-pressed]"));
    const interruptedFilter = filterButtons.find((b) => b.textContent === "已中断")!;
    const runningFilter = filterButtons.find((b) => b.textContent === "执行中")!;
    await act(async () => runningFilter.click());
    expect(itemButtons().length).toBe(0);
    await act(async () => interruptedFilter.click());
    expect(itemButtons().length).toBe(2);
  });

  it("手动中止任务支持直接继续或补充需求继续；已完成任务支持加需求且准确提示原对话/新开对话", async () => {
    const records: ExtremeTaskRecord[] = [
      makeRecord({
        id: "t-cancelled",
        status: "cancelled",
        goal: "清理旧备份",
        workspaceId: "ws-existing",
        createdAt: 300,
      }),
      makeRecord({
        id: "t-done-deleted-ws",
        status: "success",
        goal: "排查磁盘占用",
        workspaceId: "ws-deleted",
        server: "prod-a",
        createdAt: 200,
      }),
    ];
    vi.spyOn(opsApi, "extremeTaskList").mockResolvedValue(records);
    const onResume = vi.fn();
    const onFollowUp = vi.fn();

    await act(async () => {
      root.render(
        <TaskHistoryPanel
          open
          onClose={() => undefined}
          onOpenWorkspace={() => undefined}
          onResumeTask={onResume}
          onFollowUpTask={onFollowUp}
        />,
      );
    });

    const dialog = document.querySelector('[role="dialog"]')!;
    const items = () => Array.from(dialog.querySelectorAll<HTMLButtonElement>("ul li button"));

    // 1) 选中手动中止任务（原对话存在）：可点「继续执行」或「补充需求继续」
    await act(async () => items()[0].click());
    expect(dialog.textContent).toContain("将在原对话中继续");
    const resumeBtn = dialog.querySelector<HTMLButtonElement>('[data-testid="task-history-resume-btn"]')!;
    await act(async () => resumeBtn.click());
    expect(onResume).toHaveBeenCalledTimes(1);
    expect(onResume.mock.calls[0][0].id).toBe("t-cancelled");
    expect(onResume.mock.calls[0][1]).toBeUndefined();

    // 展开「补充需求继续」并提交
    const extraToggle = dialog.querySelector<HTMLButtonElement>('[data-testid="task-history-extra-toggle"]')!;
    await act(async () => extraToggle.click());
    const textarea = dialog.querySelector<HTMLTextAreaElement>('[data-testid="task-history-extra-input"]')!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
      setter?.call(textarea, "改为保留最近 3 份备份");
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const submitBtn = dialog.querySelector<HTMLButtonElement>('[data-testid="task-history-extra-submit"]')!;
    await act(async () => submitBtn.click());
    expect(onResume).toHaveBeenCalledTimes(2);
    expect(onResume.mock.calls[1][0].id).toBe("t-cancelled");
    expect(onResume.mock.calls[1][1]).toBe("改为保留最近 3 份备份");

    // 2) 选中已完成任务（原对话已删除）：无检查点恢复按钮，显示「基于此任务加需求」与新开对话提示
    await act(async () => items()[1].click());
    expect(dialog.querySelector('[data-testid="task-history-resume-btn"]')).toBeNull();
    expect(dialog.textContent).toContain("原对话已删除，将在 prod-a 新开对话继续");

    const followToggle = dialog.querySelector<HTMLButtonElement>('[data-testid="task-history-extra-toggle"]')!;
    expect(followToggle.textContent).toContain("基于此任务加需求");
    await act(async () => followToggle.click());
    const followInput = dialog.querySelector<HTMLTextAreaElement>('[data-testid="task-history-extra-input"]')!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
      setter?.call(followInput, "顺便清理 /var/log 下超过 30 天的旧日志");
      followInput.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const followSubmit = dialog.querySelector<HTMLButtonElement>('[data-testid="task-history-extra-submit"]')!;
    await act(async () => followSubmit.click());
    expect(onFollowUp).toHaveBeenCalledTimes(1);
    expect(onFollowUp.mock.calls[0][0].id).toBe("t-done-deleted-ws");
    expect(onFollowUp.mock.calls[0][1]).toBe("顺便清理 /var/log 下超过 30 天的旧日志");
  });

  it("当前进程真正运行中的实时任务在左右两侧均保持「执行中」，不误判为已中断", async () => {
    const liveCard = cardFromPlan({
      id: "t-live-now",
      plan: [{ id: "agent-0", kind: "tool", title: "查看日志", detail: "", state: "running" }],
      server: "prod-a",
      serverId: "srv-a",
      workspaceId: "ws-existing",
      sessionId: "ssh-live",
      goal: "实时查看日志",
      status: "running",
      result: "正在执行…",
      createdAt: 500,
    });
    useExtremeStore.setState({ tasks: { "t-live-now": liveCard } });
    vi.spyOn(opsApi, "extremeTaskList").mockResolvedValue([
      makeRecord({ id: "t-live-now", status: "running", goal: "实时查看日志", createdAt: 500 }),
    ]);

    await act(async () => {
      root.render(
        <TaskHistoryPanel
          open
          onClose={() => undefined}
          onOpenWorkspace={() => undefined}
          onResumeTask={() => undefined}
          onFollowUpTask={() => undefined}
        />,
      );
    });

    const dialog = document.querySelector('[role="dialog"]')!;
    const firstItem = dialog.querySelector<HTMLButtonElement>("ul li button")!;
    expect(firstItem.textContent).toContain("执行中");
    await act(async () => firstItem.click());
    // 右侧不渲染续跑栏，且卡片状态为「执行中」而非「已中断」
    expect(dialog.querySelector('[data-testid="task-history-continue-bar"]')).toBeNull();
    expect(dialog.querySelector("section")?.textContent).toContain("执行中");
  });
});
