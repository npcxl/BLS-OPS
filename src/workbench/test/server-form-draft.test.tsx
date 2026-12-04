/**
 * 超能「添加服务器 → 测试连接 → 保存并创建任务」的表单行为。
 *
 * 关键约束：
 * - 测试使用**当前草稿**（未保存 / 编辑中的值），不读旧配置；
 * - 未通过测试不能保存；失败保留全部输入；
 * - 保存失败与连接失败分开呈现；重试连接不会重复保存。
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useSessionStore } from "@/stores/session-store";
import { opsApi, type ServerRecord } from "@/api/ops-api";
import type { ConnectionDraft, SshConnectResult } from "@/api/types/ssh";
import type { ConnectAttempt } from "@/workbench/views/terminal/extreme-core/enter-extreme";
import { ServerForm } from "../server-list/ServerForm";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const connected = (overrides: Partial<Extract<SshConnectResult, { status: "connected" }>> = {}) =>
  ({
    status: "connected",
    session_id: "probe-1",
    host: "10.0.0.9",
    port: 22,
    fingerprint: "SHA256:test",
    fingerprint_type: "ssh-ed25519",
    ...overrides,
  }) as SshConnectResult;

const button = (label: string) =>
  Array.from(document.body.querySelectorAll<HTMLButtonElement>("button")).find(
    (node) => node.textContent?.trim() === label,
  );

const click = async (label: string) => {
  const node = button(label);
  expect(node, `button ${label}`).toBeTruthy();
  await act(async () => node!.click());
};

const typeInto = async (input: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  await act(async () => {
    const proto =
      input instanceof HTMLTextAreaElement
        ? HTMLTextAreaElement.prototype
        : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

/** 按 Field 标签找输入框（placeholder 会随语言变化，不能拿来定位）。 */
const fieldInput = (label: string) =>
  [...document.body.querySelectorAll("label")]
    .find((node) => node.textContent?.trim().startsWith(label))
    ?.querySelector<HTMLInputElement>("input") ?? null;

const hostInput = () => fieldInput("主机")!;

let root: Root | null = null;
let holder: HTMLDivElement | null = null;
let testSpy: ReturnType<typeof vi.spyOn>;
let saveServer: ReturnType<typeof vi.fn<(server: ServerRecord) => Promise<ServerRecord>>>;
let onCreateTask: ReturnType<typeof vi.fn>;

const draftServer = (): ServerRecord => ({
  ...emptyServer(),
  name: "新服务器",
  host: "10.0.0.9",
  port: 22,
  username: "root",
  credential_id: "cred-1",
});

async function mount(server: ServerRecord, options: { plain?: boolean } = {}) {
  holder = document.createElement("div");
  document.body.append(holder);
  root = createRoot(holder);
  await act(async () => {
    root!.render(
      options.plain ? (
        <ServerForm variant="inline" server={server} onClose={() => undefined} />
      ) : (
        <ServerForm
          variant="inline"
          server={server}
          requireVerifiedConnection
          allowTemporaryAuth
          onClose={() => undefined}
          onCreateTask={
            onCreateTask as unknown as (s: ServerRecord, a: {}) => Promise<ConnectAttempt>
          }
        />
      ),
    );
  });
}

beforeEach(async () => {
  vi.clearAllMocks();
  await i18n.changeLanguage("zh-CN");
  saveServer = vi.fn(async (server: ServerRecord) => server);
  onCreateTask = vi.fn(async (): Promise<ConnectAttempt> => ({ kind: "connected", sessionId: "sid-1" }));
  testSpy = vi.spyOn(opsApi, "testConnectionDraft").mockResolvedValue(connected());
  useDomainStore.setState({
    servers: [],
    groups: [],
    credentials: [],
    saveServer: saveServer as unknown as (server: ServerRecord) => Promise<ServerRecord>,
  });
  useSessionStore.setState({ sessions: {}, challenge: null });
});

afterEach(async () => {
  await act(async () => root?.unmount());
  holder?.remove();
  root = null;
  holder = null;
  vi.restoreAllMocks();
  useSessionStore.setState({ sessions: {}, challenge: null });
});

