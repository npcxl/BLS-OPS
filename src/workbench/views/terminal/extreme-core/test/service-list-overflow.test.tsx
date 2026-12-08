import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { ServiceListItem, ServiceListPayload } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import { ServiceListCard } from "../ServiceListCard";
import { useServiceListPanel } from "../service-list-panel-store";

vi.mock("@/api/ops-api", () => ({ opsApi: {} }));

afterEach(() => vi.unstubAllGlobals());

it("限制对话列表长度，支持展开、筛选和打开右侧完整列表", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const items = Array.from({ length: 39 }, (_, index): ServiceListItem => ({
    serviceId: `service-${index}`,
    workspaceId: "overflow-test",
    serverId: "server-a",
    serverName: "server-a",
    sessionId: "session-a",
    kind: "docker",
    name: `service-${index}`,
    status: "running",
    statusText: "running",
    summary: "test",
    target: { kind: "docker", containerId: `id-${index}`, containerName: `service-${index}` },
    actions: [{ action: "detail", risk: "read", enabled: true }],
    verifiedAt: 1,
    fromHistory: false,
  }));
  const list: ServiceListPayload = {
    type: "service-list.v1", listId: "list-39", taskId: "task-a", title: "Services",
    workspaceId: "overflow-test", serverId: "server-a", serverName: "server-a",
    sessionId: "session-a", verifiedAt: 1, items,
  };
  useExtremeStore.setState({ workspaceId: "overflow-test", paneView: "hidden" });
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    await act(async () => root.render(<ServiceListCard list={list} sessionId="session-a" />));
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(6);
    const toggle = holder.querySelector<HTMLButtonElement>('[data-testid="service-list-toggle"]')!;
    await act(async () => toggle.click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(39);
    await act(async () => toggle.click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(6);
    const search = holder.querySelector<HTMLInputElement>('input[type="text"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search, "service-38");
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(1);
    expect(holder.textContent).toContain("service-38");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search, "");
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="service-list-open-panel"]')!.click());
    expect(useServiceListPanel.getState().selections["overflow-test"]).toEqual({ listId: "list-39", mode: "list" });
    expect(useExtremeStore.getState().paneTab).toBe("services");
    await act(async () => root.render(<ServiceListCard panel list={list} sessionId="session-a" />));
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(39);
    expect(holder.querySelector('[data-testid="service-list-open-panel"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
  }
});
