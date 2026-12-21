import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import * as toasts from "@/components/ui/toast";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { securityApi, type Watch } from "@/api/security-center";
import { emptyServer, useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useSessionStore } from "@/stores/session-store";
import { recentWatchSample, useSecurityCenter } from "../security/use-security";
import { SecurityPage } from "../security/SecurityPage";

vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({ writeText: vi.fn(), readText: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
const original = useDomainStore.getState();
const sessions = useSessionStore.getState();
const work = useExtremeStore.getState();
const servers = ["alpha", "beta", "paused"].map(id => ({ ...emptyServer(), id, name: id,
  host: id + ".test", username: "ops", port: 22, credential_id: "cred-" + id }));
function watch(id: string, serverId: string, extra: Partial<Watch> = {}): Watch {
  return { id, serverId, source: "auth", path: "/var/log/" + id, threshold: 20, ai: 0, mail: 0,
    enabled: 1, lastEvent: 0, lastRead: Date.now(), issue: "ops_ssh_waiting", ...extra };
}
const connected = (id: string) => ({
  status: "connected" as const, session_id: id, host: id + ".test", port: 22,
  fingerprint: "SHA256:test", fingerprint_type: "ssh-ed25519",
});
let watches: Watch[];
let root: Root;
function Page() {
  const center = useSecurityCenter(true);
  return <SecurityPage center={center} onAddServer={vi.fn()} onChat={vi.fn()} />;
}
const open = () => act(async () => root.render(<Page />));
const button = (text: string) => Array.from(document.querySelectorAll("button"))
  .find(b => b.textContent?.trim() === text || b.getAttribute("aria-label") === text);
const click = (text: string) => act(async () => button(text)!.click());
beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useDomainStore.setState({ servers });
  useSessionStore.setState({ sessions: {}, challenge: null });
  useExtremeStore.setState({ serverId: "other", sessionId: "working", connections: {} });
  watches = [watch("a", "alpha"), watch("b", "alpha"), watch("c", "alpha"), watch("d", "beta"),
    watch("e", "paused", { enabled: 0 })];
  vi.spyOn(securityApi, "snapshot").mockImplementation(async () => ({
    watches: structuredClone(watches), history: [], incidents: [], model: null, mail: null,
  }));
  vi.spyOn(opsApi, "sshConnectMonitor").mockImplementation(async args => connected(args.serverId!));
  vi.spyOn(opsApi, "sshDisconnect").mockResolvedValue(undefined);
  vi.spyOn(opsApi, "getServer").mockImplementation(async id => servers.find(h => h.id === id) ?? null);
  vi.spyOn(opsApi, "sshStatus").mockResolvedValue(true);
  vi.spyOn(opsApi, "trustKnownHost").mockResolvedValue(null);
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
  useSessionStore.setState(sessions, true);
  useDomainStore.setState(original, true);
  useExtremeStore.setState(work, true);
  vi.useRealTimers();
  localStorage.removeItem("bls-ops.security-auto-reconnect.v1");
  vi.unstubAllGlobals();
});

const advance = async (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const auto = () => button("自动重连")!;
const enableAuto = async () => {
  await click("自动重连");
  expect(auto().getAttribute("aria-pressed")).toBe("true");
};

it("自动重连需主动开启，按服务器去重，认证失败停止，网络异常最多尝试三次", async () => {
  vi.useFakeTimers();
  vi.mocked(opsApi.sshConnectMonitor).mockImplementation(async a => {
    throw new Error(a.serverId === "beta" ? "认证失败，网络超时" : "网络超时");
  });
  await open();
  await advance(8000);
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  await enableAuto();
  await advance(2999);
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  await advance(1);
  await advance(10);
  const ids = () => vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId);
  expect(ids()).toEqual(["alpha", "beta"]);
  await advance(10000);
  await advance(30000);
  await advance(90000);
  expect(ids()).toEqual(["alpha", "beta", "alpha", "alpha"]);
  expect(button("重试失败项")).toBeTruthy();
  await click("异常报告");
  expect(document.body.textContent).toContain("认证失败");
});

it("按筛选开启后仍可在详情关闭，后台自动连接成功须等待实际采集", async () => {
  vi.useFakeTimers();
  await open();
  await search("alpha");
  await enableAuto();
  await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
  expect(auto().getAttribute("aria-pressed")).toBe("true");
  await click("自动重连");
  await advance(6000);
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  await enableAuto();
  await advance(3000);
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["alpha"]);
  expect(document.body.textContent).toContain("等待采集");
  expect(useExtremeStore.getState().sessionId).toBe("working");
  watches.forEach(w => { w.issue = ""; w.lastRead = Date.now(); });
  await click("刷新");
  expect(document.body.textContent).not.toContain("等待采集");
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("自动重连跳过未确认中断、数据库、主动断开、暂停和读取权限错误", async () => {
  vi.useFakeTimers();
  watches = [watch("a", "alpha"), watch("b", "beta", { issue: "SSH 执行中断，结果未确认" }),
    watch("c", "paused"), watch("db", "db:demo", { source: "database" }),
    watch("d", "beta", { issue: "无权读取日志" })];
  await open();
  await enableAuto();
  await act(async () => useExtremeStore.setState({ manualDisconnects: { alpha: true } }));
  watches[2].enabled = 0;
  await advance(3000);
  await advance(65000);
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  await click("仅看数据库");
  expect(auto()).toBeUndefined();
});

it("自动重连不接受新指纹，目标变化后不拨号，保留人工处理入口", async () => {
  vi.useFakeTimers();
  vi.mocked(opsApi.sshConnectMonitor).mockResolvedValue({
    ...connected("alpha"), status: "host_key_unknown", challenge_host: "jump.test", challenge_port: 2222,
  });
  await open();
  await enableAuto();
  vi.mocked(opsApi.getServer).mockImplementation(async id => id === "beta"
    ? { ...servers[1], host: "changed.test" } : servers[0]);
  await advance(3000);
  await advance(60000);
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["alpha"]);
  expect(opsApi.trustKnownHost).not.toHaveBeenCalled();
  expect(useSessionStore.getState().challenge).toBeNull();
  expect(useSessionStore.getState().sessions).toEqual({});
  await click("异常报告");
  expect(document.body.textContent).toContain("主机指纹");
  expect(document.body.textContent).toContain("连接配置已变化");
});

