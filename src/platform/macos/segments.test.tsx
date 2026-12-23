import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { native } from "./bridge";
import { MacSegmentedControl, MacSegmentGroup } from "@/components/ui/mac-controls";
import { NativeSegments, selectSegment, syncSegments, TerminalSegments } from "./segments";

vi.mock("./bridge", () => ({
  nativeReady: () => true, onMac: () => true, native: vi.fn(async () => true),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("dispatches terminal selection once and ignores stale or covered segments", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const select = vi.fn();
  function Switch() {
    return <TerminalSegments labels={["输出", "终端"]} label="终端内容" onChange={select} value="output">
      <div role="tablist" />
    </TerminalSegments>;
  }
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, 132, 28));
    const hit = vi.spyOn(document, "elementFromPoint").mockImplementation(() => host.querySelector("[data-terminal-switch-slot]"));
    await act(async () => root.render(<Switch />));
    expect(host.querySelector('[role="tablist"]')).toBeNull();
    const [kind, data] = vi.mocked(native).mock.calls[0];
    expect(kind).toBe("segments");
    expect(data).toMatchObject({ labels: ["输出", "终端"], selected: 0 });
    const token = String(data?.token);
    selectSegment("old", "1");
    selectSegment(token, "1");
    hit.mockReturnValue(document.body);
    await act(async () => syncSegments());
    selectSegment(token, "1");
    expect(host.querySelector('[role="tablist"]')).not.toBeNull();
    expect(select).toHaveBeenCalledWith("manual");
    expect(select).toHaveBeenCalledOnce();
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("hosts multiple independent AppKit segment slots with small size and disabled segments", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.mocked(native).mockClear();
  const first = vi.fn();
  const second = vi.fn();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(12, 24, 180, 28));
    const hit = vi.spyOn(document, "elementFromPoint").mockReturnValue(null);
    await act(async () =>
      root.render(
        <>
          <NativeSegments label="Filter" labels={["全部", "进行中", "已完成"]} selected={0} small disabled={[false, true, false]} onSelect={first}>
            <div data-first />
          </NativeSegments>
          <NativeSegments label="Mode" labels={["A", "B"]} selected={1} onSelect={second}>
            <div data-second />
          </NativeSegments>
        </>,
      ),
    );
    const slots = host.querySelectorAll("[data-mac-segment-slot]");
    let idx = 0;
    hit.mockImplementation(() => slots[Math.floor(idx++ / 6)] ?? null);
    await act(async () => syncSegments());
    const calls = vi.mocked(native).mock.calls.filter(([kind, payload]) => kind === "segments" && Boolean((payload as { labels?: string[] })?.labels));
    expect(calls.length).toBe(2);
    const tokenA = String((calls[0][1] as { token: string }).token);
    const tokenB = String((calls[1][1] as { token: string }).token);
    expect(tokenA).not.toBe(tokenB);
    expect(calls[0][1]).toMatchObject({ labels: ["全部", "进行中", "已完成"], selected: 0, small: true, disabled: [false, true, false] });
    idx = 0;
    selectSegment(tokenA, "2");
    expect(first).toHaveBeenCalledWith(2);
    expect(second).not.toHaveBeenCalled();
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("wires fullWidth JSX MacSegmentedControl and MacSegmentGroup onto AppKit", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.mocked(native).mockClear();
  const pickModel = vi.fn();
  const pickFilter = vi.fn();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(12, 24, 360, 40));
    const hit = vi.spyOn(document, "elementFromPoint").mockReturnValue(null);
    await act(async () =>
      root.render(
        <>
          <MacSegmentedControl
            fullWidth
            value="saved"
            aria-label="模型分类"
            onChange={pickModel}
            options={[
              { value: "saved", label: <span>已接入<span>1</span></span>, nativeLabel: "已接入 1" },
              { value: "preset", label: <span>预设<span>16</span></span>, nativeLabel: "预设 16" },
              { value: "free", label: <span>当前免费<span>24</span></span>, nativeLabel: "当前免费 24" },
            ]}
          />
          <MacSegmentGroup value="all">
            <button type="button" aria-pressed onClick={() => pickFilter("all")}><span>全部</span><span>5</span></button>
            <button type="button" aria-pressed={false} onClick={() => pickFilter("run")}><span>运行中</span><span>2</span></button>
          </MacSegmentGroup>
        </>,
      ),
    );
    const slots = host.querySelectorAll("[data-mac-segment-slot]");
    let idx = 0;
    hit.mockImplementation(() => slots[Math.floor(idx++ / 6)] ?? null);
    await act(async () => syncSegments());
    const calls = vi.mocked(native).mock.calls.filter(([kind, payload]) => kind === "segments" && Boolean((payload as { labels?: string[] })?.labels));
    expect(calls.length).toBe(2);
    expect(calls[0][1]).toMatchObject({ fullWidth: true, labels: ["已接入 1", "预设 16", "当前免费 24"], selected: 0 });
    expect(calls[1][1]).toMatchObject({ small: true, labels: ["全部 5", "运行中 2"], selected: 0 });
    idx = 0;
    selectSegment(String((calls[0][1] as { token: string }).token), "2");
    idx = 6;
    selectSegment(String((calls[1][1] as { token: string }).token), "1");
    expect(pickModel).toHaveBeenCalledWith("free");
    expect(pickFilter).toHaveBeenCalledWith("run");
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});
