import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ContextUsage } from "@/api/types/agent";
import { i18n } from "@/i18n";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { ContextUsageButton } from "../view/ContextUsageButton";
import { ChatStatusMark } from "../view/ChatStatusMark";
import { databaseHistoryPreview, databaseUsage } from "../database-context-usage";

const usage: ContextUsage = {
  budget: 10000, used: 4200, toolCalls: 7, goal: "查看运行日志",
  report: { beforeTokens: 12000, afterTokens: 4200, droppedUnits: 1, folded: 1, slimmed: 0 },
  compaction: { count: 1, trigger: 8500, lastBefore: 12000, lastAfter: 4200 },
  cumulative: { requests: 3, inputTokens: 30000, outputTokens: 1200 },
  breakdown: { history: 3100, system: 600, tools: 500 },
};
const base = { running: true, busy: true, contextMode: "session" as const, onContextModeChange: vi.fn() };
const previousMotion = useExtremeSettingsStore.getState().motion;
const previousLanguage = i18n.language;
let holder: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useExtremeSettingsStore.setState({ motion: "reduced" });
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
});

afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  useExtremeSettingsStore.setState({ motion: previousMotion });
  await i18n.changeLanguage(previousLanguage);
  vi.unstubAllGlobals();
});

const render = (node: ReactNode) => act(async () => root.render(node));
const toggle = () => holder.querySelector<HTMLButtonElement>('button[aria-label="上下文用量"]')!;
const panel = () => document.querySelector<HTMLElement>('[role="menu"][aria-label="本任务上下文与用量"]')!;

it("无用量不虚构百分比，实时上下文取压缩后占用，按键可固定分项，Esc 关闭", async () => {
  await render(<ContextUsageButton {...base} />);
  expect(toggle().textContent).toBe("");
  await act(async () => toggle().click());
  expect(panel().textContent).toContain("正在计算上下文用量");
  expect(panel().querySelector(".context-meter__row")).toBeNull();

  await render(<ContextUsageButton {...base} contextUsage={usage} attachmentNames={["log.txt"]} />);
  expect(toggle().textContent).toBe("42%");
  expect(panel().querySelector(".context-meter__remaining")?.textContent).toContain("5,800");
  const rows = panel().querySelectorAll<HTMLButtonElement>(".context-meter__row");
  expect(rows).toHaveLength(3);
  expect(panel().textContent).toContain("附件 1 个（内容已计入历史）");
  expect(panel().textContent).toContain("本任务累计");
  await act(async () => rows[1].click());
  expect(rows[1].getAttribute("aria-pressed")).toBe("true");
  expect(panel().querySelector(".context-meter__name")?.textContent).toBe("系统提示");
  expect(panel().querySelector(".context-meter__percent")?.textContent).toBe("6%");
  await act(async () => {
    rows[1].focus();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  });
  expect(panel()).toBeNull();
  expect(document.activeElement).toBe(toggle());
  await act(async () => toggle().click());
  expect(panel().querySelector(".context-meter__percent")?.textContent).toBe("42%");
});

it("旧快照显示裁剪前总量，将本轮未发送的差额独立列出，切换上下文沿用原回调", async () => {
  const onChange = vi.fn();
  await render(<ContextUsageButton {...base} contextUsage={{ ...usage, compaction: undefined }}
    onContextModeChange={onChange} />);
  await act(async () => toggle().click());
  expect(toggle().textContent).toBe("120%");
  expect(panel().textContent).toContain("本轮未发送7,800");
  expect(panel().textContent).toContain("超出输入预算2,000");
  const only = Array.from(panel().querySelectorAll("button")).find(button => button.textContent === "仅本条");
  await act(async () => only!.click());
  expect(onChange).toHaveBeenCalledWith("only");
  expect(panel()).toBeNull();
});

it("百万预算下的小请求仍有刻度，数据库历史预览不虚构累计或系统用量", async () => {
  const messages = [
    { id: "user", role: "user" as const, text: "查看缓存" },
    { id: "reply", role: "assistant" as const, text: "已查看。" },
  ];
  expect(databaseHistoryPreview([], 1000000)).toBeUndefined();
  expect(databaseHistoryPreview(messages.slice(0, 1), 1000000)).toBeUndefined();
  const history = databaseHistoryPreview(messages, 1000000)!;
  expect(history.used).toBeGreaterThan(0);
  await render(<ContextUsageButton {...base} contextUsage={history} />);
  expect(toggle().textContent).toBe("<1%");
  expect(toggle().querySelectorAll('line:not([stroke="var(--cm-empty)"])')).toHaveLength(1);
  await act(async () => toggle().click());
  expect(panel().textContent).toContain("历史消息估算");
  expect(panel().textContent).not.toContain("本任务累计");
  expect(panel().querySelectorAll(".context-meter__row")).toHaveLength(2);
  const live = databaseUsage([{ role: "system", content: "说明" }, { role: "user", content: "查看缓存" }], 1000000, 0);
  await render(<ContextUsageButton {...base} contextUsage={live} />);
  expect(panel().textContent).toContain("按最近一次数据库请求的输入估算");
  expect(panel().textContent).not.toContain("上下文裁剪");
  expect(panel().querySelectorAll(".context-meter__row")).toHaveLength(3);
});

it("减少动态效果时加载图标直接更新，重新打开历史记录不播放完成动画", async () => {
  await render(<ChatStatusMark />);
  const mark = holder.querySelector(".status-mark")!;
  expect(mark.getAttribute("data-reduced")).toBe("true");
  expect(mark.getAttribute("aria-hidden")).toBe("true");
  await render(<ChatStatusMark status="failed" />);
  expect(mark.getAttribute("data-status")).toBe("failed");
  await render(<ChatStatusMark key="history" status="done" />);
  expect(holder.querySelector(".status-mark[data-settle]")).toBeNull();
});