it("等待自动重连时手动接管，旧计时器不再拨号", async () => {
  vi.useFakeTimers();
  watches = [watch("a", "alpha")];
  vi.mocked(opsApi.sshConnectMonitor).mockRejectedValueOnce(new Error("连接超时"));
  await open();
  await enableAuto();
  await advance(3000);
  expect(document.body.textContent).toContain("等待自动重连");
  await click("重试失败项");
  await advance(31000);
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(2);
  expect(document.body.textContent).toContain("等待采集");
});

it("关闭自动重连撤销在途连接，迟到的成功不能恢复值守", async () => {
  vi.useFakeTimers();
  watches = [watch("a", "alpha")];
  let done!: (result: ReturnType<typeof connected>) => void;
  vi.mocked(opsApi.sshConnectMonitor).mockImplementationOnce(() => new Promise(resolve => { done = resolve; }));
  await open();
  await enableAuto();
  await advance(3000);
  const id = vi.mocked(opsApi.sshConnectMonitor).mock.calls[0][0].sessionId;
  await click("自动重连");
  expect(opsApi.sshDisconnect).toHaveBeenCalledWith(id);
  await act(async () => done(connected("alpha")));
  await advance(61000);
  expect(useSessionStore.getState().sessions).toEqual({});
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(1);
  expect(button("一键重连")).toBeTruthy();
});

it("记住本机选择，后台值守避开对话正在重连的服务器，复用存活连接", async () => {
  vi.useFakeTimers();
  watches = [watch("a", "alpha"), watch("b", "beta")];
  await open();
  await enableAuto();
  expect(localStorage.getItem("bls-ops.security-auto-reconnect.v1")).not.toMatch(/alpha\.test|cred-alpha/);
  function Background({ chat }: { chat: string | null }) {
    useSecurityCenter(false, chat);
    return null;
  }
  await act(async () => root.render(<Background chat="alpha" />));
  await advance(3000);
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["beta"]);
  await act(async () => {
    useSessionStore.getState().register({ sessionId: "live", serverId: "alpha", tabId: "terminal", title: "alpha" });
    useSessionStore.getState().setStatus("live", "connected");
    root.render(<Background chat={null} />);
  });
  await advance(3000);
  expect(opsApi.sshStatus).toHaveBeenCalledWith("live");
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(1);
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("覆盖不足与需检查只重连筛选内的 SSH 问题，不把采集失败当作断线", async () => {
  watches = [
    watch("a", "alpha"), watch("b", "beta", { issue: "OPS 未收到 SSH 执行结果，服务器状态未确认" }),
    watch("b2", "beta", { issue: "SSH 执行中断，结果未确认" }),
    watch("permission", "other", { issue: "当前 SSH 账号无权读取日志" }),
    watch("paused", "paused", { enabled: 0 }),
    watch("db", "db:demo", { source: "database", issue: "SSH 连接已断开" }),
  ];
  await open();
  await click("需检查4");
  expect(button("一键重连")).toBeTruthy();
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  await click("异常报告");
  const dialog = document.querySelector('[role="dialog"]')!;
  expect(dialog.textContent).toContain("服务器状态未确认");
  const retry = Array.from(dialog.querySelectorAll("button")).find(b => b.textContent?.includes("一键重连"));
  expect(retry).toBeTruthy();
  await act(async () => retry!.click());
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["beta"]);
  expect(document.body.textContent).toContain("等待采集");
  await click("覆盖不足 5");
  await click("等待 SSH 1");
  await click("一键重连");
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["beta", "alpha"]);
  await click("仅看数据库");
  expect(button("一键重连")).toBeUndefined();
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("详情一键重连只处理当前服务器，SSH 执行中断仍提示状态未确认", async () => {
  watches[0].issue = "SSH 执行中断，结果未确认";
  await open();
  await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
  expect(document.body.textContent).toContain("服务器状态未确认");
  await click("一键重连");
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["alpha"]);
  expect(document.body.textContent).toContain("等待采集");
  expect(useExtremeStore.getState()).toMatchObject({ serverId: "other", sessionId: "working" });
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("事件页可直接重连当前来源，权限错误、数据库、暂停任务不进入重连批次", async () => {
  watches = [watch("missing", "alpha"), watch("perm", "beta", { issue: "日志无权读取" }),
    watch("off", "paused", { enabled: 0 }), watch("db", "db:p", { source: "database" })];
  await open();
  await act(async () => document.querySelectorAll<HTMLButtonElement>('[role="tab"]')[1].click());
  await click("一键重连");
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([a]) => a.serverId)).toEqual(["alpha"]);
  expect(document.body.textContent).toContain("等待采集");
});

