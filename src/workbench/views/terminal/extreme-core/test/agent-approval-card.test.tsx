import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import type { AgentApproval } from "@/api/types/agent";
import { explainApproval } from "../view/helpers";
import { AgentApprovalCard } from "../AgentApprovalCard";
import { workModeCopy } from "../command-presentation";

it("旧审批只改自称，保留命令、路径和第三方名称", () => {
  expect(workModeCopy("平台自动备份在目录上做 `cmp` 时失败")).toBe("在 Work 模式下，自动备份在目录上做 `cmp` 时失败");
  const raw = "云平台已连接，`平台自动备份` /tmp/平台备份\n```sh\necho 平台自动备份\n```";
  expect(workModeCopy(raw)).toBe(raw);
});

/**
 * P1 回归：确认卡必须显示**以后端 deadline 为准**的倒计时。
 *
 * 重进恢复的确认卡可能只剩几秒 —— 本地起算 5 分钟会骗用户；
 * 旧快照没有 deadline 时按收到时刻兜底，绝不显示 NaN。
 */
function approval(overrides: Partial<AgentApproval> = {}): AgentApproval {
  return {
    taskId: "task-1",
    callId: "call-0-0",
    stepIndex: 0,
    tool: "run_shell",
    server: "prod",
    risk: "write",
    command: "systemctl restart nginx",
    cwd: "/root",
    ...overrides,
  };
}

async function renderCard(node: React.ReactElement) {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await act(async () => root.render(node));
  return {
    holder,
    cleanup: async () => {
      await act(async () => root.unmount());
      holder.remove();
      vi.unstubAllGlobals();
    },
  };
}

it("方向键只改变卡内焦点，Esc 回到输入框，危险操作保留完整命令", async () => {
  const decide = vi.fn();
  const command = "echo first\necho second";
  const { holder, cleanup } = await renderCard(
    <>
      <AgentApprovalCard approval={approval({ command, risk: "danger" })} phase="pending" onDecide={decide} />
      <div data-extreme-composer><textarea defaultValue="draft" /></div>
    </>,
  );
  try {
    const card = holder.querySelector<HTMLElement>("[data-approval-key]")!;
    const [reject, allow] = card.querySelectorAll("[data-approval-actions] button");
    const input = holder.querySelector("textarea")!;
    const key = (value: string) => document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: value, bubbles: true, cancelable: true }),
    );
    expect(card.querySelector("pre")?.textContent).toBe(command);
    expect(card.querySelector("[data-approval-command]")).toBeNull();
    input.focus();
    key("ArrowRight");
    expect(document.activeElement).toBe(input);
    card.focus();
    key("ArrowRight");
    expect(document.activeElement).toBe(allow);
    key("ArrowLeft");
    expect(document.activeElement).toBe(reject);
    key("Escape");
    await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(input.value.length);
    expect(decide).not.toHaveBeenCalled();
  } finally {
    await cleanup();
  }
});

