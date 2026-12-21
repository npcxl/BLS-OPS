import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { MessageList } from "../MessageList";
import { stoppedReplyPatch } from "../reply-authority";

let holder: HTMLDivElement;
let root: Root;
const empty: ExtremeMessage = { role: "assistant", id: "a", text: "", model: "demo", createdAt: 1 };

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
});

afterEach(() => {
  act(() => root.unmount());
  holder.remove();
  vi.unstubAllGlobals();
});

async function show(reply: ExtremeMessage, onRetryMessage?: (message: ExtremeMessage) => void) {
  await act(async () => root.render(<MessageList asking={false} messages={[reply]} onRetryMessage={onRetryMessage} />));
}

it("停止事件与空快照先后到达时只保留一条状态，隐藏空回复的操作栏", async () => {
  const stopped = { ...empty, ...stoppedReplyPatch(empty) };
  const repeated = { ...stopped, ...stoppedReplyPatch(stopped, "已停止。") };
  expect(repeated).toEqual(stopped);
  expect(repeated.text).toBe("");
  await show(repeated);
  expect(holder.textContent).toBe("已停止");
  expect(holder.querySelector(".extreme-core-message-meta, .extreme-core-message-notice, button")).toBeNull();
});

it("兼容旧版正文和提示重复的已停止记录", async () => {
  await show({
    ...empty, text: "已停止。", local: true, interrupted: "cancelled",
    interruptReason: "已停止：上面是停止前已经生成的内容。",
    parts: [{ kind: "text", id: "p", text: "已停止。" }],
  });
  expect(holder.textContent).toBe("已停止");
  expect(holder.querySelector('[role="status"]')?.className).not.toContain("warning");
});

it("停止时保留已经生成的正文和命令，仍可复制引用", async () => {
  const partial: ExtremeMessage = {
    ...empty, text: "磁盘空间充足",
    parts: [
      { id: "p", kind: "text", text: "磁盘空间充足" },
      { id: "s", kind: "step", taskId: "t", stepIndex: 0, label: "查看磁盘" },
    ],
  };
  const stopped = { ...partial, ...stoppedReplyPatch(partial) };
  expect(stopped.parts).toEqual(partial.parts);
  await show(stopped);
  expect(holder.textContent).toContain("磁盘空间充足");
  expect(holder.textContent?.match(/已停止/g)).toHaveLength(1);
  expect(holder.querySelector('[aria-label="复制"]')).toBeTruthy();
  expect(holder.querySelector('[aria-label="引用"]')).toBeTruthy();
});

it("正常服务状态保留原文，中断显示单一重试入口并回传原消息", async () => {
  await show({ ...empty, text: "已停止。" });
  expect(holder.querySelector('[data-interrupted]')).toBeNull();
  expect(holder.textContent).toContain("已停止。");
  const retry = vi.fn();
  const failed: ExtremeMessage = { ...empty, text: "已读取部分内容", interrupted: "failed", interruptReason: "连接中断" };
  await show(failed, retry);
  expect(holder.textContent).toContain("回复中断");
  expect(holder.textContent).not.toContain("连接中断");
  const buttons = holder.querySelectorAll<HTMLButtonElement>('[data-interrupted="failed"] button');
  expect(buttons).toHaveLength(1);
  expect(buttons[0].textContent).toBe("重试");
  await act(async () => buttons[0].click());
  expect(retry).toHaveBeenCalledWith(failed);
});
