import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import type { AgentSnapshot } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import type { ExtremeAttachment } from "@/stores/extreme-store";
import { remoteAttachment } from "../extreme-core/attachments";
import * as staging from "../extreme-core/attachments/staging";
import { ExtremeCoreView } from "../extreme-core/ExtremeCoreView";

const win = vi.hoisted(() => ({
  close: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  scaleFactor: vi.fn(async () => 1),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => null),
  Channel: class {},
}));

const channels = vi.hoisted(() => {
  const handlers = new Map<string, ((event: { payload: unknown }) => void)[]>();
  return {
    add(name: string, handler: (event: { payload: unknown }) => void) {
      const list = handlers.get(name) ?? [];
      list.push(handler);
      handlers.set(name, list);
    },
    emit(name: string, payload: unknown) {
      for (const handler of handlers.get(name) ?? []) handler({ payload });
    },
    clear() {
      handlers.clear();
    },
  };
});
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: (event: unknown) => void) => {
    channels.add(name, handler as never);
    return () => undefined;
  },
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("@/components/backgrounds/galaxy", () => ({ default: () => null }));
vi.mock("@/components/backgrounds/aero-shards", () => ({ default: () => null }));
vi.mock("@/hooks/use-theme", () => ({
  getThemeMode: () => "dark",
  setThemeMode: () => undefined,
  useThemeMode: () => ["dark", () => undefined],
  useIsDarkTheme: () => true,
}));
vi.mock("../extreme-core/preflight", () => ({
  runPreflight: () => Promise.reject(new Error("Preflight unavailable in test")),
}));

function snapshot(overrides: Partial<AgentSnapshot> = {}): AgentSnapshot {
  return {
    taskId: "task-att",
    status: "success",
    model: "test-model",
    content: "",
    error: null,
    cwd: "/root",
    server: "server",
    sessionId: "extreme-att",
    steps: [],
    updatedAt: Date.now(),
    ...overrides,
  };
}

async function submit(holder: HTMLElement, text: string) {
  const textarea = holder.querySelector("textarea")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(textarea, text);
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => {
    textarea.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    textarea.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", bubbles: true }));
  });
}

/** 等一次轮询 + 渲染落地。 */
async function flush(times = 3) {
  for (let index = 0; index < times; index += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 30));
    });
  }
}

/** 输入区（Prompt Bar 那一块）里的文本：附件条与"正在讨论"都渲染在这里。 */
function composerText(holder: HTMLElement): string {
  return holder.querySelector("[data-extreme-composer]")?.textContent ?? "";
}

const SESSION = "extreme-att";
const PATH = "/etc/nginx/nginx.conf";

