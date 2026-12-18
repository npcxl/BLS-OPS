import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { AutomationEditor } from "../automation/AutomationPage";
import { emptySpec } from "../automation/request";
import type { AutomationController } from "../automation/use-automations";
import { AutomationTimePicker, useLocalMinute } from "../automation/AutomationTimePicker";

let root: Root;
const change = vi.fn();
function TestPicker({ value }: { value: number }) {
  return <AutomationTimePicker now={useLocalMinute()} value={value} onChange={change} />;
}
function open(value = 0) {
  act(() => root.render(<TestPicker value={value} />));
  act(() => document.querySelector<HTMLButtonElement>('button[aria-haspopup="dialog"]')!.click());
}
function button(label: string) {
  const match = Array.from(document.querySelectorAll("button")).find(
    (node) => node.textContent === label || node.getAttribute("aria-label") === label,
  );
  if (!match) throw Error("No button " + label);
  return match;
}
function pick(column: string, index: number) {
  const list = document.querySelector('[role="listbox"][aria-label="' + column + '"]')!;
  act(() => (list.children[index] as HTMLElement).click());
}

describe("自动化任务本地时间", () => {
  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 18, 16, 28));
    await i18n.changeLanguage("zh-CN");
    root = createRoot(document.body.appendChild(document.createElement("div")));
    change.mockClear();
  });
  afterEach(() => {
    act(() => root.unmount());
    document.body.replaceChildren();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("使用本机日期和 24 小时制，跨年后按选中的分钟保存", () => {
    open();
    expect(document.body.textContent).toContain("以本地电脑时间为准");
    expect(button("17").disabled).toBe(true);
    expect(button("上个月").disabled).toBe(true);
    act(() => button("下个月").click());
    act(() => button("1").click());
    pick("小时", 0);
    pick("分钟", 7);
    expect(change).not.toHaveBeenCalled();
    act(() => button("确定").click());
    expect(change).toHaveBeenCalledWith(new Date(2027, 0, 1, 0, 7).getTime());
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it("编辑保留原时间，取消和 Esc 放弃临时选择，清空可存无时间草稿", () => {
    const time = new Date(2026, 11, 19, 8, 30, 20).getTime();
    open(time);
    expect(button("19").getAttribute("aria-pressed")).toBe("true");
    act(() => button("确定").click());
    expect(change).not.toHaveBeenCalled();
    open(time);
    act(() => button("今天").click());
    act(() => button("取消").click());
    open(time);
    act(() => button("1 小时后").click());
    act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })); });
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(change).not.toHaveBeenCalled();
    open(time);
    act(() => button("清空").click());
    expect(change).toHaveBeenCalledWith(0);
  });

  it("同日过去的时间不可选，打开期间跨分钟也会更新", () => {
    open();
    pick("分钟", 26);
    expect(button("确定").disabled).toBe(true);
    pick("分钟", 29);
    expect(button("确定").disabled).toBe(false);
    act(() => { vi.advanceTimersByTime(60_000); });
    expect(button("确定").disabled).toBe(true);
    expect(document.body.textContent).toContain("请选择将来的执行时间");
  });

  it("快捷时间跨午夜自动更新日期，英文界面同步提示", async () => {
    vi.setSystemTime(new Date(2026, 11, 31, 23, 40));
    await i18n.changeLanguage("en");
    open();
    expect(document.body.textContent).toContain("Uses local time on this computer");
    act(() => button("In 30 min").click());
    expect(button("1").getAttribute("aria-pressed")).toBe("true");
    act(() => button("Apply").click());
    expect(change).toHaveBeenCalledWith(new Date(2027, 0, 1, 0, 10).getTime());
  });

  it("修改发布执行时间后撤销原确认，草稿保存精确的本机时间", async () => {
    const save = vi.fn().mockResolvedValue(undefined);
    const controller = { save, edit: vi.fn() } as unknown as AutomationController;
    const spec = emptySpec("", "", "zh-CN");
    spec.kind = "deploy";
    const initial = { spec, dueAt: new Date(2026, 11, 19, 8, 30).getTime() };
    act(() => root.render(<AutomationEditor initial={initial} controller={controller} />));
    const confirm = document.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    act(() => confirm.click());
    expect(confirm.checked).toBe(true);
    act(() => document.querySelector<HTMLButtonElement>('button[aria-haspopup="dialog"]')!.click());
    pick("分钟", 42);
    act(() => button("确定").click());
    expect(confirm.checked).toBe(false);
    expect(save).not.toHaveBeenCalled();
    await act(async () => button("保存草稿").click());
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ dueAt: new Date(2026, 11, 19, 8, 42).getTime() }), false);
  });
});
