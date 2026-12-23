import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { native } from "./bridge";
import { selectSegment, syncSegments, TerminalSegments } from "./segments";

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
