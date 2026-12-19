/**
 * 新建任务页：先保持页面、连接成功后才进入对话。
 *
 * 覆盖：搜索不影响已选服务器、服务器被删、复用活连接 / 丢弃死连接、
 * 失败保留页面可重试、指纹确认后重试、连点只连一次。
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import { databaseApi, opsApi } from "@/api/ops-api";
import type { SshConnectResult } from "@/api/types/ssh";
import { NewTaskPage } from "../NewTaskPage";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const server = {
  ...emptyServer(),
  id: "srv-1",
  name: "Alpha",
  host: "10.0.0.9",
  port: 22,
  username: "root",
  credential_id: "cred-1",
};

const connected = (
  overrides: Partial<Extract<SshConnectResult, { status: "connected" }>> = {},
): SshConnectResult => ({
  status: "connected",
  session_id: "session-1",
  host: "10.0.0.9",
  port: 22,
  fingerprint: "SHA256:test",
  fingerprint_type: "ssh-ed25519",
  ...overrides,
});

const button = (label: string) =>
  Array.from(document.body.querySelectorAll<HTMLButtonElement>("button")).find(
    (node) => node.textContent?.trim() === label,
  );

const click = async (label: string) => {
  const node = button(label);
  expect(node, `button ${label}`).toBeTruthy();
  await act(async () => node!.click());
};

let root: Root | null = null;
let holder: HTMLDivElement | null = null;
let monitor: ReturnType<typeof vi.spyOn>;
let status: ReturnType<typeof vi.spyOn>;
let onEntered: ReturnType<typeof vi.fn>;
let extremeBefore: ReturnType<typeof useExtremeStore.getState>;

async function mount(currentServerId: string | null = "srv-1") {
  holder = document.createElement("div");
  document.body.append(holder);
  root = createRoot(holder);
  onEntered = vi.fn();
  await act(async () => {
    root!.render(
      <NewTaskPage
        currentServerId={currentServerId}
        onEntered={onEntered as unknown as () => void}
        onCancel={() => undefined}
      />,
    );
  });
}

beforeEach(async () => {
  vi.clearAllMocks();
  await i18n.changeLanguage("zh-CN");
  extremeBefore = useExtremeStore.getState();
  useDomainStore.setState({ servers: [server], groups: [], credentials: [] });
  useSessionStore.setState({ sessions: {}, challenge: null });
  status = vi.spyOn(opsApi, "sshStatus");
  status.mockResolvedValue(false);
  monitor = vi.spyOn(opsApi, "sshConnectMonitor").mockResolvedValue(connected());
  vi.spyOn(opsApi, "sshDisconnect").mockResolvedValue(undefined);
  vi.spyOn(opsApi, "trustKnownHost").mockResolvedValue(null);
});

afterEach(async () => {
  await act(async () => root?.unmount());
  holder?.remove();
  root = null;
  holder = null;
  useSessionStore.setState({ sessions: {}, challenge: null });
  useExtremeStore.setState(extremeBefore, true);
  vi.restoreAllMocks();
});

describe("已选服务器", () => {
  it("没有服务器也能打开数据库连接表单", async () => {
    vi.spyOn(databaseApi, "listProfiles").mockResolvedValue([]);
    vi.spyOn(databaseApi, "enginesCatalog").mockResolvedValue([]);
    useDomainStore.setState({ servers: [] });
    await mount(null);
    await click("添加数据库");
    expect(document.body.textContent).toContain(i18n.t("新建数据库连接"));
    expect(monitor).not.toHaveBeenCalled();
  });

  it("无专用驱动时只生成服务器检查草稿，不自动运行", async () => {
    vi.spyOn(databaseApi, "listProfiles").mockResolvedValue([]);
    vi.spyOn(databaseApi, "enginesCatalog").mockResolvedValue([]);
    await mount();
    await click("选择数据库");
    const input = holder!.querySelector<HTMLInputElement>('input[placeholder*="ClickHouse"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "TestDB");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("选择服务器并生成检查草稿");
    expect(monitor).not.toHaveBeenCalled();
    await click("新建任务");
    expect(useExtremeStore.getState().draft).toContain("TestDB");
    expect(onEntered).toHaveBeenCalledOnce();
  });

  it("搜索词只过滤左侧列表，不会让右侧已选服务器消失", async () => {
    await mount();
    const search = holder!.querySelector<HTMLInputElement>('input[aria-label="搜索服务器…"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(
        search,
        "不匹配的词",
      );
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });

    expect(holder!.textContent).toContain("10.0.0.9");
    expect(button("新建任务")).toBeTruthy();
  });

  it("选中的服务器被删除后回到未选择状态", async () => {
    await mount();
    await act(async () => {
      useDomainStore.setState({ servers: [] });
    });
    expect(button("新建任务")).toBeUndefined();
    expect(holder!.textContent).toContain("选择服务器");
  });

  it("复用真实存活的连接进入对话，不再新建会话", async () => {
    useSessionStore.setState({
      sessions: {
        "sid-live": {
          sessionId: "sid-live",
          tabId: "terminal:sid-live",
          title: "Alpha",
          serverId: "srv-1",
          status: "connected",
        },
      },
    });
    status.mockResolvedValue(true);
    await mount();
    await click("新建任务");

    expect(monitor).not.toHaveBeenCalled();
    expect(onEntered).toHaveBeenCalledTimes(1);
    expect(useExtremeStore.getState().serverId).toBe("srv-1");
    expect(useExtremeStore.getState().sessionId).toBe("sid-live");
  });

  it("本地标着 connected 但后端已断开的会话不会被复用", async () => {
    useSessionStore.setState({
      sessions: {
        "sid-dead": {
          sessionId: "sid-dead",
          tabId: "terminal:sid-dead",
          title: "Alpha",
          serverId: "srv-1",
          status: "connected",
        },
      },
    });
    status.mockResolvedValue(false);
    await mount();
    await click("新建任务");

    expect(monitor).toHaveBeenCalledTimes(1);
    expect(onEntered).toHaveBeenCalledTimes(1);
    expect(useSessionStore.getState().sessions["sid-dead"]).toBeUndefined();
  });

  it("连接失败时保留页面与选择，并可直接重试", async () => {
    monitor.mockRejectedValue(new Error("connect timeout (tcp)"));
    await mount();
    await click("新建任务");

    expect(onEntered).not.toHaveBeenCalled();
    expect(holder!.textContent).toContain("连接失败");
    expect(holder!.textContent).toContain("connect timeout");
    expect(holder!.textContent).toContain("10.0.0.9");
    expect(button("新建任务")).toBeTruthy();

    await click("新建任务");
    expect(monitor).toHaveBeenCalledTimes(2);
  });

  it("连接中连点只发起一次连接", async () => {
    let resolve: (value: SshConnectResult) => void = () => undefined;
    monitor.mockReturnValueOnce(
      new Promise<SshConnectResult>((done) => {
        resolve = done;
      }),
    );
    await mount();
    await click("新建任务");
    await click("正在连接…");
    expect(monitor).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolve(connected());
      await Promise.resolve();
    });
    expect(onEntered).toHaveBeenCalledTimes(1);
  });

  it("连接目标与所选服务器不一致时断开并报错，不进入对话", async () => {
    const disconnect = vi.spyOn(opsApi, "sshDisconnect").mockResolvedValue(undefined);
    monitor.mockResolvedValueOnce(connected({ host: "10.0.0.99" }));
    await mount();
    await click("新建任务");

    expect(onEntered).not.toHaveBeenCalled();
    expect(holder!.textContent).toContain("不一致");
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it("连接期间改选服务器：旧结果不会把界面带到错的服务器", async () => {
    const other = { ...server, id: "srv-2", name: "Beta", host: "10.0.0.10" };
    useDomainStore.setState({ servers: [server, other] });
    let resolve: (value: SshConnectResult) => void = () => undefined;
    monitor.mockReturnValueOnce(
      new Promise<SshConnectResult>((done) => {
        resolve = done;
      }),
    );
    const disconnect = vi.spyOn(opsApi, "sshDisconnect").mockResolvedValue(undefined);
    await mount();
    await click("新建任务");
    // 连接还没回来时改选 Beta。
    const beta = [...holder!.querySelectorAll<HTMLButtonElement>("button")].find((node) =>
      node.textContent?.includes("Beta"),
    )!;
    await act(async () => beta.click());
    await act(async () => {
      resolve(connected());
      await Promise.resolve();
    });

    expect(onEntered).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().serverId).not.toBe("srv-1");
    // 这次新建的会话要被回收，不能变成没人认领的后台连接。
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  it("等待指纹确认时保持页面，确认后重试并进入对话", async () => {
    monitor
      .mockResolvedValueOnce({
        status: "host_key_unknown",
        session_id: "session-1",
        challenge_host: "jump.example",
        challenge_port: 2222,
        host: "10.0.0.9",
        port: 22,
        fingerprint: "SHA256:jump",
        fingerprint_type: "ssh-ed25519",
      })
      .mockResolvedValueOnce(connected());

    await mount();
    await click("新建任务");

    expect(onEntered).not.toHaveBeenCalled();
    expect(holder!.textContent).toContain("等待确认主机指纹");
    const challenge = useSessionStore.getState().challenge;
    expect(challenge?.challengeHost).toBe("jump.example");
    expect(challenge?.isJumpHop).toBe(true);

    await act(async () => {
      await useSessionStore.getState().resolveChallenge(true);
    });
    expect(monitor).toHaveBeenCalledTimes(2);
    expect(onEntered).toHaveBeenCalledTimes(1);
  });

  it("拒绝指纹后停在页面并说明未进入对话", async () => {
    monitor.mockResolvedValueOnce({
      status: "host_key_unknown",
      session_id: "session-1",
      challenge_host: "10.0.0.9",
      challenge_port: 22,
      host: "10.0.0.9",
      port: 22,
      fingerprint: "SHA256:x",
      fingerprint_type: "ssh-ed25519",
    });
    await mount();
    await click("新建任务");
    await act(async () => {
      await useSessionStore.getState().resolveChallenge(false);
    });

    expect(onEntered).not.toHaveBeenCalled();
    expect(holder!.textContent).toContain("未进入对话");
    expect(button("新建任务")).toBeTruthy();
  });
});
