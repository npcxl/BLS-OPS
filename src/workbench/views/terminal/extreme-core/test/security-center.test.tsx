import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { notifications, securityApi, type SecuritySnapshot, type Watch, type Incident } from "@/api/security-center";
import { useExtremePermissionsStore } from "@/stores/extreme-permissions-store";
import { useDomainStore } from "@/stores/domain-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { i18n } from "@/i18n";
import { SecurityPage } from "../security/SecurityPage";
import { SecurityMenu } from "../security/SecurityMenu";
import { useSecurityCenter, wantsWatch, watchState } from "../security/use-security";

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
    <aside><SecurityMenu watches={center.data.watches} open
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
  it("分组收起仍显示未解决数，搜索会展开命中任务，清空后保留折叠偏好", async () => {
    data.watches.push({ ...source, id: "dock", path: "docker:*", source: "docker", checked: 2, faults: 0 });
    data.incidents = [{ id: "alert", serverId: "s", watchId: "dock", status: "open", signal: "container_exit" } as Incident];
    await open();
    const group = () => document.querySelector<HTMLButtonElement>('button[aria-expanded][aria-controls*="watch-group"]')!;
    expect(group().getAttribute("aria-expanded")).toBe("true");
    await act(async () => group().click());
    expect(group().getAttribute("aria-expanded")).toBe("false");
    expect(group().textContent).toContain("未解决 1");
    expect(document.querySelectorAll("li")).toHaveLength(1);
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    await click("查看全部值守任务");
    expect(group().getAttribute("aria-expanded")).toBe("false");
    const search = document.querySelector<HTMLInputElement>('input[aria-label="搜索服务器、服务或日志"]')!;
    async function input(value: string) {
      await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search, value);
        search.dispatchEvent(new Event("input", { bubbles: true }));
      });
    }
    await input("docker");
    expect(document.querySelector("li")?.textContent).toContain("Docker");
    await input("");
    expect(group().getAttribute("aria-expanded")).toBe("false");
    await act(async () => group().click());
    expect(document.querySelectorAll("li")).toHaveLength(2);
    expect(document.querySelector('li')?.textContent).not.toContain("异常 0");
  });

  it("按来源分开任务、目标、事件和操作记录，已移除的数据库仍可查看历史", async () => {
    const now = Date.now();
    data.watches.push({ ...source, id: "db", source: "database", serverId: "db:orders", path: "database",
      database: { name: "订单库", engine: "MySQL", profileId: "orders", binding: "v", metrics: [], history: [] } },
      { ...source, id: "net", source: "firewall", path: "/var/log/kern.log" },
      { ...source, id: "container", source: "docker", path: "docker:*" });
    const incident: Incident = { id: "login", serverId: "s", watchId: "w", signal: "ssh_failure", status: "open", severity: 1,
      firstSeen: now, lastSeen: now, count: 2, ip: "", basis: "", site: "", route: "", evidence: [],
      mutedUntil: 0, assessment: "", aiState: "", baseline: 0, delivery: "" };
    data.incidents = [incident, { ...incident, id: "slow", serverId: "db:orders", watchId: "db", signal: "database_threshold" },
      { ...incident, id: "old", serverId: "db:removed", watchId: "removed", signal: "database_collection", status: "closed" }];
    data.history = ["s","db:orders",""].map((serverId, i) => ({serverId, time: now, action: "pause", detail: ["服务器记录","数据库记录","全局记录"][i]}));
    await open();
    const panel = () => document.querySelector('[role="tabpanel"]')!.textContent;
    const tab = (index: number) => act(async () => document.querySelectorAll<HTMLButtonElement>('[role="tab"]')[index].click());
    expect(Array.from(document.querySelectorAll('[role="tabpanel"] ul'), el => el.getAttribute("aria-label")))
      .toEqual(["服务与容器", "登录与账号", "网络与 Web 安全", "数据库值守"]);
    await click("仅看数据库");
    expect(document.querySelectorAll("li")).toHaveLength(1);
    expect(panel()).toContain("订单库");
    expect(panel()).not.toContain("SSH");
    await click("选择数据库");
    expect(document.querySelector('[role=listbox]')?.textContent).not.toContain("Example");
    await act(async () => document.querySelectorAll<HTMLButtonElement>('[role=option]')[1].click());
    await click("仅看服务器");
    expect(document.querySelectorAll("li")).toHaveLength(3);
    expect(panel()).not.toContain("订单库");
    await tab(1);
    expect(panel()).toContain("SSH 认证失败");
    expect(panel()).not.toContain("数据库指标超限");
    await click("仅看数据库");
    expect(panel()).toContain("数据库指标超限");
    expect(panel()).not.toContain("SSH 认证失败");
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    await click("返回事件列表");
    expect(find("仅看数据库")?.getAttribute("aria-pressed")).toBe("true");
    await click("历史记录");
    expect(panel()).toContain("数据库采集失败");
    await tab(3);
    expect(panel()).toContain("数据库记录");
    expect(panel()).not.toContain("服务器记录");
    expect(panel()).not.toContain("全局记录");
    await click("全部值守类型");
    expect(panel()).toContain("全局记录");
    expect(panel()).toContain("服务器记录");
  });

  it("数据库分类直接新建数据库值守，切换到服务器之前不读取服务器日志", async () => {
    data.channels = [];
    await open();
    await click("仅看数据库");
    expect(document.body.textContent).toContain("尚未创建数据库值守");
    await click("新建值守");
    expect(find("数据库值守")?.getAttribute("aria-pressed")).toBe("true");
    expect(securityApi.databaseTargets).toHaveBeenCalledTimes(1);
    expect(securityApi.probe).not.toHaveBeenCalled();
    await click("服务器值守");
    expect(securityApi.probe).toHaveBeenCalledTimes(1);
    await click("数据库值守");
    expect(securityApi.databaseTargets).toHaveBeenCalledTimes(1);
    expect(securityApi.watchDatabase).not.toHaveBeenCalled();
  });

  it("分类标签使用项目页同款图标导航，键盘切换同步选中态", async () => {
    await open();
    const tabs = document.querySelectorAll<HTMLButtonElement>('.page-tabs--category [role="tab"]');
    expect(tabs).toHaveLength(4);
    expect(Array.from(tabs).every(button => button.querySelector("svg"))).toBe(true);
    expect(tabs[0].getAttribute("aria-selected")).toBe("true");
    await act(async () => {
      tabs[0].dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    });
    expect(tabs[0].getAttribute("aria-selected")).toBe("false");
    expect(tabs[1].getAttribute("aria-selected")).toBe("true");
    expect(tabs[1].getAttribute("aria-controls")).toBe(document.querySelector('[role="tabpanel"]')?.id);
  });

  it("OPS 会话缺失时任务显示等待 SSH，不推断服务器离线", async () => {
    data.watches[0].issue = "ops_ssh_waiting";
    useExtremeStore.setState({ sessionId: null, connections: {} });
    await open();
    expect(document.querySelector("aside")?.textContent).toBe("安全中心1");
    expect(document.querySelector("li")?.textContent).toContain("等待 SSH");
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(document.body.textContent).toContain("服务器是否在线尚未确认");
    expect(document.body.textContent).not.toContain("ops_ssh_waiting");
    expect(find("一键重连")).toBeTruthy();
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(securityApi.inspect).not.toHaveBeenCalled();
  });

  it("采集失败保留具体原因，历史中断不再预览为安全告警", async () => {
    data.watches[0].issue = "日志不可读，请检查路径、权限和文件类型";
    data.incidents = [{ id: "old", status: "open", severity: 2, signal: "collection_disconnected",
      serverId: "s", watchId: "w", evidence: [], delivery: "", count: 1, lastSeen: Date.now() } as unknown as Incident];
    await open();
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(document.body.textContent).toContain("日志不可读");
    expect(document.body.textContent).not.toContain("等待 SSH");
    const old = Array.from(document.querySelectorAll("button")).find(b => b.textContent?.includes("OPS 日志采集中断"));
    await act(async () => old!.click());
    expect(document.body.textContent).toContain("无法据此判断服务器是否离线");
    expect(find("通知预览")).toBeUndefined();
  });

  it("Web 攻击的默认日志不存在时，提示切换到同类可读路径，绝不自动创建", async () => {
    data.channels = [];
    const other = "/var/log/nginx/modsec_audit.log";
    vi.mocked(securityApi.logPaths).mockResolvedValue({
      paths: [other, "/var/log/nginx/access.log"], issues: { "/var/log/modsec_audit.log": "missing" },
    });
    await open();
    await click("新建值守");
    await click("网络与入侵");
    expect(securityApi.logPaths).not.toHaveBeenCalled();
    await click("Web 攻击");
    expect(securityApi.logPaths).toHaveBeenCalledWith("s");
    expect(document.body.textContent).toContain("日志路径不存在");
    expect(find("使用可读路径 · /var/log/nginx/access.log")).toBeUndefined();
    expect(securityApi.inspect).not.toHaveBeenCalled();
    await click("使用可读路径 · " + other);
    expect(document.body.textContent).toContain("当前 SSH 账号可读取此日志");
    await click("检查一次");
    expect(securityApi.inspect).toHaveBeenCalledWith(expect.objectContaining({ source: "waf", path: other, mail: 0, ai: false }));
    expect(securityApi.apply).not.toHaveBeenCalled();
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("拒绝访问和未启用审计日志有不同提示，重新检测只更新路径状态", async () => {
    data.channels = [];
    vi.mocked(securityApi.logPaths)
      .mockResolvedValueOnce({ paths: [], issues: { "/var/log/modsec_audit.log": "denied" } })
      .mockResolvedValueOnce({ paths: [], issues: { "/var/log/modsec_audit.log": "missing" } });
    await open();
    await click("新建值守");
    await click("网络与入侵");
    await click("Web 攻击");
    expect(document.body.textContent).toContain("当前 SSH 账号无权读取");
    expect(document.body.textContent).not.toContain("SecAuditLog");
    await click("重新检测");
    expect(document.body.textContent).toContain("SecAuditLog");
    expect(document.body.textContent).not.toContain("当前 SSH 账号无权读取");
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(securityApi.apply).not.toHaveBeenCalled();
  });

  it.each([["missing", "create", "创建审计日志"], ["denied", "acl", "授予读取权限"]] as const)(
    "日志访问 %s 先预览，确认后复查，保留开启值守的单独确认", async (issue, action, title) => {
      data.channels = [];
      const path = "/var/log/modsec_audit.log";
      vi.mocked(securityApi.logPaths).mockResolvedValueOnce({ paths: [], issues: { [path]: issue } })
        .mockResolvedValueOnce({ paths: [path], issues: {} });
      const plan = vi.spyOn(securityApi, "planLogAccess").mockResolvedValue({
        sessionId: "test", token: "a".repeat(64), user: "ops", action, matched: false,
      });
      const apply = vi.spyOn(securityApi, "repairLogAccess").mockResolvedValue({ done: true });
      await open();
      await click("新建值守");
      await click("网络与入侵");
      await click("Web 攻击");
      expect(find("开启值守 · 1")?.disabled).toBe(true);
      await click(title);
      expect(plan).toHaveBeenCalledWith("s", "waf", path);
      expect(apply).not.toHaveBeenCalled();
      expect(document.body.textContent).toContain(action === "acl" ? "非交互 sudo" : "0600");
      await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
      expect(apply).toHaveBeenCalledWith("s", "waf", path, expect.objectContaining({
        confirmed: true, sessionId: "test", token: "a".repeat(64),
      }));
      expect(securityApi.logPaths).toHaveBeenCalledTimes(2);
      expect(find("开启值守 · 1")?.disabled).toBe(false);
      expect(securityApi.watch).not.toHaveBeenCalled();
    });

  it("可读的空审计文件在收到有效记录前只显示等待审计数据", async () => {
    data.watches[0] = { ...source, source: "waf", path: "/var/log/modsec_audit.log", wafReady: 0, lastRead: Date.now() };
    await open();
    expect(document.querySelector("li")?.textContent).toContain("等待审计数据");
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(document.body.textContent).toContain("正在等待新的 ModSecurity JSON 审计记录");
  });

  it("只读模式不会请求创建文件，批量值守可跳过缺失日志", async () => {
    const saved = useExtremePermissionsStore.getState();
    useExtremePermissionsStore.setState({ defaultMode: "readonly", byServer: {}, byWorkspace: {} });
    const preview = vi.spyOn(securityApi, "planLogAccess");
    const apply = vi.spyOn(securityApi, "repairLogAccess");
    try {
      data.channels = [];
      vi.mocked(securityApi.logPaths).mockResolvedValue({ paths: [], issues: { "/var/log/modsec_audit.log": "missing" } });
      await open();
      await click("新建值守");
      await click("网络与入侵");
      await click("Web 攻击");
      await click("创建审计日志");
      expect(document.body.textContent).toContain("只读模式下不能创建文件");
      expect(preview).not.toHaveBeenCalled();
      expect(apply).not.toHaveBeenCalled();
      await click("服务状态");
      await click("Docker");
      expect(find("开启值守 · 2")?.disabled).toBe(true);
      await click("取消勾选不可用项 · 1");
      expect(find("开启值守 · 1")?.disabled).toBe(false);
      expect(securityApi.watch).not.toHaveBeenCalled();
    } finally {
      useExtremePermissionsStore.setState(saved);
    }
  });

  it("网络与入侵展示真实日志来源，检查一次不自动发信", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    await click("网络与入侵");
    expect(document.body.textContent).toContain("疑似 DoS");
    await click("防火墙与 SYN");
    await click("检查一次");
    expect(securityApi.inspect).toHaveBeenCalledWith(expect.objectContaining({
      source: "firewall", path: "/var/log/kern.log", mail: 0, ai: false,
    }));
    await click("账号变更");
    await click("检查一次");
    expect(securityApi.inspect).toHaveBeenLastCalledWith(expect.objectContaining({
      source: "audit", path: "/var/log/audit/audit.log",
    }));
    await click("SSH 登录");
    expect(document.body.textContent).toContain("该目标已在值守");
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("服务值守区分网关、容器、Pod 和节点，手动检查与开启值守分离", async () => {
    data.channels = [];
    vi.mocked(securityApi.inspect).mockResolvedValue({ checked: 4, events: [], invalid: 0, gap: "" });
    await open();
    await click("新建值守");
    await click("服务状态");
    for (const [title, source, path] of [
      ["Nginx / OpenResty", "nginx", "nginx:nginx.service"],
      ["Docker", "docker", "docker:*"],
      ["Kubernetes Pod", "kubernetes", "kubernetes:default"],
      ["Kubernetes 节点", "nodes", "nodes:*"],
      ["系统服务", "systemd", "systemd:sshd.service"],
    ]) {
      expect(find(title)?.querySelector("[data-security-icon]")?.getAttribute("data-security-icon")).toBe(source);
      await click(title);
      await click("检查一次");
      expect(securityApi.inspect).toHaveBeenLastCalledWith(expect.objectContaining({ source, path, mail: 0 }));
      expect(document.body.textContent).toContain("检查 4 个对象");
    }
    expect(find("导出节点包")).toBeUndefined();
    expect(securityApi.inspect).toHaveBeenCalledTimes(15);
    await click("开启值守 · 5");
    expect(securityApi.watch).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(securityApi.watch).toHaveBeenCalledTimes(5);
    expect(securityApi.watch).toHaveBeenCalledWith(expect.objectContaining({
      source: "docker", path: "docker:*", mail: 0, ai: false, createOnly: true,
    }));
    expect(securityApi.apply).not.toHaveBeenCalled();
  });

  it("跨分类保留目标并仅新建未值守项，服务和日志使用各自的阈值", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    await click("服务状态");
    expect(find("检查一次")?.disabled).toBe(true);
    await click("Docker");
    const input = document.querySelector<HTMLInputElement>('input[aria-label="Docker · 容器名称"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "gateway");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("网络与入侵");
    await click("SSH 登录");
    await click("防火墙与 SYN");
    await click("服务状态");
    expect(find("Docker")?.getAttribute("aria-checked")).toBe("true");
    expect(document.querySelector<HTMLInputElement>('input[aria-label="Docker · 容器名称"]')?.value).toBe("gateway");
    await click("检查一次");
    expect(securityApi.inspect).toHaveBeenCalledTimes(3);
    await click("开启值守 · 2");
    expect(securityApi.watch).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(vi.mocked(securityApi.watch).mock.calls.map(([v]) => [v.path, v.threshold, v.createOnly])).toEqual([
      ["docker:gateway", 2, true], ["/var/log/kern.log", 20, true],
    ]);
    expect(find("新建值守")).toBeTruthy();
  });

  it("四个标签来回切换，选择数、日志输入及服务目标保持独立且不重复探测", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    expect(find("批量选择日志")?.textContent).toBe("批量选择日志2");
    const auth = document.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    await act(async () => auth.click());
    await click("服务状态");
    await click("全选本类");
    await click("网络与入侵");
    await click("防火墙与 SYN");
    await click("账号变更");
    await click("Web 攻击");
    expect(find("服务状态")?.textContent).toBe("服务状态5");
    expect(find("网络与入侵")?.textContent).toBe("网络与入侵3");
    expect(document.body.textContent).toContain("本类已选 3 / 5 · 两类合计 8 项");
    expect(find("取消选择 Docker")).toBeUndefined();
    expect(find("服务状态")?.getAttribute("aria-description")).toBe("已选 5 个");
    await click("清空本类");
    expect(find("服务状态")?.textContent).toBe("服务状态5");
    expect(find("网络与入侵")?.textContent).toBe("网络与入侵");
    await click("防火墙与 SYN");
    await click("账号变更");
    await click("Web 攻击");
    await click("单独配置日志");
    await click("手动填写日志路径");
    const path = document.querySelector<HTMLInputElement>('input[value="/var/log/nginx/access.log"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(path, "/var/log/nginx/custom.log");
      path.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("批量选择日志");
    expect(find("批量选择日志")?.textContent).toBe("批量选择日志1");
    expect(auth.checked).toBe(false);
    expect(find("单独配置日志")?.textContent).toBe("单独配置日志1");
    await click("服务状态");
    expect(find("Docker")?.getAttribute("aria-checked")).toBe("true");
    expect(find("开启值守 · 8")).toBeTruthy();
    await click("取消本类全选");
    expect(find("服务状态")?.textContent).toBe("服务状态");
    expect(find("网络与入侵")?.textContent).toBe("网络与入侵3");
    await click("单独配置日志");
    expect(path.isConnected).toBe(true);
    expect(path.value).toBe("/var/log/nginx/custom.log");
    expect(securityApi.probe).toHaveBeenCalledTimes(1);
    expect(securityApi.logPaths).toHaveBeenCalledTimes(2);
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("全选只作用于当前分类，部分失败后重试不会重新创建成功项", async () => {
    data.channels = [];
    vi.mocked(securityApi.watch).mockResolvedValueOnce({ id: "first" }).mockRejectedValueOnce(new Error("容器不可读"));
    await open();
    await click("新建值守");
    await click("网络与入侵");
    await click("账号变更");
    await click("服务状态");
    await click("全选本类");
    expect(find("开启值守 · 6")).toBeTruthy();
    await click("取消本类全选");
    expect(find("开启值守 · 1")).toBeTruthy();
    await click("Docker");
    await click("开启值守 · 2");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(document.body.textContent).toContain("容器不可读");
    expect(document.body.textContent).toContain("已开启 1 项，1 项失败");
    // A second deliberate confirmation happens after the dialog’s double-click guard.
    vi.spyOn(Date, "now").mockReturnValue(Date.now() + 500);
    await click("开启值守 · 1");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(vi.mocked(securityApi.watch).mock.calls.map(([v]) => v.source)).toEqual(["audit", "docker", "docker"]);
  });

  it("数据库单次概览、指标原因、来源分布和多次采样的慢查询增量可独立核对", async () => {
    const metrics = [
      { key: "latency", title: "连接耗时", unit: "ms", limit: 1500 },
      { key: "slow", title: "累计慢查询", unit: "", limit: null },
      { key: "lag", title: "最大复制延迟", unit: "s", limit: 60 },
      { key: "clientSessions", title: "按来源统计连接", unit: "", limit: null },
      { key: "repeatRate", title: "单一指纹最高执行频率", unit: "次/s", limit: 20 },
    ].map(m => ({ ...m, group: "会话与慢查询" }));
    const point = { at: Date.now(), values: { latency: 123, slow: 43, clientSessions: 4, repeatRate: 30 },
      reasons: { lag: "noChannels" }, clients: [{ ip: "10.1.1.4", count: 4 }], hot: [{ id: "aabb3344", calls: 1800, rate: 30 }] };
    data.watches = [{ ...source, serverId: "db:p", source: "database", checked: 4, database: {
      profileId: "p", name: "mysql", engine: "MySQL", binding: "b1", history: [point], metrics,
    } }];
    await open();
    expect(document.body.textContent).not.toContain("部分指标未采集");
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(document.querySelector('[role="img"][aria-label*="连接耗时"]')).toBeTruthy();
    expect(document.body.textContent).toContain("未配置复制通道");
    expect(document.body.textContent).toContain("10.1.1.4");
    expect(document.body.textContent).toContain("aabb3344");
    expect(document.body.textContent).not.toContain("本轮新增 43");
    data.watches[0].database!.history.unshift({ at: point.at - 60000, values: { latency: 99, slow: 38 } });
    await click("刷新");
    expect(document.body.textContent).toContain("本轮新增 5");
    data.watches[0].database!.history[0].values.slow = 55;
    await click("刷新");
    expect(document.body.textContent).not.toContain("本轮新增 5");
  });

  it("确认后自动连接，重试时保留同一份配置且失败不创建任务", async () => {
    data.watches = [];
    data.channels = [];
    useDomainStore.setState({ servers: [] });
    vi.mocked(securityApi.databaseTargets).mockResolvedValue([{
      profileId: "p", binding: "v1", name: "Demo", engine: "MySQL", endpoint: "demo.test:3306",
      metrics: [{ group: "连接与可用性", key: "latency", title: "连接耗时", unit: "ms", limit: 1500 }],
    }]);
    let reject!: (e: Error) => void;
    const pending = new Promise<{ id: string }>((_, fail) => { reject = fail; });
    vi.mocked(securityApi.watchDatabase).mockReturnValueOnce(pending);
    await open();
    await click("新建值守");
    await click("数据库值守");
    await click("开启值守");
    expect(securityApi.inspectDatabase).not.toHaveBeenCalled();
    expect(securityApi.watchDatabase).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(document.body.textContent).toContain("正在自动连接");
    const [, progress] = vi.mocked(securityApi.watchDatabase).mock.calls[0];
    await act(async () => progress!(2));
    expect(document.body.textContent).toContain("第 2/3 次连接");
    await act(async () => progress!(3));
    expect(document.body.textContent).toContain("第 3/3 次连接");
    await act(async () => reject(new Error("数据库连接中断，请检查网络和服务状态（已尝试 3 次）")));
    expect(document.body.textContent).toContain("已尝试 3 次");
    expect(document.body.textContent).not.toContain("正在自动连接");
    expect(securityApi.watchDatabase).toHaveBeenCalledTimes(1);
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("Demo");
    expect(data.watches).toHaveLength(0);
  });

  it("数据库值守只读预览、确认保存、读取失败只重试读取，任务支持检查和暂停", async () => {
    const target = { profileId: "p", binding: "v1", name: "Local", engine: "SQLite", endpoint: "demo.db", metrics: [
      { group: "连接与可用性", key: "latency", title: "连接耗时", unit: "ms", limit: 1500 },
      { group: "容量与对象", key: "tables", title: "用户表数量", unit: "", limit: null },
    ] };
    const point = { at: Date.now(), values: { latency: 2 } };
    data.watches = [];
    data.channels = [];
    useDomainStore.setState({ servers: [] });
    vi.mocked(securityApi.databaseTargets).mockResolvedValue([target]);
    vi.mocked(securityApi.inspectDatabase).mockResolvedValue(point);
    vi.mocked(securityApi.watchDatabase).mockImplementation(async () => {
      data.watches = [{ ...source, id: "db1", serverId: "db:p", path: "database", source: "database", revision: "rev",
        database: { ...target, history: [{ ...point, at: point.at - 60000 }, point] }, checked: 1, faults: 0 }];
      vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("offline"));
      return { id: "db1" };
    });
    await open();
    await click("新建值守");
    await click("数据库值守");
    expect(securityApi.inspectDatabase).not.toHaveBeenCalled();
    await click("检查一次");
    expect(document.body.textContent).toContain("2 ms");
    expect(document.body.textContent).toContain("未取得读数");
    await click("云资源值守");
    await click("数据库值守");
    expect(securityApi.databaseTargets).toHaveBeenCalledTimes(1);
    await click("开启值守");
    expect(securityApi.watchDatabase).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(securityApi.watchDatabase).toHaveBeenCalledWith(expect.objectContaining({
      profileId: "p", binding: "v1", rules: { latency: 1500, tables: null }, ai: false, channels: [],
    }), expect.any(Function));
    expect(document.body.textContent).toContain("已保存，列表刷新失败");
    await click("重试读取");
    expect(securityApi.watchDatabase).toHaveBeenCalledTimes(1);
    expect(document.body.textContent).toContain("采样趋势");
    expect(document.body.textContent).toContain("部分指标未采集");
    expect(document.body.textContent).not.toContain("新日志未确认");
    expect(document.querySelector('[role="img"][aria-label*="连接耗时"]')).toBeTruthy();
    await click("检查一次");
    expect(securityApi.inspectDatabase).toHaveBeenCalledTimes(2);
    expect(securityApi.inspect).not.toHaveBeenCalled();
    await click("暂停");
    await click("重新启用");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Local");
    expect(securityApi.watchDatabase).toHaveBeenCalledTimes(1);
    expect(securityApi.probe).not.toHaveBeenCalled();
  });

  it("未添加服务器也能查看数据库和云资源入口，不触发采集或创建任务", async () => {
    data.watches = [];
    data.channels = [];
    useDomainStore.setState({ servers: [] });
    await open();
    await click("新建值守");
    expect(find("服务器值守")?.getAttribute("aria-pressed")).toBe("true");
    await click("数据库值守");
    const dialog = document.querySelector('[role="dialog"]')!;
    expect(dialog.textContent).toContain("未找到可值守的连接");
    expect(securityApi.inspectDatabase).not.toHaveBeenCalled();
    expect(securityApi.watchDatabase).not.toHaveBeenCalled();
    await click("云资源值守");
    expect(dialog.textContent).toContain("云数据库实例");
    expect(find("云资源值守")?.getAttribute("aria-pressed")).toBe("true");
    expect(securityApi.probe).not.toHaveBeenCalled();
    expect(securityApi.watch).not.toHaveBeenCalled();
    expect(securityApi.inspect).not.toHaveBeenCalled();
    expect(securityApi.apply).not.toHaveBeenCalled();
  });

  it("切换值守来源保留服务器配置，不重复检测或开启值守", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    expect(securityApi.probe).toHaveBeenCalledTimes(1);
    await click("数据库值守");
    expect(find("批量选择日志")?.closest("[hidden]")).toBeTruthy();
    await click("服务器值守");
    expect(find("批量选择日志")?.closest("[hidden]")).toBeNull();
    expect(securityApi.probe).toHaveBeenCalledTimes(1);
    await click("单独配置日志");
    await click("云资源值守");
    await click("服务器值守");
    expect(find("单独配置日志")?.getAttribute("aria-pressed")).toBe("true");
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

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
  it("未核实服务对象不显示正常", () => {
    expect(watchState({ ...source, source: "docker", checked: 0, faults: 0 })).toBe("review");
    expect(watchState({ ...source, source: "docker", checked: 1, faults: 0 })).toBe("active");
    expect(watchState({ ...source, source: "docker", faults: 2 })).toBe("abnormal");
  });

  it("自定义路径不能沿用默认路径检测，手动验证只对原路径有效", async () => {
    data.channels = [];
    vi.mocked(securityApi.logPaths).mockResolvedValue({ paths: ["/var/log/kern.log"], issues: {} });
    await open();
    await click("新建值守");
    await click("网络与入侵");
    await click("防火墙与 SYN");
    const input = document.querySelector<HTMLInputElement>('input[aria-label="防火墙与 SYN · 服务器日志路径"]')!;
    const edit = async (path: string) => act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, path);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await edit("/var/log/local.log");
    expect(find("开启值守 · 1")?.disabled).toBe(true);
    await click("检查一次");
    expect(find("开启值守 · 1")?.disabled).toBe(false);
    await edit("/var/log/another.log");
    expect(find("开启值守 · 1")?.disabled).toBe(true);
    expect(securityApi.inspect).toHaveBeenCalledOnce();
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("手动日志提交成功后读失败，重试不再提交", async () => {
    await open();
    await click("新建值守");
    await click("手动填写日志路径");
    await click("开启值守");
    vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("failed read"));
    await confirmWatch();
    expect(find("重试读取")).toBeTruthy();
    await click("重试读取");
    expect(securityApi.watch).toHaveBeenCalledOnce();
  });

  const confirmWatch = async () => act(async () =>
    document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());

  it.each(["断连", "发现失败"])("批量中另一台%s仍列出回执，不以已发现行数当成功总数", async reason => {
    data.channels = [];
    useDomainStore.setState({ servers: [...useDomainStore.getState().servers,
      { id: "b", name: "Beta", host: "beta.test" }] as typeof original.servers });
    if (reason === "发现失败") {
      useExtremeStore.setState({ connections: { b: { sessionId: "b1", host: "beta.test" } } });
      const probe = vi.mocked(securityApi.probe).getMockImplementation()!;
      vi.mocked(securityApi.probe).mockImplementation(id => id === "b" ? Promise.reject(new Error("发现失败")) : probe(id));
    }
    await open();
    await click("新建值守");
    const extra = Array.from(document.querySelectorAll("label")).find(l => l.textContent?.includes("Beta"))!;
    await act(async () => extra.querySelector("input")!.click());
    await click("开启值守 · 1");
    await confirmWatch();
    expect(securityApi.watch).toHaveBeenCalledOnce();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog?.textContent).toContain("Beta");
    expect(dialog?.textContent).toContain(reason === "断连" ? "SSH 未连接" : reason);
    expect(dialog?.textContent).toContain("已添加");
    expect(dialog?.textContent).toContain("已存在");
    expect(find("开启值守 · 0")?.disabled).toBe(true);
  });

  it("切换主机后清除上一台的勾选、数量和草稿", async () => {
    data.channels = [];
    useDomainStore.setState({ servers: [...useDomainStore.getState().servers,
      { id: "b", name: "Beta", host: "beta.test" }] as typeof original.servers });
    await open();
    await click("新建值守");
    await click("服务状态");
    await click("Docker");
    expect(find("服务状态")?.textContent).toContain("1");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] [aria-label="选择服务器"]')!.click());
    await click("Beta · beta.test");
    expect(find("服务状态")?.textContent).toBe("服务状态");
    expect(find("Docker")?.getAttribute("aria-checked")).toBe("false");
    expect(find("批量选择日志")?.textContent).toBe("批量选择日志");
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("保留已跳过、已存在、已添加与失败回执，再确认只提交失败项", async () => {
    data.channels = [];
    const paths = [source.path, "/var/log/secure", "/var/log/nginx/access.log", "/var/log/nginx/error.log"];
    vi.mocked(securityApi.probe).mockResolvedValue({ sessionId: "test", paths, mode: "logs",
      installed: false, sites: [], token: "", note: "", changes: [], config: "" });
    vi.mocked(securityApi.watch).mockResolvedValueOnce({ id: "ok" }).mockRejectedValueOnce(new Error("读取失败"));
    await open();
    await click("新建值守");
    await act(async () => document.querySelectorAll<HTMLInputElement>('[role="dialog"] input[type="checkbox"]')[3].click());
    await click("开启值守 · 2");
    await confirmWatch();
    for (const status of ["已存在", "已添加", "读取失败", "已跳过"])
      expect(document.querySelector('[role="dialog"]')?.textContent).toContain(status);
    vi.spyOn(Date, "now").mockReturnValue(Date.now() + 500);
    await click("开启值守 · 1");
    await confirmWatch();
    expect(vi.mocked(securityApi.watch).mock.calls.map(([req]) => req.path)).toEqual([paths[1], paths[2], paths[2]]);
  });

  it("批量写入时第二台断开，保留原路径和第一台的回执", async () => {
    data.channels = [];
    useDomainStore.setState({ servers: [...useDomainStore.getState().servers,
      { id: "b", name: "Beta", host: "beta.test" }] as typeof original.servers });
    useExtremeStore.setState({ connections: { b: { sessionId: "b1", host: "beta.test" } } });
    vi.mocked(securityApi.probe).mockImplementation(async id => ({
      sessionId: id === "b" ? "b1" : "test", paths: ["/var/log/" + id + ".log"], mode: "logs" as const,
      installed: false, sites: [], token: "", note: "", changes: [], config: "",
    }));
    vi.mocked(securityApi.watch).mockImplementationOnce(async () => {
      useExtremeStore.setState({ connections: {} });
      return { id: "success" };
    });
    await open();
    await click("新建值守");
    const extra = Array.from(document.querySelectorAll("label")).find(l => l.textContent?.includes("Beta"))!;
    await act(async () => extra.querySelector("input")!.click());
    await click("开启值守 · 2");
    await confirmWatch();
    expect(securityApi.watch).toHaveBeenCalledOnce();
    const receipt = document.querySelector('[role="dialog"]')?.textContent;
    expect(receipt).toContain("/var/log/b.log");
    expect(receipt).toContain("SSH 未连接");
    expect(receipt).toContain("已添加");
  });

  it("已预检的日志写入失败后允许只重试失败项", async () => {
    data.channels = [];
    vi.mocked(securityApi.watch).mockResolvedValueOnce({ id: "first" }).mockRejectedValueOnce(new Error("写入失败"));
    await open();
    await click("新建值守");
    await click("网络与入侵");
    await click("防火墙与 SYN");
    await click("账号变更");
    await click("开启值守 · 2");
    await confirmWatch();
    expect(find("开启值守 · 1")?.disabled).toBe(false);
    vi.spyOn(Date, "now").mockReturnValue(Date.now() + 500);
    await click("开启值守 · 1");
    await confirmWatch();
    expect(vi.mocked(securityApi.watch).mock.calls.map(([v]) => v.source)).toEqual(["firewall", "audit", "audit"]);
  });

  it("写入成功后刷新失败，只重读快照", async () => {
    data.channels = [];
    await open();
    await click("新建值守");
    await click("开启值守 · 1");
    vi.mocked(securityApi.snapshot).mockRejectedValueOnce(new Error("read failed"));
    await confirmWatch();
    expect(securityApi.watch).toHaveBeenCalledOnce();
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("已添加");
    await click("重试读取");
    expect(securityApi.snapshot).toHaveBeenCalledTimes(3);
    expect(securityApi.watch).toHaveBeenCalledOnce();
  });

  it("换会话后拒绝迟到的日志检测，未知路径不能视为可读", async () => {
    data.channels = [];
    let old!: () => void;
    vi.mocked(securityApi.logPaths).mockImplementationOnce(() => new Promise(resolve => {
      old = () => resolve({ paths: ["/var/log/kern.log"], issues: {} });
    })).mockResolvedValue({ paths: [], issues: { "/var/log/kern.log": "unavailable" } });
    await open();
    await click("新建值守");
    await click("网络与入侵");
    await click("防火墙与 SYN");
    await act(async () => { useExtremeStore.setState({ sessionId: "new-session" }); });
    await act(async () => old());
    expect(document.body.textContent).not.toContain("当前 SSH 账号可读取此日志");
    expect(find("开启值守 · 1")?.disabled).toBe(true);
    expect(securityApi.watch).not.toHaveBeenCalled();
  });

  it("普通讨论、否定与粘贴片段不会被识别为开启请求", () => {
    for (const text of ["请解释安全值守", "我不想开启安全值守", "安全中心", "日志：开启安全值守", "开启安全值守\\n示例", "开启安全值守有什么风险"])
      expect(wantsWatch(text), text).toBe(false);
    expect(wantsWatch("请开启安全值守")).toBe(true);
  });

  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18n.changeLanguage("zh-CN");
    data = { watches: [{ ...source, lastRead: Date.now() }], incidents: [], model: null, mail: null, history: [] };
    vi.spyOn(securityApi, "databaseTargets").mockResolvedValue([]);
    vi.spyOn(securityApi, "inspectDatabase").mockResolvedValue({ at: Date.now(), values: {} });
    vi.spyOn(securityApi, "watchDatabase").mockResolvedValue({ id: "db1" });
    vi.spyOn(securityApi, "snapshot").mockImplementation(async () => structuredClone(data));
    vi.spyOn(securityApi, "action").mockImplementation(async (id, action) => {
      if (action === "pause") data.watches.find((w) => w.id === id)!.enabled = 0;
    });
    vi.spyOn(securityApi, "inspect").mockResolvedValue({ gap: "", invalid: 0, events: [] });
    vi.spyOn(securityApi, "watch").mockResolvedValue({ id: "new" });
    vi.spyOn(securityApi, "logPaths").mockResolvedValue({
      paths: ["/var/log/kern.log", "/var/log/audit/audit.log", "/var/log/nginx/access.log", source.path, "/var/log/modsec_audit.log"], issues: {},
    });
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

  it("点列表任务进入详情，检查一次不改订阅，暂停后保持详情，移除要确认", async () => {
    await open();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    await act(async () => document.querySelector<HTMLButtonElement>('li button')!.click());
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

  it("预览邮件不投递，只有确认后才向已保存的收件人发送测试邮件", async () => {
    data.channels = [{ id: "mail", name: "SMTP", enabled: 1, kind: "smtp" }];
    data.mail = { host: "smtp.example.invalid", sender: "demo@example.invalid", recipient: "ops@example.invalid" };
    const preview = vi.spyOn(securityApi, "previewMail").mockResolvedValue({
      subject: "[OPS Works] 测试邮件", html: "<p>模拟数据</p>",
    });
    const send = vi.spyOn(securityApi, "mail").mockResolvedValue();
    await open();
    await click("通知渠道");
    await click("管理邮件");
    await click("预览测试邮件");
    expect(preview).toHaveBeenCalledWith(undefined);
    const frame = document.querySelector("iframe")!;
    expect(frame.getAttribute("sandbox")).toBe("");
    expect(frame.getAttribute("srcdoc")).toContain("模拟数据");
    expect(send).not.toHaveBeenCalled();
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[aria-label="关闭"]')!.click());
    await click("发送测试邮件");
    expect(send).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("ops@example.invalid");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[data-autofocus]')!.click());
    expect(send).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledWith("test");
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

  it("安全中心普通线性图标跟随文字颜色，品牌图标保留原图，均不带底板", async () => {
    data.watches = (["auth", "nginx", "docker", "kubernetes", "firewall", "waf"] as const)
      .map((kind, index) => ({ ...source, source: kind, id: String(index), path: kind + ":demo" }));
    await open();
    const icons = Array.from(document.querySelectorAll<HTMLElement>("[data-security-icon]"));
    expect(icons.length).toBeGreaterThanOrEqual(10);
    for (const icon of icons) {
      expect(icon.className).not.toMatch(/bg-|rounded/);
      const svg = icon.querySelector("svg")!;
      expect(svg).toBeTruthy();
      if (["docker", "nginx", "kubernetes"].includes(icon.dataset.securityIcon!)) {
        expect(svg.innerHTML).toContain("fill=");
      } else {
        expect(icon.className).toContain("text-current");
        expect(svg.getAttribute("stroke")).toBe("currentColor");
        expect(svg.getAttribute("fill")).toBe("none");
        expect(svg.innerHTML).not.toMatch(/gradient/i);
      }
    }
  });

  it("事件列表和详情都隐藏占位目标，返回原筛选，次要处置在更多菜单中", async () => {
    const seen = Date.now();
    data.incidents = [{ id: "incident-1", status: "open", severity: 3, signal: "ssh_failure",
      serverId: "s", watchId: "w", firstSeen: seen, lastSeen: seen, count: 1, basis: "unverified",
      site: "", route: "other", ip: "192.0.2.1", mutedUntil: 0, assessment: "", aiState: "", baseline: 0,
      evidence: [{ at: seen, slot: Math.floor(seen / 60000) * 60, total: 1, reference: "a1" }], delivery: "merged SMTP" }];
    await open();
    await act(async () => document.querySelectorAll<HTMLButtonElement>('[role="tab"]')[1].click());
    const search = document.querySelector<HTMLInputElement>('input[aria-label="搜索 IP、站点或事件编号"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search, "192.0.2");
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(document.querySelector("li")?.textContent).not.toContain("other");
    const scroll = document.querySelector<HTMLElement>('[role="tabpanel"]')!;
    scroll.scrollTop = 120;
    await act(async () => document.querySelector<HTMLButtonElement>("li button")!.click());
    expect(scroll.scrollTop).toBe(0);
    expect(document.querySelector("nav")?.textContent).toBe("安全中心安全事件事件详情");
    expect(document.querySelector("article")?.textContent).not.toContain("other");
    expect(document.querySelector("article")?.textContent).not.toContain("样本不足");
    expect(document.querySelector("article header")?.nextElementSibling?.textContent).not.toContain("–");
    expect(document.querySelector("article details")?.hasAttribute("open")).toBe(false);
    expect(find("复制 IP")).toBeTruthy();
    expect(find("关闭事件")).toBeUndefined();
    await click("更多操作");
    expect(find("标记为误报")).toBeTruthy();
    await click("静默 1 小时");
    expect(securityApi.action).toHaveBeenCalledWith("incident-1", "mute");
    await click("返回事件列表");
    expect(document.querySelector<HTMLInputElement>('input[aria-label="搜索 IP、站点或事件编号"]')?.value).toBe("192.0.2");
    expect(scroll.scrollTop).toBe(120);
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
    expect(document.querySelector("nav")?.textContent).toBe("安全中心值守详情事件详情");
    expect(document.body.textContent).not.toContain("返回值守详情");
    const preview = vi.spyOn(securityApi, "previewMail").mockResolvedValue({
      subject: "[OPS Works] P2 · 重要 · SSH 认证失败", html: "<p>事件编号 e</p>",
    });
    await click("通知预览");
    expect(preview).toHaveBeenCalledWith("e");
    expect(document.querySelector("iframe")?.getAttribute("srcdoc")).toContain("事件编号 e");
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[aria-label="关闭"]')!.click());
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
    expect(document.querySelector('aside')?.textContent).toBe('安全中心2');
    expect(document.body.textContent).toContain('/var/log/secure');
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
