import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { opsApi, type MonitorSnapshot } from "@/api/ops-api";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useMonitorStore } from "@/stores/monitor-store";
import { WorkspaceMonitor } from "../WorkspaceMonitor";

vi.mock("@/workbench/views/server-monitor/TrendChart", () => ({
  TrendChart: ({ title }: { title: string }) => <div>{title}</div>,
}));

const sample = (session: string): MonitorSnapshot => ({
  session_id: session,
  supported: true,
  collected_at: 1700000000,
  unsupported_reason: null,
  system: {
    hostname: "host-" + session,
    os_name: "Linux",
    os_version: "1",
    kernel: "6.8",
    architecture: "x86_64",
    uptime_seconds: 100,
  },
  cpu: { usage_percent: 26, logical_cores: 4, load_1: 1, load_5: 2, load_15: 3 },
  memory: { total: 1000, available: 550, used: 450, swap_total: 0, swap_used: 0, usage_percent: 45 },
  network: [],
  disks: [],
  processes: [],
  gpus: [],
});

let root: Root;
let host: HTMLDivElement;
const reconnect = vi.fn();
const initialView = useExtremeStore.getState().paneView;
const render = async (sessionId: string | null, active = true, reconnecting = false) => {
  await act(async () => {
    root.render(
      <WorkspaceMonitor sessionId={sessionId} active={active} serverId="s"
        reconnecting={reconnecting} onReconnect={reconnect} />,
    );
  });
};
const entry = () => Object.values(useMonitorStore.getState().entries)[0];

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  await import("@/workbench/views/server-monitor/ServerMonitorView");
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  useMonitorStore.setState({ entries: {} });
  useExtremeStore.setState({ paneView: "split" });
  reconnect.mockReset();
});

afterEach(() => {
  act(() => root.unmount());
  useExtremeStore.setState({ paneView: initialView });
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("借用会话采样，切走暂停，切回保留历史，关闭不切断 SSH", async () => {
  const connect = vi.spyOn(opsApi, "sshConnectMonitor");
  const disconnect = vi.spyOn(opsApi, "sshDisconnect");
  const snapshot = vi.spyOn(opsApi, "monitorSnapshot").mockImplementation(async (id) => sample(id));
  await render("a");
  await vi.waitFor(() => expect(entry()?.snapshot?.system.hostname).toBe("host-a"));
  expect(host.textContent).toContain("CPU 使用率");
  expect(host.textContent).not.toContain("断开连接");
  expect(host.querySelector(".page-tabs")).toBeNull();
  expect(snapshot).toHaveBeenCalledWith("a");
  vi.useFakeTimers();
  await render("a", false);
  await act(async () => { await vi.advanceTimersByTimeAsync(10000); });
  expect(snapshot).toHaveBeenCalledTimes(1);
  await render("a");
  expect(entry().history).toHaveLength(2);
  const pause = host.querySelector<HTMLButtonElement>('button[title="暂停采集"]')!;
  await act(async () => pause.click());
  expect(entry().paused).toBe(true);
  await act(async () => { await vi.advanceTimersByTimeAsync(10000); });
  expect(snapshot).toHaveBeenCalledTimes(2);
  await act(async () => host.querySelectorAll<HTMLButtonElement>(".page-toolbar button")[1].click());
  expect(snapshot).toHaveBeenCalledTimes(3);
  await act(async () => root.render(null));
  expect(entry()).toBeUndefined();
  expect(connect).not.toHaveBeenCalled();
  expect(disconnect).not.toHaveBeenCalled();
});

it("仅展开视图显示明细，恢复分栏再展开保留采样与选中的进程标签", async () => {
  const snapshot = vi.spyOn(opsApi, "monitorSnapshot").mockResolvedValue(sample("a"));
  await render("a");
  const history = entry().history;
  const tabs = () => host.querySelectorAll<HTMLButtonElement>('.page-tabs [role="tab"]');
  const setView = (paneView: "split" | "expanded") => {
    act(() => useExtremeStore.setState({ paneView }));
  };
  expect(tabs()).toHaveLength(0);
  setView("expanded");
  expect(tabs()).toHaveLength(3);
  expect(host.querySelector('[role="tabpanel"]')).toBeTruthy();
  await act(async () => tabs()[2].click());
  setView("split");
  expect(host.querySelector('[role="tabpanel"]')).toBeNull();
  expect(host.querySelector(".page-tabs")).toBeNull();
  expect(host.querySelectorAll(".monitor-grid")).toHaveLength(2);
  setView("expanded");
  expect(tabs()[2].getAttribute("aria-selected")).toBe("true");
  expect(entry().history).toBe(history);
  expect(snapshot).toHaveBeenCalledTimes(1);
});

it("切换 SSH 后丢弃旧采样，断线时重用会话重连入口", async () => {
  let resolve!: (data: MonitorSnapshot) => void;
  const delayed = new Promise<MonitorSnapshot>((done) => { resolve = done; });
  const snapshot = vi.spyOn(opsApi, "monitorSnapshot").mockReturnValueOnce(delayed)
    .mockResolvedValueOnce(sample("b"));
  await render("a");
  expect(snapshot).toHaveBeenCalledWith("a");
  await render("b");
  await act(async () => { resolve(sample("a")); });
  expect(entry().snapshot?.system.hostname).toBe("host-b");
  expect(entry().history).toHaveLength(1);
  await render(null);
  expect(entry()).toBeUndefined();
  await act(async () => host.querySelector("button")!.click());
  expect(reconnect).toHaveBeenCalledOnce();
  await render(null, true, true);
  expect(host.querySelector("button")).toBeNull();
  expect(snapshot).toHaveBeenCalledTimes(2);
});

it("不支持监控的主机停止采样，不展示零值图表", async () => {
  vi.spyOn(opsApi, "monitorSnapshot").mockResolvedValue({
    ...sample("a"), supported: false, unsupported_reason: "Not a Linux host",
  });
  await render("a");
  expect(entry().phase).toBe("unsupported");
  expect(host.textContent).toContain("Not a Linux host");
  expect(host.querySelector(".monitor-grid")).toBeNull();
});
