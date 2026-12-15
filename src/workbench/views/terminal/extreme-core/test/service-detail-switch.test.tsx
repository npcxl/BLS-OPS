import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import type { ServiceDetailPayload, ServiceListItem } from "@/api/types/agent";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { ServiceListCard } from "../ServiceListCard";
import { ServiceDetailPane } from "../ServiceDetailPane";

vi.mock("@/api/ops-api", () => ({
  opsApi: { extremeServiceDetail: vi.fn() },
  toErrorMessage: (err: Error) => err.message,
}));

const read = vi.mocked(opsApi.extremeServiceDetail);
let holder: HTMLElement;
let root: Root;

function item(name: string, host = "one"): ServiceListItem {
  return {
    serviceId: name, name, workspaceId: "ws", serverId: host, serverName: host, sessionId: host,
    kind: "unknown", status: "running", statusText: "running", summary: `summary-${name}-${host}`,
    actions: [], verifiedAt: 1, ports: ["8000"], target: { kind: "unknown", identifier: name },
  };
}

function payload(svc: ServiceListItem, value: string): ServiceDetailPayload {
  return {
    ...svc, type: "service-detail.v1", fetchedAt: 2,
    sections: [{ kind: "overview", title: "概览", fields: [{ label: "说明", value }] }],
  };
}

function pending() {
  let resolve!: (result: ServiceDetailPayload) => void;
  let reject!: (err: Error) => void;
  const response = new Promise<ServiceDetailPayload>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  read.mockReturnValueOnce(response);
  return { resolve, reject };
}

async function select(service: ServiceListItem, nonce = 1) {
  await act(async () => root.render(
    <ServiceDetailPane target={{ service, nonce }} fallbackSessionId={service.sessionId} onOpenRemotePath={vi.fn()} />,
  ));
}

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  vi.useFakeTimers();
  read.mockReset();
  useExtremeStore.setState({ workspaceId: "ws", connections: {} });
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
});

afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("切换服务时立即复用概览节点，快速返回不显示骨架或旋转图标", async () => {
  const a = item("alpha");
  const b = item("beta");
  read.mockResolvedValueOnce(payload(a, "alpha-detail"));
  await select(a);
  const overview = holder.querySelector('[data-testid="service-detail-section-overview"]')!;
  expect(overview.textContent).toContain("alpha-detail");
  const request = pending();
  await select(b);
  expect(overview.isConnected).toBe(true);
  expect(overview.textContent).toContain(b.summary);
  expect(holder.textContent).not.toContain("alpha");
  expect(holder.querySelector(".animate-pulse, .animate-spin")).toBeNull();
  await act(async () => request.resolve(payload(b, "beta-detail")));
  await act(async () => vi.advanceTimersByTime(250));
  expect(overview.textContent).toContain("beta-detail");
  expect(holder.querySelector(".animate-spin")).toBeNull();
});

it("慢请求只提示刷新，刷新期间保留同一服务的详细内容和滚动位置", async () => {
  const a = item("alpha");
  read.mockResolvedValueOnce(payload(a, "alpha-detail"));
  await select(a);
  const body = holder.querySelector<HTMLElement>("[aria-busy]")!;
  body.scrollTop = 90;
  const refresh = pending();
  await select(a, 2);
  await act(async () => vi.advanceTimersByTime(200));
  expect(holder.querySelector(".animate-spin")).toBeTruthy();
  expect(body.textContent).toContain("alpha-detail");
  expect(body.scrollTop).toBe(90);
  pending();
  await select(item("beta"), 3);
  expect(body.scrollTop).toBe(0);
  expect(holder.querySelector(".animate-spin")).toBeNull();
  await act(async () => refresh.reject(new Error("old request")));
  expect(holder.textContent).not.toContain("old request");
  expect(body.textContent).toContain("summary-beta");
});

it("会话卡片上两个配置入口独立跳转，不冒泡打开详情", async () => {
  const paths = ["/opt/app/docker-compose.yml", "/opt/app/docker-compose.server-only.yml"];
  const svc: ServiceListItem = {
    ...item("web"), kind: "compose", verifiedAt: Date.now(), configPaths: paths,
    target: { kind: "compose", project: "shop", service: "web", configFiles: paths },
    actions: [{ action: "detail", risk: "read", enabled: true }],
  };
  const open = vi.fn();
  const detail = vi.fn();
  useExtremeStore.setState({ serverId: svc.serverId, sessionId: svc.sessionId });
  await act(async () => root.render(
    <ServiceListCard sessionId={svc.sessionId} onOpenRemotePath={open} onOpenDetail={detail}
      list={{ type: "service-list.v1", listId: "list", taskId: "task", title: "demo",
        workspaceId: "ws", serverId: svc.serverId, serverName: svc.serverName,
        sessionId: svc.sessionId, verifiedAt: svc.verifiedAt, items: [svc] }} />,
  ));
  for (const path of paths) {
    const button = [...holder.querySelectorAll("button")].find((b) => b.title === path)!;
    await act(async () => button.click());
  }
  expect(open.mock.calls).toEqual(paths.map((path) => [path, svc.sessionId]));
  expect(detail).not.toHaveBeenCalled();
});

it("Compose 配置文件逐个打开，详情补全端口，失效文件没有跳转入口", async () => {
  const svc = { ...item("web"), kind: "compose" as const, ports: [] };
  const open = vi.fn();
  const paths = ["/opt/app/docker-compose.yml", "/opt/app/docker-compose.server-only.yml"];
  read.mockResolvedValueOnce({
    ...payload(svc, "compose"),
    sections: [
      { kind: "ports", title: "端口", fields: [{ label: "7001/tcp", value: "7001" }] },
      { kind: "config-files", title: "配置", items: [
        ...paths.map((path) => ({ label: "Compose 配置", path, readable: true, state: "ok" })),
        { label: "Compose 配置", path: "/opt/app/missing.yml", state: "unavailable" },
      ] },
    ],
  });
  await act(async () => root.render(
    <ServiceDetailPane target={{ service: svc, nonce: 1 }} fallbackSessionId={svc.sessionId} onOpenRemotePath={open} />,
  ));
  const facts = holder.querySelector('[data-testid="service-detail-facts"]')!;
  expect(facts.textContent).toContain("2 个文件");
  expect(facts.textContent).toContain("7001/tcp");
  const buttons = [...holder.querySelectorAll("button")];
  expect(buttons.some((b) => b.textContent?.includes("missing.yml"))).toBe(false);
  for (const path of paths) {
    await act(async () => buttons.find((b) => b.textContent === path)!.click());
  }
  expect(open.mock.calls).toEqual(paths.map((path) => [path]));
});

it("同名同 ID 跨服务器切换时隔离配置，保留当前请求的错误和重试入口", async () => {
  const a = item("api");
  const b = item("api", "two");
  read.mockResolvedValueOnce(payload(a, "host-one-detail"));
  await select(a);
  const request = pending();
  await select(b);
  expect(holder.textContent).not.toContain("host-one-detail");
  expect(holder.textContent).toContain(b.summary);
  await act(async () => request.reject(new Error("read failed")));
  expect(holder.textContent).toContain("read failed");
  read.mockResolvedValueOnce(payload(b, "host-two-detail"));
  const retry = Array.from(holder.querySelectorAll("button")).find((el) => el.textContent === "重试");
  await act(async () => retry!.click());
  expect(holder.textContent).toContain("host-two-detail");
  expect(holder.textContent).not.toContain("read failed");
});