it("shows the backend deadline as a countdown, not a fresh 5 minutes", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard
      approval={approval({ deadline: Date.now() + 90_000 })}
      phase="pending"
      onDecide={() => undefined}
    />,
  );
  try {
    const text = holder.querySelector("[data-testid='agent-approval']")?.textContent ?? "";
    // 90s → 1:30（渲染耗时允许掉到 1:29）。
    expect(text).toMatch(/剩余 1:(29|30)/);
    expect(text).not.toContain("5:00");
    expect(text).not.toContain("NaN");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("falls back to ~5 minutes when an old snapshot has no deadline", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard approval={approval()} phase="pending" onDecide={() => undefined} />,
  );
  try {
    const text = holder.querySelector("[data-testid='agent-approval']")?.textContent ?? "";
    expect(text).toMatch(/剩余 (4:5\d|5:00)/);
    expect(text).not.toContain("NaN");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("turns the countdown red in the last minute", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard
      approval={approval({ deadline: Date.now() + 30_000 })}
      phase="pending"
      onDecide={() => undefined}
    />,
  );
  try {
    const countdown = [...holder.querySelectorAll("span")].find((span) =>
      /剩余 0:(29|30)/.test(span.textContent ?? ""),
    );
    expect(countdown?.className).toContain("text-danger");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("hides the countdown once the user has decided", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard
      approval={approval({ deadline: Date.now() + 90_000 })}
      phase="allowed"
      onDecide={() => undefined}
    />,
  );
  try {
    const text = holder.querySelector("[data-testid='agent-approval']")?.textContent ?? "";
    expect(text).not.toContain("剩余");
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("keeps the impact and decisions visible while folding the command and backup", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const onDecide = vi.fn();
  const onOpenChanges = vi.fn();
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard
      approval={approval({
        risk: "write",
        summary: "更新站点配置",
        impact: "将覆盖站点配置",
        backupPath: "/srv/app/site.conf.bak",
        changeId: "change-1",
      })}
      goal="发布静态站点"
      phase="pending"
      onDecide={onDecide}
      onOpenChanges={onOpenChanges}
    />,
  );
  const button = (label: string) =>
    [...holder.querySelectorAll("button")].find((item) => item.textContent?.trim() === label);
  try {
    expect(holder.textContent).toContain("将覆盖站点配置");
    expect(holder.textContent).not.toContain("发布静态站点");
    expect(holder.textContent).not.toContain("/srv/app/site.conf.bak");
    expect(holder.querySelector("[data-approval-command]")?.textContent).toBe("systemctl restart nginx");
    expect(holder.querySelector("pre")).toBeNull();
    const details = button("查看命令与影响");
    expect(details).toBeDefined();
    await act(async () => details?.click());
    expect(holder.querySelector("pre")?.textContent).toContain("systemctl restart nginx");
    expect(holder.textContent).toContain("/srv/app/site.conf.bak");
    await act(async () => button("查看变更")?.click());
    expect(onOpenChanges).toHaveBeenCalledOnce();
    await act(async () => button("允许本次")?.click());
    expect(onDecide).toHaveBeenCalledExactlyOnceWith(true);
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});

it("审批、展开详情与追问均按 AI 的操作目的说明，保留写入审批和备份提醒", async () => {
  const language = i18n.language;
  await i18n.changeLanguage("zh-CN");
  const command = "certbot renew --dry-run --cert-name example.org 2>&1 | tail -30";
  const purpose = "演练证书续期，验证 ACME 验证链路";
  const item = approval({
    command,
    summary: "无法判断这条命令会做什么：" + command,
    impact: "这一步要做：" + purpose + "；影响无法判断：命令里有解析不了的部分，执行前请核对下面的原文；未能确定目标文件，本次未创建备份；需要二次确认：命令里有无法解析的部分，执行前请核对原文",
  });
  const onDecide = vi.fn();
  const { holder, cleanup } = await renderCard(
    <AgentApprovalCard approval={item} phase="pending" onDecide={onDecide} />,
  );
  const button = (name: string) => [...holder.querySelectorAll("button")].find((node) => node.textContent === name)!;
  try {
    expect(holder.querySelector("[title]")?.getAttribute("title")).toBe(purpose);
    expect(holder.querySelector("[data-approval-command]")?.textContent).toBe(command);
    const explanation = explainApproval(item, (key, options) => i18n.t(key, options));
    for (const text of [holder.textContent, explanation]) {
      expect(text).toContain(purpose);
      expect(text).toContain("按写入操作审批");
      expect(text).toContain("本次未创建备份");
      expect(text).not.toMatch(/无法判断|解析不了|无法解析/);
    }
    await act(async () => button("查看命令与影响").click());
    expect(holder.querySelector("pre")?.textContent).toBe(command);
    expect(holder.textContent).not.toContain("无法判断");
    expect(button("拒绝执行")).toBeDefined();
    for (const action of [button("拒绝执行"), button("允许本次")]) {
      expect(action.classList.contains("transition-none")).toBe(true);
      expect(action.className).not.toContain("scale-");
    }
    expect(onDecide).not.toHaveBeenCalled();
    await act(async () => button("允许本次").click());
    expect(onDecide).toHaveBeenCalledExactlyOnceWith(true);
  } finally {
    await cleanup();
    await i18n.changeLanguage(language);
  }
});