it("四条等待任务只连接两台服务器，双击不重复且不离开安全中心，等待真实采集", async () => {
  await open();
  await click("等待 SSH4");
  const reconnect = button("一键重连")!;
  await act(async () => { reconnect.click(); reconnect.click(); });
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([args]) => args.serverId)).toEqual(["alpha", "beta"]);
  expect(useExtremeStore.getState()).toMatchObject({ serverId: "other", sessionId: "working" });
  expect(document.body.textContent).toContain("SSH 已连接 2 台");
  expect(document.body.textContent).not.toContain("值守中");
  expect(button("异常报告")).toBeUndefined();
  watches.forEach(w => { w.issue = ""; w.lastRead = Date.now(); });
  await click("刷新");
  expect(button("等待 SSH0")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelectorAll("li")).toHaveLength(0);
  await click("全部5");
  expect(document.querySelectorAll("li")).toHaveLength(5);
  expect(document.body.textContent).toContain("值守中");
  expect(button("一键重连")).toBeUndefined();
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("单台失败后继续重连，报告分开列出连接、采集和服务异常，重试只处理失败项", async () => {
  vi.mocked(opsApi.sshConnectMonitor).mockRejectedValueOnce(new Error("认证未通过"));
  watches.push(watch("bad", "beta", { issue: "日志不可读" }),
    watch("docker", "beta", { issue: "", source: "docker", path: "docker:*", faults: 2 }));
  await open();
  await click("一键重连");
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(2);
  await click("异常报告");
  const report = document.querySelector('[role="dialog"]')!;
  expect(report.textContent).toContain("连接异常 · 1");
  expect(report.textContent).toContain("alpha · 3 项值守");
  expect(report.textContent).toContain("认证未通过");
  expect(report.textContent).toContain("采集异常 · 1");
  expect(report.textContent).toContain("服务异常 · 1");
  expect(report.textContent).not.toContain("paused");
  await click("重试");
  expect(vi.mocked(opsApi.sshConnectMonitor).mock.calls.map(([args]) => args.serverId)).toEqual(["alpha", "beta", "alpha"]);
});

it("报告只关联当前服务器的未解决事件，排除历史采集中断及已恢复事件", async () => {
  watches = [watch("w", "alpha", { issue: "" })];
  const incident = { id: "i", watchId: "w", serverId: "alpha", signal: "ssh_failure",
    site: "test", status: "open", severity: 2, lastSeen: Date.now() } as import("@/api/security-center").Incident;
  vi.mocked(securityApi.snapshot).mockResolvedValue({
    watches, mail: null, model: null, history: [], incidents: [
      incident, { ...incident, id: "old", signal: "collection_disconnected" },
      { ...incident, id: "other", serverId: "beta", site: "wrong-host" },
      { ...incident, id: "resolved", status: "recovered", site: "resolved-host" },
    ],
  });
  await open();
  expect(button("一键重连")).toBeUndefined();
  await click("异常报告");
  const report = document.querySelector('[role="dialog"]')!;
  expect(report.textContent).toContain("未解决安全事件 · 1");
  expect(report.textContent).toContain("SSH 认证失败");
  expect(report.textContent).not.toContain("采集中断");
  expect(report.textContent).not.toContain("wrong-host");
  expect(report.textContent).not.toContain("resolved-host");
});

