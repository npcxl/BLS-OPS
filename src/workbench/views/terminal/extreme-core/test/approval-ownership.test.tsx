/**
 * 确认条的归属：不能因为任务卡还没恢复 / 已被清掉就从原对话里消失。
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import type { AgentApproval } from "@/api/types/agent";
import type { TaskCardModel } from "../task-view";
import { useApprovalEntries } from "../view/use-approval-entries";

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function approval(overrides: Partial<AgentApproval> = {}): AgentApproval {
  return {
    taskId: "task-1",
    callId: "call-1",
    stepIndex: 0,
    tool: "exec",
    server: "prod",
    risk: "write",
    command: "rm -rf /tmp/x",
    cwd: "/srv",
    ...overrides,
  };
}

/** 只用到归属字段：其余字段与本用例无关。 */
const taskCard = {
  id: "task-1",
  kind: "agent",
  title: "部署",
  workspaceId: "ws-a",
} as unknown as TaskCardModel;

let root: Root | null = null;
let holder: HTMLDivElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  holder?.remove();
  root = null;
  holder = null;
});

async function mount(workspaceId: string, tasks: Record<string, TaskCardModel>) {
  let api: ReturnType<typeof useApprovalEntries> | null = null;
  function Harness({ ws, cards }: { ws: string; cards: Record<string, TaskCardModel> }) {
    api = useApprovalEntries(cards, ws);
    return null;
  }
  holder = document.createElement("div");
  document.body.append(holder);
  root = createRoot(holder);
  const render = async (ws: string, cards: Record<string, TaskCardModel>) => {
    await act(async () => {
      root!.render(<Harness ws={ws} cards={cards} />);
    });
  };
  await render(workspaceId, tasks);
  return {
    api: () => api!,
    render,
  };
}

it("任务卡还没恢复时，审批按自带 workspaceId 显示在原对话", async () => {
  const view = await mount("ws-a", {});
  await act(async () => {
    view.api().setApprovalEntry(approval({ workspaceId: "ws-a" }));
  });
  expect(view.api().currentApprovals).toHaveLength(1);

  // 换到别的对话：同一条审批不能串过去。
  await view.render("ws-b", {});
  expect(view.api().currentApprovals).toHaveLength(0);
  await view.render("ws-a", {});
  expect(view.api().currentApprovals).toHaveLength(1);
});

it("审批没带 workspaceId 时仍按任务卡归属", async () => {
  const view = await mount("ws-a", {});
  await act(async () => {
    view.api().setApprovalEntry(approval());
  });
  expect(view.api().currentApprovals).toHaveLength(0);

  await view.render("ws-a", { "task-1": taskCard });
  expect(view.api().currentApprovals).toHaveLength(1);

  await view.render("ws-b", { "task-1": taskCard });
  expect(view.api().currentApprovals).toHaveLength(0);
});
