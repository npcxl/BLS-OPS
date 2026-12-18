import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { notifications, securityApi, type SecuritySnapshot, type Watch, type Incident } from "@/api/security-center";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { i18n } from "@/i18n";
import { SecurityPage } from "../security/SecurityPage";
import { SecurityMenu } from "../security/SecurityMenu";
import { useSecurityCenter } from "../security/use-security";

let root: Root;
let data: SecuritySnapshot;
const original = useDomainStore.getState();
const previous = useExtremeStore.getState();
const onChat = vi.fn();
const source: Watch = { id: "w", serverId: "s", path: "/var/log/auth.log", source: "auth", enabled: 1,
  threshold: 20, ai: 0, mail: 0, lastRead: Date.now(), lastEvent: 0, issue: "" };

function Page() {
  const center = useSecurityCenter(true);
  return <>
    <aside><SecurityMenu watches={center.data.watches} open count={0} selected={center.selected}
      onSelect={center.select} /></aside>
    <SecurityPage center={center} onAddServer={vi.fn()} onChat={onChat} />
  </>;
}
function find(text: string) {
  return Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
    b.textContent?.trim() === text || b.getAttribute("aria-label") === text);
}
async function click(target: string) {
  const button = find(target);
  if (!button) throw Error("Missing " + target);
  await act(async () => button.click());
}
async function open() {
  await act(async () => root.render(<Page />));
}
describe("安全中心值守任务", () => {
  it("全维度检测去重，已有来源不覆盖，批量确认仅写入新来源", async () => {
    data.channels = [];
    vi.mocked(securityApi.probe).mockResolvedValue({sessionId:"test", paths:[
      source.path,"/var/log/nginx/access.log","/var/log/nginx/error.log","/var/log/nginx/error.log"
    ], installed:false,mode:"logs",sites:[],token:"",note:"",changes:[],config:""});
    await open();
    await click("新建值守");
    await click("立即巡检 · 3");
    expect(securityApi.inspect).toHaveBeenCalledTimes(3);
    await click("开启值守 · 2");
    expect(securityApi.watch).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(vi.mocked(securityApi.watch).mock.calls.map(([v])=>v.source)).toEqual(["access","service"]);
    expect(securityApi.apply).not.toHaveBeenCalled();
  });
  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18n.changeLanguage("zh-CN");
    data = { watches: [{ ...source, lastRead: Date.now() }], incidents: [], model: null, mail: null, history: [] };
    vi.spyOn(securityApi, "snapshot").mockImplementation(async () => structuredClone(data));
    vi.spyOn(securityApi, "action").mockImplementation(async (id, action) => {
      if (action === "pause") data.watches.find((w) => w.id === id)!.enabled = 0;
    });
    vi.spyOn(securityApi, "inspect").mockResolvedValue({ gap: "", invalid: 0, events: [] });
    vi.spyOn(securityApi, "watch").mockResolvedValue({ id: "new" });
    vi.spyOn(securityApi, "probe").mockResolvedValue({ sessionId: "test", paths: [source.path, "/var/log/secure"],
      installed: false, mode: "logs", sites: [], token: "", note: "", changes: [], config: "" });
    vi.spyOn(securityApi, "apply").mockRejectedValue(new Error("no changes"));
    useDomainStore.setState({ servers: [{ id: "s", name: "Example", host: "example.test" }] as typeof original.servers });
    useExtremeStore.setState({ serverId: "s", sessionId: "test" });
    root = createRoot(document.body.appendChild(document.createElement("div")));
  });
  afterEach(() => {
    act(() => root.unmount());
    document.body.replaceChildren();
    useDomainStore.setState(original);
    useExtremeStore.setState(previous);
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("点左侧任务进入详情，检查一次不改订阅，暂停后保持详情，移除要确认", async () => {
    await open();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await act(async () => document.querySelector<HTMLButtonElement>('aside [aria-pressed]')!.click());
    expect(document.body.textContent).toContain("值守详情");
    expect(find("新建值守")).toBeUndefined();
    await click("检查一次");
    expect(securityApi.inspect).toHaveBeenCalledWith(expect.objectContaining({ serverId: "s", path: source.path, ai: false, mail: 0 }));
    expect(securityApi.watch).not.toHaveBeenCalled();
    await click("暂停");
    expect(find("重新启用")).toBeTruthy();
    await click("移除值守");
    expect(document.querySelector('[role="dialog"]')).toBeTruthy();
    expect(securityApi.action).toHaveBeenCalledTimes(1);
    await click("取消");
    await click("查看全部值守任务");
    expect(find("新建值守")).toBeTruthy();
  });

  it("只在手动检测后读取来源，已存在的路径直接查看，不重复新建", async () => {
    await open();
    await click("新建值守");
    expect(securityApi.probe).not.toHaveBeenCalled();
    await click("检测可用日志");
    expect(securityApi.probe).toHaveBeenCalledWith("s", "");
    await click("SSH 认证日志/var/log/auth.log查看值守");
    expect(document.body.textContent).toContain("值守详情");
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(securityApi.apply).not.toHaveBeenCalled();
  });

  it("发送真实通知前先确认，取消不调用渠道，确认后只调用一次", async () => {
    data.channels = [{ id: "team", name: "值班组", enabled: 1, kind: "wecom" }];
    const action = vi.spyOn(notifications, "action").mockResolvedValue(undefined);
    await open();
    await click("通知渠道");
    await click("发送测试通知");
    expect(action).not.toHaveBeenCalled();
    await click("取消");
    expect(action).not.toHaveBeenCalled();
    await click("发送测试通知");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(action).toHaveBeenCalledTimes(1);
    expect(action).toHaveBeenCalledWith("team", "test");
  });

  it("关联事件同时匹配服务器和来源，处理后可以回到当前值守", async () => {
    const item = { id: "e", status: "open", severity: 2, delivery: "", signal: "ssh_failure",
      serverId: "s", watchId: "w", evidence: [], count: 5, lastSeen: Date.now() } as unknown as Incident;
    data.incidents = [item, { ...item, id: "other", serverId: "elsewhere" }];
    await open();
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    const related = Array.from(document.querySelectorAll("button")).filter((b) => b.textContent?.includes("SSH 认证失败"));
    expect(related).toHaveLength(1);
    await act(async () => related[0].click());
    await click("认领");
    expect(securityApi.action).toHaveBeenCalledWith("e", "ack");
    await click("返回值守详情");
    expect(find("编辑")).toBeTruthy();
  });

  it("新增值守须确认，保存后直接进入刚新建的任务", async () => {
    data.channels = [];
    vi.mocked(securityApi.watch).mockImplementation(async (input) => {
      data.watches.push({ ...source, id: "new", path: input.path });
      return { id: "new" };
    });
    await open();
    await click("新建值守");
    await click("单独配置日志");
    await click("检测可用日志");
    await click("SSH 认证日志/var/log/secure选择");
    await click("开启值守");
    expect(securityApi.watch).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(securityApi.watch).toHaveBeenCalledWith(expect.objectContaining({
      serverId: "s", source: "auth", path: "/var/log/secure", createOnly: true, ai: false, mail: 0,
    }));
    expect(document.querySelector('aside [aria-pressed="true"]')?.textContent).toContain("secure");
    expect(document.body.textContent).toContain("值守详情");
  });

  it("批量选择区分已值守与新增日志，检查一次不会开启值守", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    expect(find("批量选择日志")?.getAttribute("aria-pressed")).toBe("true");
    expect(find("开启值守 · 1")).toBeTruthy();
    await click("立即巡检 · 2");
    expect(securityApi.inspect).toHaveBeenCalledTimes(2);
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(securityApi.apply).not.toHaveBeenCalled();
  });

  it("没有会话时提供连接入口，检测和开启不会误触发", async () => {
    useExtremeStore.setState({ sessionId: null, connections: {} });
    data.watches = [];
    await open();
    await click("新建值守");
    expect(find("连接服务器")).toBeTruthy();
    await click("手动填写日志路径");
    expect(find("检查一次")?.disabled).toBe(true);
    expect(find("开启值守")?.disabled).toBe(true);
    expect(securityApi.watch).not.toHaveBeenCalled();
  });
});
