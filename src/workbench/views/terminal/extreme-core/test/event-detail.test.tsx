import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Incident } from "@/api/security-center";
import { i18n } from "@/i18n";
import { EventDetail } from "../security/EventDetail";
import { EventLocation } from "../security/EventLocation";
import { Assessment, incidentSeries } from "../security/EventStatistics";
import { locateEventIp } from "../security/event-location";
import type { SecurityCenterState } from "../security/use-security";
import v4 from "../security/event-ipv4.bin?url&inline";
import v6 from "../security/event-ipv6.bin?url&inline";

let root: Root;
const initial = i18n.language;
const load = vi.fn(async (url: string) => {
  const data = url.includes("ipv6") ? v6 : v4;
  const base64 = data.split(",")[1];
  return new Response(Uint8Array.from(atob(base64), ch => ch.charCodeAt(0)));
});

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("fetch", load);
  await i18n.changeLanguage("zh-CN");
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(async () => {
  act(() => root.unmount());
  document.body.replaceChildren();
  await i18n.changeLanguage(initial);
  vi.unstubAllGlobals();
  load.mockClear();
});

it("内网、保留、无效地址不请求定位数据", async () => {
  for (const ip of ["10.2.3.4", "172.20.0.1", "192.168.1.2", "::1", "::ffff:127.0.0.1", "fe80::2", "fd00:12::5"])
    expect(await locateEventIp(ip, "zh-CN")).toEqual({ kind: "private" });
  for (const ip of ["203.0.113.5", "2001:db8::1"])
    expect(await locateEventIp(ip, "zh-CN")).toEqual({ kind: "reserved" });
  for (const ip of ["999.0.0.0", "01.1.1.1", "https://example.com", "::a::b"])
    expect(await locateEventIp(ip, "zh-CN")).toEqual({ kind: "invalid" });
  expect(load).not.toHaveBeenCalled();
});

it("离线库加载失败有提示，重新查询可以恢复，切换地址后忽略旧响应", async () => {
  load.mockRejectedValueOnce(new Error("asset missing"));
  expect(await locateEventIp("8.8.8.8", "en")).toEqual({ kind: "unavailable" });
  let complete!: () => void;
  const realLoad = load.getMockImplementation()!;
  load.mockImplementationOnce(url => new Promise(resolve => { complete = () => resolve(realLoad(url)); }));
  await act(async () => root.render(<EventLocation ip="8.8.8.8"/>));
  await act(async () => root.render(<EventLocation ip="192.168.1.1"/>));
  await act(async () => {
    complete();
    expect(await locateEventIp("::ffff:8.8.8.8", "en")).toMatchObject({ place: "United States · California · Mountain View" });
  });
  expect(document.body.textContent).toContain("本地或内网地址");
  expect(await locateEventIp("8.8.8.8", "zh-CN")).toMatchObject({ place: "美国 · 加利福尼亚州 · 山景城" });
  expect(await locateEventIp("2001:200::1", "en")).toMatchObject({ place: "Japan · Tokyo" });
  for (const [url] of load.mock.calls) {
    expect(url).toMatch(/event-ipv[46]\.bin/);
    expect(url).not.toMatch(/8\.8\.8\.8|2001:|https?:/);
  }
});

const time = 1797751200;
const evidence = [
  { at: time * 1000, slot: time, total: 2, reference: "ref1" },
  { at: time * 1000 + 1000, slot: time, total: 5, reference: "ref2" },
  { at: time * 1000 + 60000, slot: time + 60, total: 4, reference: "ref3" },
  { at: time * 1000 + 120000, slot: time + 120, total: 3, reference: "ref4" },
];

it("详情页按时段取最新累计值，保留证据、历史对比和来源核实状态", async () => {
  expect(incidentSeries(evidence.slice().reverse()).map(row => row.count)).toEqual([5, 4, 3]);
  const center = { data: { watches: [] } } as unknown as SecurityCenterState;
  const item: Incident = { id: "i", serverId: "s", watchId: "w", status: "open", count: 12, baseline: 2,
    severity: 2, signal: "ssh_failure", evidence, firstSeen: evidence[0].at, lastSeen: evidence[3].at, mutedUntil: 0,
    ip: "10.10.0.1", basis: "unverified", site: "", route: "other", aiState: "done", delivery: "",
    assessment: 'model · "ssh_failure"\nE1\n\n依据：原始依据\n未知影响：需人工核对' };
  const render = async (entry: Incident) => act(async () =>
    root.render(<EventDetail item={entry} center={center} serverName="demo" onChat={vi.fn()} />));
  await render(item);
  const stats = document.querySelector('[aria-label="事件统计"]')!;
  expect(stats.querySelectorAll('[role="img"]')).toHaveLength(3);
  expect(stats.textContent).toContain("峰值 5 次");
  expect(stats.textContent).toContain("至少 12 次");
  expect(stats.textContent).toContain("近期同类事件均值");
  expect(document.querySelectorAll("details li")).toHaveLength(4);
  expect(document.body.textContent).toContain("来源未经核实");
  expect(document.body.textContent).toContain("原始依据");
  await render({ ...item, evidence: evidence.slice(0, 1), ip: "" });
  expect(document.body.textContent).not.toContain("IP 归属地");
  expect(document.querySelector('[aria-label="事件统计"] figure')).toBeNull();
  await render({ ...item, evidence: [], baseline: 0 });
  expect(document.querySelector('[aria-label="事件统计"]')).toBeNull();
  expect(document.body.textContent).toContain("至少 12 次");
});

it("补充统计生成对比图，不识别的历史文本原样保留", async () => {
  const text = 'm · "ssh_failure"\nE1 · E2 same_source [{"signal":"port_scan","groups":2,"countLowerBound":40}]\n\n依据：测试';
  await act(async () => root.render(<Assessment text={text} signal="ssh_failure" />));
  expect(document.querySelector("figure")?.textContent).toContain("至少 40 次");
  expect(document.body.textContent).toContain("测试");
  const original = text.replace("40", "null");
  await act(async () => root.render(<Assessment text={original} signal="ssh_failure" />));
  expect(document.body.textContent).toBe(original);
});

