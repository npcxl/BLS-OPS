import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Tooltip } from "@/components/ui/tooltip";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  document.documentElement.dataset.opsMac = "ready";
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Macintosh");
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  delete document.documentElement.dataset.opsMac;
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function hover(label: ReactNode) {
  const enter = vi.fn();
  act(() => root.render(<Tooltip label={label}><button onPointerEnter={enter} /></Tooltip>));
  const button = host.querySelector("button")!;
  act(() => {
    button.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }));
    vi.advanceTimersByTime(500);
  });
  expect(enter).toHaveBeenCalledOnce();
  return button;
}

it("delegates macOS hover to WebKit without opening a second tooltip", () => {
  expect(hover("收起侧栏").title).toBe("收起侧栏");
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  expect(hover("Show Sidebar").title).toBe("Show Sidebar");
});

it("keeps rich task previews in the existing portal", () => {
  expect(hover(<strong>Preview</strong>).title).toBe("");
  expect(document.querySelector('[role="tooltip"] strong')?.textContent).toBe("Preview");
});

it("leaves Windows hover unchanged", () => {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Windows NT");
  expect(hover("Settings").title).toBe("");
  expect(document.querySelector('[role="tooltip"]')?.textContent).toBe("Settings");
});
