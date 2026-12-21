import { act } from "react";
import "@/i18n";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { ServiceListItem, ServiceListPayload } from "@/api/types/agent";
import { useExtremeStore } from "@/stores/extreme-store";
import { ServiceListCard } from "../ServiceListCard";
import { useServiceListPanel } from "../service-list-panel-store";

vi.mock("@/api/ops-api", () => ({ opsApi: {} }));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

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
    // 快速反向点击复用动画，收起过程中额外行不可操作，完成后应卸载。
    let finish!: () => void;
    const reverse = vi.fn();
    const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(720);
    const animate = vi.spyOn(HTMLElement.prototype, "animate").mockImplementation(() => ({
      cancel: vi.fn(), reverse, playState: "running",
      finished: new Promise<void>((resolve) => { finish = resolve; }),
    } as unknown as Animation));
    const first = holder.querySelector('[role="listitem"]');
    await act(async () => toggle.click());
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(39);
    expect(holder.querySelector('[role="listitem"]')).toBe(first);
    await act(async () => toggle.click());
    expect(reverse).toHaveBeenCalledOnce();
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(holder.querySelector("[inert]")).not.toBeNull();
    await act(async () => finish());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(6);
    expect(animate).toHaveBeenCalledOnce();
    animate.mockRestore();
    width.mockRestore();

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
    expect(useServiceListPanel.getState().selections["overflow-test"]).toMatchObject({ listId: "list-39", mode: "list", view: { searchQuery: "", statusFilter: "all", scrollTop: 0 } });
    expect(useExtremeStore.getState().paneTab).toBe("services");
    await act(async () => root.render(<ServiceListCard panel list={list} sessionId="session-a" />));
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(39);
    expect(holder.querySelector('[data-testid="service-list-open-panel"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
  }
});

it("右侧查看继承卡片搜索，返回列表还原筛选、阅读位置和键盘焦点", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const workspaceId = "panel-roundtrip";
  const items = Array.from({ length: 32 }, (_, i): ServiceListItem => ({
    serviceId: "row-" + i, workspaceId, serverId: "a", serverName: "demo", sessionId: "sess",
    kind: "systemd", name: (i < 30 ? "worker-" : "api-") + i, status: i ? "running" : "failed",
    statusText: "", summary: "", target: { kind: "systemd", unit: "demo-" + i + ".service" },
    actions: [{ action: "detail", risk: "read", enabled: true }], verifiedAt: 1, fromHistory: false,
  }));
  const list: ServiceListPayload = {
    type: "service-list.v1", listId: "list", taskId: "task", title: "Services",
    workspaceId, serverId: "a", serverName: "demo", sessionId: "sess", verifiedAt: 1, items,
  };
  const previous = useExtremeStore.getState();
  const panels = useServiceListPanel.getState();
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  useExtremeStore.setState({ workspaceId, paneView: "hidden" });
  const query = () => holder.querySelector<HTMLInputElement>('input[type="text"]')!;
  const scroller = () => holder.querySelector<HTMLElement>("[data-service-list-scroll]")!;
  const row = () => holder.querySelector<HTMLButtonElement>('[data-testid="service-detail-btn-row-23"]')!;
  const renderPanel = () => act(async () => root.render(<ServiceListCard key="pane" panel list={list}
    onOpenDetail={item => previous.openServiceDetail(workspaceId, item)} />));
  try {
    await act(async () => root.render(<ServiceListCard list={list} />));
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(query(), "worker");
      query().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="service-list-open-panel"]')!.click());
    await renderPanel();
    expect(query().value).toBe("worker");
    await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="service-filter-running"]')!.click());
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(29);
    scroller().scrollTop = 820;
    row().focus();
    await act(async () => row().click());
    expect(useServiceListPanel.getState().selections[workspaceId].mode).toBe("detail");
    await act(async () => root.render(<div>details</div>));
    panels.showList(workspaceId, list.listId);
    await renderPanel();
    expect(query().value).toBe("worker");
    expect(holder.querySelectorAll('[role="listitem"]')).toHaveLength(29);
    expect(scroller().scrollTop).toBe(820);
    expect(document.activeElement).toBe(row());
    expect(useExtremeStore.getState().serviceDetailTargetByWorkspace[workspaceId]?.nonce).toBe(1);
    await act(async () => panels.showList(workspaceId, "other"));
    await act(async () => root.render(<ServiceListCard key="other" panel list={{ ...list, listId: "other" }} />));
    expect(query().value).toBe("");
    expect(scroller().scrollTop).toBe(0);

    // A detail opened directly from another inline card must return to that card's list.
    await act(async () => root.render(<ServiceListCard key="inline" list={list}
      onOpenDetail={item => previous.openServiceDetail(workspaceId, item)} />));
    await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="service-filter-issue"]')!.click());
    await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="service-detail-btn-row-0"]')!.click());
    expect(useServiceListPanel.getState().selections[workspaceId]).toMatchObject({
      listId: "list", mode: "detail", view: { statusFilter: "issue", scrollTop: 0 },
    });
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    useExtremeStore.setState(previous, true);
    useServiceListPanel.setState(panels, true);
  }
});
