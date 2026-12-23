import { act, useRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, it, expect, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useSessionStore } from "@/stores/session-store";
import { ReconnectFocus } from "../view/ReconnectFocus";
import { useWorkReconnect } from "../view/use-work-reconnect";
import type { SshConnectResult } from "@/api/types/ssh";

vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
const server = { ...emptyServer(), id: "reconnect-case", name: "dev", host: "example.test", port: 22 };
const key = "bls-ops.extreme-settings.v1";
let root: ReturnType<typeof createRoot>;
let holder: HTMLDivElement;
let api: ReturnType<typeof useWorkReconnect>;
function Harness() {
  const chatRoot = useRef<HTMLDivElement>(null);
  api = useWorkReconnect(true, useRef(new Set<string>()));
  return (
    <div ref={chatRoot} data-extreme-composer="">
      <ReconnectFocus chatRoot={chatRoot} />
      <textarea defaultValue="保留草稿" disabled={api.reconnecting} />
    </div>
  );
}
const connected = (sessionId: string): SshConnectResult => ({
  status: "connected",
  session_id: sessionId,
  host: server.host,
  port: 22,
  fingerprint: "test",
  fingerprint_type: "ssh-ed25519",
});
const advance = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.useFakeTimers();
  useExtremeSettingsStore.getState().reset();
  useSessionStore.setState({ sessions: {}, challenge: null });
  useDomainStore.setState({ servers: [server] });
  const work = useExtremeStore.getState();
  work.enter(server.id, server.name, "previous");
  work.ensureWorkspace();
  work.setDraftText("保留草稿");
  work.markDisconnected(server.id);
  vi.spyOn(opsApi, "sshDisconnect").mockResolvedValue(undefined);
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
});
afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  useExtremeSettingsStore.getState().reset();
  useExtremeStore.getState().exit();
});
it("自动重连成功后输入框解锁并聚焦到草稿末尾", async () => {
  vi.spyOn(opsApi, "sshConnectMonitor").mockImplementation(async input => connected(input.sessionId));
  await act(async () => root.render(<Harness />));
  const input = holder.querySelector("textarea")!;
  expect(input.disabled).toBe(true);
  await advance(2000);
  expect(input.disabled).toBe(false);
  expect(document.activeElement).toBe(input);
  expect(input.selectionStart).toBe(input.value.length);
});
it("网络失败按上限重试，停止后可手动连接且保留原草稿", async () => {
  const connect = vi.spyOn(opsApi, "sshConnectMonitor").mockRejectedValue(new Error("连接超时"));
  const owner = useExtremeStore.getState().workspaceId;
  await act(async () => root.render(<Harness />));
  await advance(30000);
  expect(connect).toHaveBeenCalledTimes(5);
  expect(api.error).toContain("超时");
  connect.mockImplementation(async (input) => connected(input.sessionId));
  await act(async () => api.reconnect());
  expect(connect).toHaveBeenCalledTimes(6);
  const input = holder.querySelector("textarea")!;
  expect(document.activeElement).toBe(input);
  expect(input.selectionStart).toBe(input.value.length);
  expect(input.selectionEnd).toBe(input.value.length);
  expect(useExtremeStore.getState()).toMatchObject({
    workspaceId: owner,
    sessionId: connect.mock.calls[5][0].sessionId,
    draft: "保留草稿",
  });
});
it("密码错误只连接一次，更新凭据后重试读取最新配置", async () => {
  const connect = vi
    .spyOn(opsApi, "sshConnectMonitor")
    .mockRejectedValue(new Error("认证失败：用户名或凭据被拒绝"));
  await act(async () => root.render(<Harness />));
  await advance(30000);
  expect(connect).toHaveBeenCalledTimes(1);
  expect(api.reconnecting).toBe(false);
  expect(api.onEdit).toBeDefined();
  await act(async () => {
    useDomainStore.setState({ servers: [{ ...server, credential_id: "new" }] });
  });
  await act(async () => api.reconnect());
  expect(connect.mock.calls[1][0].credentialId).toBe("new");
});
it("握手中取消只断开自己的会话，迟到成功不能重新绑定", async () => {
  let finish!: (r: SshConnectResult) => void;
  const connect = vi.spyOn(opsApi, "sshConnectMonitor").mockImplementation(
    () =>
      new Promise((r) => {
        finish = r;
      }),
  );
  await act(async () => root.render(<Harness />));
  await advance(2000);
  const id = connect.mock.calls[0][0].sessionId;
  await act(async () => api.cancel());
  expect(opsApi.sshDisconnect).toHaveBeenCalledWith(id);
  await act(async () => finish(connected(id)));
  await advance(30000);
  expect(useExtremeStore.getState().sessionId).toBeNull();
  expect(useSessionStore.getState().sessions[id]).toBeUndefined();
  expect(api.cancelled).toBe(true);
  expect(document.activeElement).not.toBe(holder.querySelector("textarea"));
  expect(connect).toHaveBeenCalledTimes(1);
});
it("切换服务器时之前的连接不会抢回对话", async () => {
  let finish!: (r: SshConnectResult) => void;
  const connect = vi.spyOn(opsApi, "sshConnectMonitor").mockImplementation(
    () =>
      new Promise((r) => {
        finish = r;
      }),
  );
  await act(async () => root.render(<Harness />));
  await advance(2000);
  const id = connect.mock.calls[0][0].sessionId;
  await act(async () => useExtremeStore.getState().enter("other", "other", "other-session"));
  await act(async () => finish(connected(id)));
  expect(useExtremeStore.getState()).toMatchObject({ serverId: "other", sessionId: "other-session" });
  expect(document.activeElement).not.toBe(holder.querySelector("textarea"));
  expect(opsApi.sshDisconnect).toHaveBeenCalledWith(id);
});
it("主动断开后不发起自动握手", async () => {
  const connect = vi.spyOn(opsApi, "sshConnectMonitor");
  useExtremeStore.getState().markDisconnected(server.id, true);
  await act(async () => root.render(<Harness />));
  await advance(30000);
  expect(connect).not.toHaveBeenCalled();
  expect(api.reconnecting).toBe(false);
});
it("指纹确认失败时解除输入锁定，不自动信任", async () => {
  const connect = vi.spyOn(opsApi, "sshConnectMonitor").mockImplementation(async (p) => ({
    status: "host_key_unknown",
    session_id: p.sessionId,
    host: server.host,
    port: 22,
    challenge_host: server.host,
    challenge_port: 22,
    fingerprint: "test",
    fingerprint_type: "ssh-ed25519",
  }));
  const trust = vi.spyOn(opsApi, "trustKnownHost").mockRejectedValue(new Error("保存指纹失败"));
  await act(async () => root.render(<Harness />));
  await advance(2000);
  expect(api.running?.waitingKey).toBe(true);
  expect(trust).not.toHaveBeenCalled();
  await act(async () => useSessionStore.getState().resolveChallenge(true));
  expect(api.reconnecting).toBe(false);
  expect(api.error).toBe("保存指纹失败");
  expect(connect).toHaveBeenCalledTimes(1);
});
it("关闭开关持久化，不自动连接，手动入口仍有效", async () => {
  const connect = vi
    .spyOn(opsApi, "sshConnectMonitor")
    .mockImplementation(async (p) => connected(p.sessionId));
  await act(async () => root.render(<Harness />));
  expect(useExtremeSettingsStore.getState().autoReconnect).toBe(true);
  await act(async () => useExtremeSettingsStore.getState().update({ autoReconnect: false }));
  await advance(30000);
  expect(JSON.parse(localStorage.getItem(key)!).autoReconnect).toBe(false);
  expect(connect).not.toHaveBeenCalled();
  await act(async () => api.reconnect());
  expect(connect).toHaveBeenCalledTimes(1);
});