it.each(["success", "cancel", "retry", "remove"] as const)("附件待发送可以完成、撤回或恢复：%s", async (scenario) => {
  const attachment: ExtremeAttachment = {
    id: "pending-dist",
    name: "dist.zip",
    size: 3,
    state: "ready",
    data: "YWJj",
    binary: true,
    uploadState: "uploading",
    remoteProgress: 67,
  };
  let complete!: (result: ExtremeAttachment) => void;
  const upload = vi.spyOn(staging, "stageWorkspaceAttachment").mockReturnValue(
    new Promise((resolve) => { complete = resolve; }),
  );
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  const snap = vi.spyOn(opsApi, "aiAgentSnapshot").mockImplementation(async (taskId) =>
    snapshot({ taskId, updatedAt: Date.now() + 1000 }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.getState().enter(`srv-att-pending-${scenario}`, "测试", `${SESSION}-${scenario}`, "root@test:22");
  useExtremeStore.getState().ensureWorkspace();
  useExtremeStore.getState().setAttachments(() => [attachment]);
  const text = "帮我分析这个压缩包";
  try {
    await act(async () => root.render(<ExtremeCoreView />));
    await act(async () => useExtremeStore.getState().openPane("attachments"));
    await act(async () => holder.querySelector<HTMLInputElement>('input[aria-label="选择 dist.zip"]')!.click());
    await submit(holder, text);
    const progress = () => holder.querySelector<HTMLProgressElement>("[data-extreme-composer] progress");
    expect(progress()?.value).toBe(67);
    expect(composerText(holder)).toContain("上传完成后将自动发送消息并开始任务");
    await submit(holder, text);
    expect(upload).toHaveBeenCalledTimes(1);
    expect(run).not.toHaveBeenCalled();
    await act(async () => {
      useExtremeStore.getState().setAttachments(() => [{ ...attachment, remoteProgress: 100 }]);
    });
    expect(composerText(holder)).toContain("正在完成上传");
    expect(run).not.toHaveBeenCalled();
    const click = async (label: string) => {
      const buttons = holder.querySelectorAll<HTMLButtonElement>("[data-extreme-composer] button");
      const button = [...buttons].find((item) => item.textContent === label);
      expect(button).toBeDefined();
      await act(async () => button!.click());
    };
    const uploaded: ExtremeAttachment = { ...attachment, uploadState: "uploaded", remotePath: "/tmp/dist.zip" };
    if (scenario === "cancel") {
      await click("取消发送");
      expect(composerText(holder)).toContain("已取消发送");
      expect(progress()).toBeNull();
      expect(holder.querySelector("textarea")?.value).toBe(text);
      await act(async () => complete(uploaded));
      expect(run).not.toHaveBeenCalled();
      return;
    }
    const succeeds = scenario === "success";
    await act(async () => complete(succeeds
      ? uploaded
      : { ...attachment, uploadState: "local", remoteError: "connection lost" }));
    await flush();
    expect(progress()).toBeNull();
    expect(run).toHaveBeenCalledTimes(succeeds ? 1 : 0);
    if (!succeeds) {
      expect(composerText(holder)).toContain("附件「dist.zip」上传失败，消息未发送");
      expect(holder.querySelector("textarea")?.value).toBe(text);
      if (scenario === "retry") {
        upload.mockResolvedValueOnce(uploaded);
        await click("重试发送");
        expect(upload).toHaveBeenCalledTimes(2);
      } else {
        await click("移除此附件");
        expect(composerText(holder)).not.toContain("dist.zip");
        expect(holder.querySelector("textarea")?.value).toBe(text);
        expect(run).not.toHaveBeenCalled();
        await submit(holder, text);
        expect(upload).toHaveBeenCalledTimes(1);
      }
      await flush();
      expect(run).toHaveBeenCalledTimes(1);
    }
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    upload.mockRestore();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});

it("远程附件：选中 → 发送后气泡留文件、请求带路径；同一个文件可以再次选中再发", async () => {
  const run = vi.spyOn(opsApi, "aiAgentRun").mockResolvedValue(snapshot());
  // 立刻给一个"这一轮之后"的终态快照，免得每次发送都把界面挂在执行中。
  const snap = vi
    .spyOn(opsApi, "aiAgentSnapshot")
    // taskId 要回显：视图按它把终态写回**这一轮**的任务卡。
    .mockImplementation(async (taskId: string) => ({
      ...snapshot({ taskId }),
      updatedAt: Date.now() + 1000,
    }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  channels.clear();
  useExtremeStore.getState().enter("srv-att", "生产", SESSION, "root@10.0.0.30:22");
  useExtremeStore.getState().ensureWorkspace();
  // 会话里已经挂着这个远程文件（右键「添加到对话」的结果，正文已读到）。
  useExtremeStore.getState().setAttachments(() => [
    {
      ...remoteAttachment({ name: "nginx.conf", path: PATH, size: 1200, kind: "file" }, SESSION),
      state: "ready",
      text: "server { listen 80; }",
    },
  ]);
  const select = () =>
    holder.querySelector<HTMLInputElement>('input[aria-label="选择 nginx.conf"]')!;
  try {
    await act(async () => root.render(<ExtremeCoreView />));

    /*
     * 打开右栏 › 附件：与输入区 ＋ 走同一个入口（`openPane` 会把标签加进
     * "已打开列表"并展开右栏），不依赖标签栏当前开着哪些标签。
     */
    await act(async () => useExtremeStore.getState().openPane("attachments"));
    await act(async () => select().click());

    // 输入框立刻显示这个附件，右栏同步勾上。
    expect(select().checked).toBe(true);
    expect(composerText(holder)).toContain("nginx.conf");

    // 发送：请求带上同一条远程路径。
    await submit(holder, "看一下这个配置");
    await flush();
    expect(run).toHaveBeenCalledTimes(1);
    const first = run.mock.calls[0][0].messages.flatMap(item => [item.content, item.context]).join("\n");
    expect(first).toContain(PATH);

    // 气泡上仍是这个文件；勾选已经消费掉（输入框不再挂着它）。
    const bubble = holder.querySelector('[data-role="user"]')!;
    expect(bubble.textContent).toContain("nginx.conf");
    expect(select().checked).toBe(false);
    expect(composerText(holder)).not.toContain("nginx.conf");

    // **发过的文件允许再次选中**：同一份不复制，直接再发一次。
    const before = useExtremeStore.getState().attachments.length;
    await act(async () => select().click());
    expect(select().checked).toBe(true);
    expect(composerText(holder)).toContain("nginx.conf");
    expect(useExtremeStore.getState().attachments.length).toBe(before);

    await submit(holder, "再看一遍");
    await flush();
    expect(run).toHaveBeenCalledTimes(2);
    const second = run.mock.calls[1][0].messages.flatMap(item => [item.content, item.context]).join("\n");
    expect(second).toContain(PATH);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.getState().exit();
    run.mockRestore();
    snap.mockRestore();
    vi.unstubAllGlobals();
    channels.clear();
    await i18n.changeLanguage(language);
  }
});
