import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { PaneTabBar } from "../pane-tab-bar";

it("reveals the selected tab using the scroll strip's viewport coordinates", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    await act(async () => root.render(<PaneTabBar tabs={[{ id: "files", label: "Files" }, { id: "services", label: "Services" }]} value="files" onChange={() => {}} ariaLabel="Tabs" />));
    const strip = holder.querySelector<HTMLElement>('[role="tablist"]')!;
    const service = Array.from(holder.querySelectorAll<HTMLElement>('[role="tab"]'))[1];
    Object.defineProperty(strip, "clientWidth", { value: 200 });
    Object.defineProperty(strip, "scrollWidth", { value: 400 });
    vi.spyOn(strip, "getBoundingClientRect").mockReturnValue({ left: 300, right: 500 } as DOMRect);
    vi.spyOn(service, "getBoundingClientRect").mockReturnValue({ left: 460, right: 560 } as DOMRect);
    await act(async () => root.render(<PaneTabBar tabs={[{ id: "files", label: "Files" }, { id: "services", label: "Services" }]} value="services" onChange={() => {}} ariaLabel="Tabs" />));
    expect(strip.scrollLeft).toBeGreaterThanOrEqual(80);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.unstubAllGlobals();
  }
});