describe("超能新建服务器：测试草稿后才能保存", () => {
  it("未保存的服务器可以直接测试；测试前保存按钮不可用", async () => {
    await mount(draftServer());
    expect(saveServer).not.toHaveBeenCalled();
    expect(button("保存并创建任务")!.disabled).toBe(true);
    expect(document.body.textContent).toContain("尚未测试");

    await click("测试连接");

    const draft = testSpy.mock.calls[0][0] as ConnectionDraft;
    expect(draft).toMatchObject({
      host: "10.0.0.9",
      port: 22,
      username: "root",
      credentialId: "cred-1",
    });
    expect(saveServer).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("测试成功：10.0.0.9:22");
    expect(button("保存并创建任务")!.disabled).toBe(false);
  });

  it("测试失败时保留全部输入，不保存也不创建任务", async () => {
    testSpy.mockRejectedValue(new Error("认证失败：Permission denied (publickey,password)"));
    await mount(draftServer());
    await typeInto(hostInput(), "10.0.0.77");
    await click("测试连接");

    expect(document.body.textContent).toContain("认证失败");
    expect(hostInput().value).toBe("10.0.0.77");
    expect(saveServer).not.toHaveBeenCalled();
    expect(onCreateTask).not.toHaveBeenCalled();
    expect(button("保存并创建任务")!.disabled).toBe(true);
  });

  it("测试前先做表单校验，字段不完整时不发起网络请求", async () => {
    const server = { ...draftServer(), host: "" };
    await mount(server);
    await click("测试连接");
    expect(testSpy).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("主机地址不能为空");

    await typeInto(hostInput(), "10.0.0.9");
    await click("测试连接");
    expect(testSpy).toHaveBeenCalledTimes(1);
  });

  it("测试成功后修改主机/端口/凭证会立刻作废成功状态", async () => {
    await mount(draftServer());
    await click("测试连接");
    expect(button("保存并创建任务")!.disabled).toBe(false);

    await typeInto(hostInput(), "10.0.0.10");
    expect(button("保存并创建任务")!.disabled).toBe(true);
    expect(document.body.textContent).not.toContain("测试成功");
  });

  it("保存后连接失败：区分阶段，重试只重连、不重复保存", async () => {
    onCreateTask.mockResolvedValue({ kind: "error", message: "端口不可达 (tcp)" });
    await mount(draftServer());
    await click("测试连接");
    await click("保存并创建任务");

    expect(saveServer).toHaveBeenCalledTimes(1);
    expect(onCreateTask).toHaveBeenCalledTimes(1);
    expect(document.body.textContent).toContain("连接失败");
    expect(document.body.textContent).toContain("端口不可达");
    expect(document.body.textContent).toContain("服务器已保存");

    await click("保存并创建任务");
    expect(saveServer).toHaveBeenCalledTimes(1);
    expect(onCreateTask).toHaveBeenCalledTimes(2);
  });

  it("保存失败时不建连，并说明服务器还没保存", async () => {
    saveServer.mockRejectedValue(new Error("database is locked"));
    await mount(draftServer());
    await click("测试连接");
    await click("保存并创建任务");

    expect(onCreateTask).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("保存失败");
    expect(document.body.textContent).toContain("database is locked");
    expect(document.body.textContent).toContain("服务器尚未保存");
  });

  it("未测试时按 Ctrl/Cmd+S 只提示先测试，不保存", async () => {
    await mount(draftServer());
    expect(button("保存并创建任务")!.disabled).toBe(true);
    hostInput().focus();
    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true, cancelable: true }),
      );
    });
    expect(saveServer).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("先测试当前配置");
  });
});

describe("已保存服务器与普通模式", () => {
  it("编辑已保存服务器时，测试用的是表单里未保存的新值", async () => {
    const saved = { ...draftServer(), id: "srv-saved" };
    useDomainStore.setState({ servers: [saved] });
    await mount(saved);
    await typeInto(hostInput(), "10.0.0.55");
    await click("测试连接");

    expect(testSpy).toHaveBeenCalledWith(
      expect.objectContaining({ host: "10.0.0.55", username: "root" }),
    );
  });

  it("普通模式不要求先测试，保存按钮照常可用", async () => {
    await mount(draftServer(), { plain: true });
    const save = holder!.querySelector<HTMLButtonElement>('[data-testid="server-save"]')!;
    expect(save.disabled).toBe(false);
    await act(async () => {
      holder!.querySelector("form")!.dispatchEvent(
        new Event("submit", { bubbles: true, cancelable: true }),
      );
    });
    expect(saveServer).toHaveBeenCalledTimes(1);
    expect(testSpy).not.toHaveBeenCalled();
  });
});

