import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { native, nativeReady, onMac } from "./bridge";
import { PageTabs } from "@/workbench/page-layout";
import { MacSegmentedControl, MacSegmentGroup } from "@/components/ui/mac-controls";
import { NativeSegments, selectSegment, syncSegments, TerminalSegments } from "./segments";

vi.mock("./bridge", () => ({
  nativeReady: vi.fn(() => true), onMac: vi.fn(() => true), native: vi.fn(async () => true),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it("keeps TerminalSegments, MacSegmentedControl, MacSegmentGroup and PageTabs unified with Windows", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const pickModel = vi.fn();
  const pickFilter = vi.fn();
  const chooseTab = vi.fn();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () =>
      root.render(
        <>
          <TerminalSegments labels={["输出", "终端"]} label="终端内容" onChange={vi.fn()} value="output">
            <div role="tablist" data-terminal-tab />
          </TerminalSegments>
          <MacSegmentedControl
            fullWidth
            value="saved"
            aria-label="模型分类"
            onChange={pickModel}
            options={[
              { value: "saved", label: <span>已接入<span>1</span></span>, nativeLabel: "已接入 1" },
              { value: "preset", label: <span>预设<span>16</span></span>, nativeLabel: "预设 16" },
            ]}
          />
          <MacSegmentGroup value="all">
            <button type="button" data-filter="run" aria-pressed={false} onClick={() => pickFilter("run")}>运行中</button>
          </MacSegmentGroup>
          <PageTabs
            label="Scope"
            value="all"
            panelId="tasks"
            onChange={chooseTab}
            items={[{ id: "all", label: "All", count: 4 }, { id: "server", label: "Server" }]}
          />
        </>,
      ),
    );
    expect(host.querySelector("[data-mac-segment-slot]")).toBeNull();
    expect(host.querySelector("[data-terminal-switch-slot]")).toBeNull();
    expect(host.querySelector("[data-terminal-tab]")).not.toBeNull();
    expect(native).not.toHaveBeenCalled();

    host.querySelectorAll<HTMLButtonElement>('[role="radio"]')[1].click();
    expect(pickModel).toHaveBeenCalledExactlyOnceWith("preset");

    host.querySelector<HTMLButtonElement>('[data-filter="run"]')!.click();
    expect(pickFilter).toHaveBeenCalledExactlyOnceWith("run");

    host.querySelectorAll<HTMLButtonElement>('[role="tab"]')[1].click();
    expect(chooseTab).toHaveBeenCalledExactlyOnceWith("server");
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});

it("keeps the NativeSegments bridge working for independent AppKit slots", async () => {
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
          <NativeSegments label="Filter" labels={["全部", "进行中", "已完成"]} selected={0} disabled={[false, true, false]} onSelect={first}>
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
    expect(calls[0][1]).toMatchObject({ labels: ["全部", "进行中", "已完成"], selected: 0, disabled: [false, true, false] });
    idx = 0;
    selectSegment(tokenA, "2");
    expect(first).toHaveBeenCalledWith(2);
    expect(second).not.toHaveBeenCalled();
  } finally {
    vi.mocked(nativeReady).mockReturnValue(true);
    vi.mocked(onMac).mockReturnValue(true);
    act(() => root.unmount());
    host.remove();
  }
});