async function search(value: string) {
  const input = document.querySelector<HTMLInputElement>('input[aria-label="搜索服务器、服务或日志"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

it("状态计数与搜索命中的任务一致，切换状态保留搜索和其他状态的数量", async () => {
  watches = [watch("a", "alpha"), watch("b", "alpha", { issue: "" }),
    watch("c", "alpha", { enabled: 0 }), watch("d", "beta"), watch("e", "beta", { issue: "不可读" })];
  await open();
  await search(" ALPHA ");
  expect(document.querySelectorAll("li")).toHaveLength(3);
  expect(button("全部3")).toBeTruthy();
  expect(button("需检查1")).toBeUndefined();
  await click("等待 SSH1");
  expect(document.querySelectorAll("li")).toHaveLength(1);
  expect(document.querySelector("li")?.textContent).toContain("/var/log/a");
  expect(button("值守中1")).toBeTruthy();
  expect(button("已暂停1")).toBeTruthy();
  await search("no-match");
  expect(button("全部0")).toBeTruthy();
  expect(button("等待 SSH0")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.body.textContent).toContain("没有匹配的任务");
  await click("清除筛选");
  expect(button("全部5")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelectorAll("li")).toHaveLength(5);
});

it("唯一等待项轮询恢复，保留等待筛选，不标记为暂停或异常", async () => {
  vi.useFakeTimers();
  try {
    watches = [watch("a", "alpha")];
    await open();
    await click("等待 SSH1");
    watches[0].issue = "";
    await act(async () => { await vi.advanceTimersByTimeAsync(7000); });
    expect(button("值守中1")).toBeTruthy();
    expect(button("等待 SSH0")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelectorAll("li")).toHaveLength(0);
    expect(document.body.textContent).toContain("没有匹配的任务");
    expect(document.body.textContent).not.toMatch(/尚未创建值守任务|已暂停|观测异常|需检查|异常报告/);
    expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
    await click("全部1");
    expect(document.querySelector("li")?.textContent).toContain("值守中");
  } finally {
    vi.useRealTimers();
  }
});

it("服务器范围内搜索和清除筛选，区分空服务器与尚未创建任务", async () => {
  watches = [watch("one", "alpha"), watch("two", "alpha"), watch("three", "beta")];
  await open();
  await click("选择服务器");
  await click("alpha · alpha.test");
  await search("one");
  expect(button("全部1")).toBeTruthy();
  await search("three");
  expect(button("全部0")).toBeTruthy();
  expect(coverage()).toContain("有效采集 0");
  expect(coverage()).toContain("覆盖不足 0");
  await click("清除筛选");
  expect(button("全部2")).toBeTruthy();
  await click("选择服务器");
  await click("paused · paused.test");
  expect(document.body.textContent).toContain("没有匹配的任务");
  expect(document.body.textContent).not.toContain("尚未创建值守任务");
  await click("清除筛选");
  expect(button("全部3")).toBeTruthy();
  watches = [];
  await click("刷新");
  expect(document.body.textContent).toContain("尚未创建值守任务");
  expect(button("清除筛选")).toBeUndefined();
});

const coverage = () => document.querySelector('[aria-label="采集覆盖"]')?.textContent;

it("正常新日志没有触发事件也算有效，重试只采集筛选内的缺口，按实际新样本恢复", async () => {
  vi.useFakeTimers();
  const now = Date.now();
  watches = [
    watch("normal", "alpha", { issue: "", lastLogAt: now, lastEvent: 0 }),
    watch("quiet", "alpha", { issue: "", lastLogAt: now - 91_000, revision: "r1", lastAttempt: now - 5000 }),
    watch("running", "alpha", { issue: "", collecting: true, revision: "r2" }),
    watch("ssh", "alpha", { revision: "r3" }),
    watch("paused", "alpha", { enabled: 0, revision: "r4" }),
    watch("other", "beta", { issue: "", revision: "r5" }),
  ];
  const retry = vi.spyOn(securityApi, "retryWatch").mockImplementation(async () => { watches[1].lastAttempt = 0; });
  await open();
  await click("选择服务器");
  await click("alpha · alpha.test");
  expect(coverage()).toContain("有效采集 1");
  expect(coverage()).toContain("采集覆盖 1/4");
  await click("覆盖不足 3");
  await click("重试采集 1");
  expect(retry).toHaveBeenCalledExactlyOnceWith("quiet", "r1");
  expect(button("重试采集 1")).toBeUndefined();
  expect(coverage()).toContain("覆盖不足 3");
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  Object.assign(watches[1], { lastAttempt: now + 10, lastRead: now + 20, lastLogAt: now + 20 });
  await advance(7100);
  expect(coverage()).toContain("有效采集 2");
  expect(coverage()).toContain("采集覆盖 2/4");
  expect(coverage()).toContain("覆盖不足 2");
  expect(retry).toHaveBeenCalledTimes(1);
});

it("空读仍保留缺口，重试提交失败可以再次提交", async () => {
  watches = [watch("quiet", "alpha", { issue: "", revision: "r" })];
  const retry = vi.spyOn(securityApi, "retryWatch").mockRejectedValueOnce(new Error("busy")).mockResolvedValueOnce();
  await open();
  await click("覆盖不足 1");
  await click("重试采集 1");
  expect(document.body.textContent).toContain("1 项未能提交");
  await click("重试采集 1");
  expect(retry).toHaveBeenCalledTimes(2);
  expect(document.body.textContent).toContain("已恢复覆盖 0 项");
  expect(coverage()).toContain("覆盖不足 1");
});

it("交接摘要复用双主机覆盖统计和缺口计数，仅复制汇总，不触发连接或操作", async () => {
  vi.useFakeTimers();
  try {
    const utc = "2026-01-01T04:05:06.007Z";
    vi.setSystemTime(new Date(utc));
    const toast = vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
    const write = vi.mocked(writeText).mockReset().mockResolvedValue(undefined);
    const inspect = vi.spyOn(securityApi, "inspect");
    const action = vi.spyOn(securityApi, "action");
    const mail = vi.spyOn(securityApi, "mail");
    watches = [
      watch("private-ssh", "alpha"), watch("private-other", "beta"),
      watch("private-good", "alpha", { issue: "", lastEvent: Date.now() }),
      watch("private-clock", "alpha", { source: "docker", issue: "", faults: 1,
        lastRead: Date.now() + 1000, path: "docker:private-app" }),
      watch("private-off", "alpha", { enabled: 0 }),
      watch("private-error", "alpha", { issue: "user@192.0.2.4 token=secret" }),
      watch("quiet", "alpha", { issue: "" }),
    ];
    await open();
    const snapshots = vi.mocked(securityApi.snapshot).mock.calls.length;
    await click("覆盖不足 5");
    await click("等待 SSH 2");
    expect(write).not.toHaveBeenCalled();
    expect(document.querySelectorAll("li")).toHaveLength(2);
    await click("复制交接摘要");
    expect(write.mock.calls).toEqual([[
      "值守交接摘要 · 仅限当前服务器和搜索范围\n生成时间 (UTC) · " + utc +
      "\n本地视图上次成功刷新时间 (UTC) · " + utc +
      "\n值守任务 7 · 有效采集 1 · 观测异常 1 · 覆盖不足 5 · 已暂停 1" +
      "\n缺口原因 · 等待 SSH 2 · 采集时间晚于当前时间 1 · 采集未确认 1 · 新日志未确认 1" +
      "\n观测异常和覆盖不足有重叠，计数不可相加。",
    ]]);
    expect(toast).toHaveBeenCalledWith("已复制", "success", expect.objectContaining({ persist: false }));
    expect(button("等待 SSH 2")?.getAttribute("aria-pressed")).toBe("true");
    await click("选择服务器");
    await click("alpha · alpha.test");
    await search("private");
    expect(button("全部5")).toBeTruthy();
    expect(coverage()).toContain("覆盖不足 3");
    // 已显示的快照仍含时钟缺口；复制时不能重新计算或拉取。
    vi.setSystemTime(Date.now() + 2000);
    await click("复制交接摘要");
    expect(write.mock.calls[1][0]).toContain("2026-01-01T04:05:08.007Z");
    expect(write.mock.calls[1][0]).toContain("值守任务 5 · 有效采集 1 · 观测异常 1 · 覆盖不足 3 · 已暂停 1");
    expect(write.mock.calls[1][0]).toContain("缺口原因 · 等待 SSH 1 · 采集时间晚于当前时间 1 · 采集未确认 1");
    expect(write.mock.calls[1][0]).not.toMatch(/alpha|beta|private|docker|192\.0|secret|user|cred-|\/var|quiet/i);
    expect(document.querySelector("input")?.value).toBe("private");
    await search("private-no-match");
    expect(button("全部0")).toBeTruthy();
    await click("复制交接摘要");
    expect(write.mock.calls[2][0]).toContain("值守任务 0 · 有效采集 0 · 观测异常 0 · 覆盖不足 0 · 已暂停 0\n没有匹配的任务");
    expect(write.mock.calls[2][0]).not.toMatch(/正常|缺口原因|重叠|private/);
    expect(write).toHaveBeenCalledTimes(3);
    expect(securityApi.snapshot).toHaveBeenCalledTimes(snapshots);
    for (const call of [opsApi.sshConnectMonitor, opsApi.sshStatus, opsApi.sshDisconnect, inspect, action, mail])
      expect(call).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("英文交接摘要跟随轮询结果，剪贴板拒绝只提示失败", async () => {
  vi.useFakeTimers();
  try {
    const toast = vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
    const write = vi.mocked(writeText).mockReset().mockRejectedValueOnce(new Error("private details"));
    watches = [watch("a", "alpha")];
    await open();
    await click("覆盖不足 1");
    await click("等待 SSH 1");
    await act(async () => { await i18n.changeLanguage("en"); });
    expect(write).not.toHaveBeenCalled();
    await click("Copy handoff summary");
    expect(write.mock.calls[0][0]).toContain("Coverage gap reasons · Waiting for SSH 1");
    expect(toast).toHaveBeenCalledTimes(1);
    expect(toast).toHaveBeenCalledWith("Copy failed. Please check clipboard permission", "error", expect.anything());
    watches[0].issue = "";
    watches[0].lastEvent = watches[0].lastRead;
    await act(async () => { await vi.advanceTimersByTimeAsync(7000); });
    expect(button("Waiting for SSH 0")?.getAttribute("aria-pressed")).toBe("true");
    expect(write).toHaveBeenCalledTimes(1);
    await click("Copy handoff summary");
    expect(write.mock.calls[1][0]).toContain("Watches 1 · Collection verified 1 · Anomalies observed 0 · Coverage gaps 0 · Paused 0");
    expect(write.mock.calls[1][0]).not.toMatch(/Waiting for SSH|gap reasons|normal|healthy|private/i);
    expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("交接摘要区分本地刷新和生成时间，失败保留旧快照，恢复后清除提示", async () => {
  vi.useFakeTimers();
  try {
    const start = "2026-01-01T04:05:00.000Z";
    vi.setSystemTime(new Date(start));
    const write = vi.mocked(writeText).mockReset().mockResolvedValue(undefined);
    vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
    const action = vi.spyOn(securityApi, "action");
    const inspect = vi.spyOn(securityApi, "inspect");
    watches = [watch("private", "alpha", { lastRead: Date.now() - 30_000 })];
    await open();
    await search("alpha");
    await click("覆盖不足 1");
    await click("等待 SSH 1");
    vi.setSystemTime(Date.now() + 1000);
    await click("复制交接摘要");
    expect(write.mock.calls[0][0]).toContain("本地视图上次成功刷新时间 (UTC) · " + start);
    expect(write.mock.calls[0][0]).not.toContain("旧数据");
    watches = [watch("new", "beta")];
    vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("private user@192.0.2.1"));
    await click("刷新");
    expect(document.body.textContent).toContain("刷新失败，仍显示上次数据。");
    vi.setSystemTime(Date.now() + 1000);
    await click("复制交接摘要");
    const stale = write.mock.calls[1][0];
    expect(stale).toContain("刷新失败，此摘要使用旧数据。");
    expect(stale).toContain("生成时间 (UTC) · 2026-01-01T04:05:02.000Z");
    expect(stale).toContain("本地视图上次成功刷新时间 (UTC) · " + start);
    expect(stale).toContain("值守任务 1");
    expect(stale).not.toMatch(/private|alpha|user|192\.0|beta/);
    expect(button("等待 SSH 1")?.getAttribute("aria-pressed")).toBe("true");
    await act(async () => { await i18n.changeLanguage("en"); });
    await click("Copy handoff summary");
    expect(write.mock.calls[2][0]).toContain("Refresh failed. This summary uses previous data.");
    expect(write.mock.calls[2][0]).toContain("Last successful local refresh (UTC) · " + start);
    await act(async () => { await i18n.changeLanguage("zh-CN"); });
    await click("刷新");
    expect(button("等待 SSH 0")?.getAttribute("aria-pressed")).toBe("true");
    expect(write).toHaveBeenCalledTimes(3);
    await click("复制交接摘要");
    const recovered = write.mock.calls[3][0];
    expect(recovered).toContain("本地视图上次成功刷新时间 (UTC) · 2026-01-01T04:05:02.000Z");
    expect(recovered).toContain("没有匹配的任务");
    expect(recovered).not.toMatch(/刷新失败|旧数据/);
    expect(securityApi.snapshot).toHaveBeenCalledTimes(3);
    for (const call of [opsApi.sshConnectMonitor, opsApi.sshStatus, action, inspect])
      expect(call).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it.each(["成功", "失败"])("旧轮询迟到%s，不覆盖新请求的快照、刷新时间或失败标记", async late => {
  vi.useFakeTimers();
  try {
    vi.setSystemTime(new Date("2026-01-01T04:05:00.000Z"));
    const write = vi.mocked(writeText).mockReset().mockResolvedValue(undefined);
    vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
    watches = [watch("first", "alpha")];
    await open();
    let finish!: () => void;
    vi.mocked(securityApi.snapshot).mockImplementationOnce(() => new Promise((resolve, reject) => {
      finish = () => late === "成功"
        ? resolve({ watches: [], history: [], incidents: [], model: null, mail: null })
        : reject(new Error("late failure"));
    }));
    await act(async () => { await vi.advanceTimersByTimeAsync(7000); });
    watches.push(watch("second", "beta"));
    if (late === "成功") vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("new failure"));
    await click("刷新");
    vi.setSystemTime(Date.now() + 1000);
    await act(async () => finish());
    expect(write).not.toHaveBeenCalled();
    await click("复制交接摘要");
    const text = write.mock.calls[0][0];
    expect(text).toContain("生成时间 (UTC) · 2026-01-01T04:05:08.000Z");
    if (late === "成功") {
      expect(text).toContain("值守任务 1");
      expect(text).toContain("刷新失败，此摘要使用旧数据。");
      expect(text).toContain("本地视图上次成功刷新时间 (UTC) · 2026-01-01T04:05:00.000Z");
    } else {
      expect(text).toContain("值守任务 2");
      expect(text).not.toContain("旧数据");
      expect(text).toContain("本地视图上次成功刷新时间 (UTC) · 2026-01-01T04:05:07.000Z");
    }
    expect(securityApi.snapshot).toHaveBeenCalledTimes(3);
    expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("首次读取失败没有零统计可复制，真正加载空列表后才可复制", async () => {
  const write = vi.mocked(writeText).mockReset().mockResolvedValue(undefined);
  vi.spyOn(toasts, "pushToast").mockImplementation(() => {});
  vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("private failure"));
  await open();
  expect(button("复制交接摘要")).toBeUndefined();
  expect(coverage()).toBeUndefined();
  expect(write).not.toHaveBeenCalled();
  watches = [];
  await click("重试");
  await click("复制交接摘要");
  expect(write.mock.calls[0][0]).toContain("没有匹配的任务");
  expect(write.mock.calls[0][0]).not.toMatch(/旧数据|private/);
  expect(securityApi.snapshot).toHaveBeenCalledTimes(2);
});

it("系统时钟回拨后旧快照不算有效，时间追上后保留覆盖不足筛选", async () => {
  vi.useFakeTimers();
  try {
    const saved = Date.UTC(2026, 11, 19, 12);
    vi.setSystemTime(saved);
    watches = [
      watch("web", "alpha", { source: "nginx", issue: "", checked: 1, faults: 0 }),
      watch("log", "beta", { issue: "", lastEvent: saved }),
      watch("fault", "alpha", { source: "docker", issue: "", faults: 1 }),
      watch("off", "beta", { enabled: 0 }),
    ];
    await open();
    expect(coverage()).toContain("有效采集 2");
    vi.setSystemTime(saved - 60_000);
    await click("刷新");
    expect(coverage()).toContain("有效采集 0");
    expect(coverage()).toContain("观测异常 1");
    expect(coverage()).toContain("已暂停 1");
    await click("覆盖不足 3");
    expect(document.querySelectorAll("li")).toHaveLength(3);
    for (const row of document.querySelectorAll("li")) {
      expect(row.textContent).toContain("采集时间晚于当前时间");
      expect(row.textContent).not.toMatch(/已过期|值守中|已暂停/);
    }
    vi.setSystemTime(saved);
    await click("刷新");
    expect(coverage()).toContain("有效采集 2");
    expect(button("覆盖不足 0")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelectorAll("li")).toHaveLength(0);
    expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("只接受过去 90 秒内的正整数毫秒，区分过期、无效与未来的事件", async () => {
  vi.useFakeTimers();
  try {
    const now = Date.UTC(2026, 11, 19, 12);
    vi.setSystemTime(now);
    expect(recentWatchSample(now)).toBe(true);
    expect(recentWatchSample(now - 90_000)).toBe(true);
    for (const time of [now + 1, now - 90_001, 0, -1, now - 0.5, NaN, Infinity, Number.MAX_SAFE_INTEGER])
      expect(recentWatchSample(time)).toBe(false);
    watches = [
      watch("invalid", "alpha", { source: "docker", issue: "", checked: 1, faults: 0, lastRead: Infinity }),
      watch("event", "alpha", { issue: "", lastEvent: now + 1 }),
      watch("expired", "alpha", { issue: "", lastRead: now - 90_001 }),
      watch("boundary", "alpha", { issue: "", lastEvent: now - 90_000 }),
    ];
    await open();
    expect(coverage()).toContain("有效采集 1");
    await click("覆盖不足 3");
    const rows = Array.from(document.querySelectorAll("li"), row => row.textContent);
    expect(rows[0]).toContain("采集时间无效");
    expect(rows[0]).not.toMatch(/Invalid Date|已过期/);
    expect(rows[1]).toContain("采集时间晚于当前时间");
    expect(rows[1]).not.toContain("值守中");
    expect(rows[2]).toContain("采集已过期");
  } finally {
    vi.useRealTimers();
  }
});

it("近期有实际被检对象或日志记录时显示有效采集，暂停单列", async () => {
  const now = Date.now();
  watches = [watch("web", "alpha", { source: "nginx", issue: "", checked: 1, faults: 0 }),
    watch("log", "beta", { issue: "", lastRead: now, lastEvent: now - 1000 })];
  await open();
  expect(coverage()).toContain("有效采集 2");
  expect(coverage()).toContain("覆盖不足 0");
  expect(button("异常报告")).toBeUndefined();
  watches = [watch("off", "alpha", { enabled: 0, faults: 1 })];
  await click("刷新");
  expect(coverage()).toContain("已暂停 1");
  expect(coverage()).toContain("有效采集 0");
  expect(coverage()).toContain("覆盖不足 0");
  expect(coverage()).not.toContain("观测异常");
  expect(button("异常报告")).toBeUndefined();
});

it("覆盖不足仅筛选当前范围，分清等待、无证据和明确故障，恢复后保持筛选", async () => {
  const now = Date.now();
  watches = [
    watch("ssh", "alpha"),
    watch("audit", "alpha", { source: "waf", issue: "", wafReady: 0 }),
    watch("old", "alpha", { issue: "", lastRead: now - 100_000, lastEvent: now - 100_000 }),
    watch("empty", "alpha", { source: "docker", issue: "", checked: 0, faults: 0 }),
    watch("quiet", "alpha", { issue: "", lastEvent: now - 100_000 }),
    watch("none", "alpha", { issue: "", lastRead: 0 }),
    watch("bad", "alpha", { source: "docker", issue: "", faults: 2 }),
    watch("paused", "alpha", { enabled: 0 }),
    watch("other", "beta"),
  ];
  const action = vi.spyOn(securityApi, "action");
  const inspect = vi.spyOn(securityApi, "inspect");
  await open();
  expect(coverage()).toContain("覆盖不足 7");
  await click("选择服务器");
  await click("alpha · alpha.test");
  expect(coverage()).toContain("观测异常 1");
  expect(coverage()).toContain("已暂停 1");
  expect(coverage()).toContain("有效采集 0");
  await click("覆盖不足 6");
  const rows = () => Array.from(document.querySelectorAll("li"), li => li.textContent).join(" ");
  expect(document.querySelectorAll("li")).toHaveLength(6);
  expect(rows()).toContain("等待 SSH");
  expect(rows()).toContain("等待审计数据");
  expect(rows()).toContain("采集已过期");
  expect(rows()).toContain("未检查到对象");
  expect(rows()).toContain("新日志未确认");
  expect(rows()).toContain("尚无采集记录");
  expect(rows()).not.toMatch(/观测异常|已暂停|other/);
  await search("quiet");
  expect(coverage()).toContain("覆盖不足 1");
  expect(document.querySelectorAll("li")).toHaveLength(1);
  await search("no-match");
  expect(button("覆盖不足 0")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelectorAll("li")).toHaveLength(0);
  await search("quiet");
  watches[4].lastEvent = watches[4].lastRead;
  await click("刷新");
  expect(coverage()).toContain("有效采集 1");
  expect(button("覆盖不足 0")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelectorAll("li")).toHaveLength(0);
  await click("清除筛选");
  await click("观测异常1");
  expect(rows()).toContain("观测异常");
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  expect(action).not.toHaveBeenCalled();
  expect(inspect).not.toHaveBeenCalled();
});

it("缺口原因按服务器和搜索计数，下钻保留已有异常，返回全部缺口不改搜索", async () => {
  const now = Date.now();
  watches = [
    watch("ssh-a", "alpha"), watch("ssh-b", "beta"),
    watch("audit", "alpha", { source: "waf", issue: "", wafReady: 0 }),
    watch("quiet", "alpha", { issue: "" }),
    watch("late", "beta", { issue: "", lastRead: now - 100_000 }),
    watch("clock", "beta", { source: "docker", issue: "", lastRead: now + 60_000, faults: 2 }),
    watch("ok", "alpha", { issue: "", lastEvent: now }), watch("off", "beta", { enabled: 0 }),
  ];
  const inspect = vi.spyOn(securityApi, "inspect");
  const action = vi.spyOn(securityApi, "action");
  await open();
  const reasons = () => document.querySelector('[aria-label="缺口原因"]');
  expect(reasons()).toBeNull();
  await click("覆盖不足 6");
  expect(Array.from(reasons()!.querySelectorAll("button"), b => b.textContent)).toEqual(expect.arrayContaining([
    "全部缺口 6", "等待 SSH 2", "等待审计数据 1", "新日志未确认 1", "采集已过期 1", "采集时间晚于当前时间 1",
  ]));
  await click("采集时间晚于当前时间 1");
  expect(document.querySelectorAll("li")).toHaveLength(1);
  expect(document.querySelector("li")?.textContent).toContain("观测异常");
  expect(coverage()).toContain("观测异常 1");
  await click("等待 SSH 2");
  expect(document.querySelectorAll("li")).toHaveLength(2);
  await search("alpha");
  expect(button("等待 SSH 1")?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelectorAll("li")).toHaveLength(1);
  expect(document.querySelector("li")?.textContent).toContain("ssh-a");
  await click("全部缺口 3");
  expect(document.querySelectorAll("li")).toHaveLength(3);
  expect(document.querySelector("input")?.value).toBe("alpha");
  await click("选择服务器");
  await click("beta · beta.test");
  expect(reasons()).toBeNull();
  await click("覆盖不足 3");
  expect(button("等待审计数据 1")).toBeUndefined();
  await click("采集已过期 1");
  expect(document.querySelector("li")?.textContent).toContain("late");
  await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
  await click("查看全部值守任务");
  expect(button("采集已过期 1")?.getAttribute("aria-pressed")).toBe("true");
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  expect(opsApi.sshStatus).not.toHaveBeenCalled();
  expect(action).not.toHaveBeenCalled();
  expect(inspect).not.toHaveBeenCalled();
});

it("轮询后缺口原因归零保留选择，语言切换不改变筛选，可返回其余缺口", async () => {
  vi.useFakeTimers();
  try {
    watches = [watch("ssh", "alpha"), watch("quiet", "beta", { issue: "" })];
    await open();
    await click("覆盖不足 2");
    await click("等待 SSH 1");
    watches[0].issue = "";
    watches[0].lastEvent = watches[0].lastRead;
    await act(async () => { await vi.advanceTimersByTimeAsync(7000); });
    expect(button("等待 SSH 0")?.getAttribute("aria-pressed")).toBe("true");
    expect(button("覆盖不足 1")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.querySelectorAll("li")).toHaveLength(0);
    expect(document.body.textContent).toContain("当前范围内暂无「等待 SSH」缺口");
    await act(async () => { await i18n.changeLanguage("en"); });
    expect(button("Waiting for SSH 0")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.body.textContent).toContain("No coverage gaps for “Waiting for SSH”");
    await click("All gaps 1");
    expect(document.querySelectorAll("li")).toHaveLength(1);
    expect(document.querySelector("li")?.textContent).toContain("quiet");
    expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

it("按搜索结果重连，复用后端确认存活的会话", async () => {
  useSessionStore.setState({sessions:{ live: { sessionId: "live", serverId: "alpha",
    tabId: "terminal", status: "connected", title: "alpha" } }});
  await open();
  await search("alpha");
  await click("一键重连");
  expect(opsApi.sshStatus).toHaveBeenCalledWith("live");
  expect(opsApi.sshConnectMonitor).not.toHaveBeenCalled();
  expect(opsApi.sshDisconnect).not.toHaveBeenCalled();
});

it("指纹确认串行处理，拒绝一台不会自动信任或中止下一台", async () => {
  vi.mocked(opsApi.sshConnectMonitor).mockResolvedValueOnce({
    ...connected("alpha"), status: "host_key_unknown", challenge_host: "jump.test", challenge_port: 2222,
  });
  await open();
  await click("一键重连");
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(1);
  expect(opsApi.trustKnownHost).not.toHaveBeenCalled();
  expect(useSessionStore.getState().challenge?.challengeHost).toBe("jump.test");
  await act(async () => useSessionStore.getState().resolveChallenge(false));
  expect(opsApi.sshConnectMonitor).toHaveBeenCalledTimes(2);
  expect(button("重试失败项")).toBeTruthy();
  await click("异常报告");
  expect(document.body.textContent).toContain("已取消重连");
});