describe("临时认证（不保存凭证）", () => {
  it("用本次输入的密码测试并连接，不写凭证、也不把密码写进服务器记录", async () => {
    await mount(draftServer());
    await click("仅本次使用（不保存凭证）");
    const password = document.body.querySelector<HTMLInputElement>('input[type="password"]')!;
    await typeInto(password, "temp-password-1");

    await click("测试连接");
    expect(testSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        credentialId: null,
        password: "temp-password-1",
        privateKey: null,
      }),
    );

    await click("保存并创建任务");
    expect(saveServer).toHaveBeenCalledTimes(1);
    const saved = saveServer.mock.calls[0][0] as ServerRecord;
    expect(saved.credential_id).toBeNull();
    expect(JSON.stringify(saved)).not.toContain("temp-password-1");

    const auth = onCreateTask.mock.calls[0][1] as { password?: string; privateKey?: string };
    expect(auth).toEqual({ password: "temp-password-1" });
  });

  it("临时私钥与其口令按私钥方式传下去", async () => {
    await mount(draftServer());
    await click("仅本次使用（不保存凭证）");
    // 类型切到私钥：使用自定义选择器的真实交互。
    const select = document.body.querySelector<HTMLButtonElement>(`button[aria-label="${i18n.t("Authentication")}"]`)!;
    await act(async () => select.click());
    const option = Array.from(document.body.querySelectorAll<HTMLElement>('[role="option"]'))
      .find((node) => node.textContent?.trim() === i18n.t("Private key"));
    expect(option).toBeTruthy();
    await act(async () => option!.click());
    const key = document.body.querySelector<HTMLTextAreaElement>("textarea")!;
    await typeInto(key, "-----BEGIN OPENSSH PRIVATE KEY-----fixture");
    const passphrase = document.body.querySelector<HTMLInputElement>(
      'input[type="password"]',
    )!;
    await typeInto(passphrase, "key-pass");

    await click("测试连接");
    expect(testSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        privateKey: "-----BEGIN OPENSSH PRIVATE KEY-----fixture",
        passphrase: "key-pass",
        password: null,
      }),
    );
  });
});

describe("主机指纹", () => {
  it("跳板机指纹挑战绑定跳板机端点，确认后自动重测并可用", async () => {
    testSpy
      .mockResolvedValueOnce({
        status: "host_key_unknown",
        session_id: "probe-1",
        challenge_host: "jump.example",
        challenge_port: 2222,
        host: "10.0.0.9",
        port: 22,
        fingerprint: "SHA256:jump",
        fingerprint_type: "ssh-ed25519",
      })
      .mockResolvedValueOnce(connected());
    const trust = vi.spyOn(opsApi, "trustKnownHost").mockResolvedValue(null);
    await mount(draftServer());
    await click("测试连接");

    expect(document.body.textContent).toContain("等待确认主机指纹");
    const challenge = useSessionStore.getState().challenge;
    expect(challenge).not.toBeNull();
    expect(challenge!.challengeHost).toBe("jump.example");
    expect(challenge!.challengePort).toBe(2222);
    expect(challenge!.isJumpHop).toBe(true);

    await act(async () => {
      await useSessionStore.getState().resolveChallenge(true);
    });
    expect(trust).toHaveBeenCalledWith("jump.example", 2222, "SHA256:jump", "ssh-ed25519", true);
    expect(testSpy).toHaveBeenCalledTimes(2);
    expect(button("保存并创建任务")!.disabled).toBe(false);
  });

  it("拒绝指纹后回到可编辑状态，不保存", async () => {
    testSpy.mockResolvedValueOnce({
      status: "host_key_unknown",
      session_id: "probe-1",
      challenge_host: "10.0.0.9",
      challenge_port: 22,
      host: "10.0.0.9",
      port: 22,
      fingerprint: "SHA256:new",
      fingerprint_type: "ssh-ed25519",
    });
    vi.spyOn(opsApi, "trustKnownHost").mockResolvedValue(null);
    await mount(draftServer());
    await click("测试连接");
    await act(async () => {
      await useSessionStore.getState().resolveChallenge(false);
    });

    expect(document.body.textContent).toContain("主机指纹被拒绝");
    expect(hostInput().value).toBe("10.0.0.9");
    expect(saveServer).not.toHaveBeenCalled();
  });
});

describe("旧请求与竞态", () => {
  it("旧测试晚返回不会点亮保存按钮", async () => {
    let resolveFirst: (value: SshConnectResult) => void = () => undefined;
    testSpy.mockReturnValueOnce(
      new Promise<SshConnectResult>((resolve) => {
        resolveFirst = resolve;
      }),
    );
    await mount(draftServer());
    await click("测试连接");
    // 测试还在飞：修改关键字段，再让旧请求返回"连接成功"。
    await typeInto(hostInput(), "10.0.0.10");
    await act(async () => {
      resolveFirst(connected({ host: "10.0.0.9" }));
      await Promise.resolve();
    });

    expect(button("保存并创建任务")!.disabled).toBe(true);
    expect(document.body.textContent).not.toContain("测试成功");
  });

  it("测试进行中重复点击只发一次请求", async () => {
    let resolveTest: (value: SshConnectResult) => void = () => undefined;
    testSpy.mockReturnValueOnce(
      new Promise<SshConnectResult>((resolve) => {
        resolveTest = resolve;
      }),
    );
    await mount(draftServer());
    await click("测试连接");
    await click("正在连接…");
    expect(testSpy).toHaveBeenCalledTimes(1);
    await act(async () => {
      resolveTest(connected());
      await Promise.resolve();
    });
    expect(button("保存并创建任务")!.disabled).toBe(false);
  });
});
