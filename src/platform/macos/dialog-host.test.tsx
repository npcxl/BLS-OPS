import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DialogHost } from "./DialogHost";
import { native, onMac } from "./bridge";

vi.mock("./bridge", () => ({
  native: vi.fn(async () => true),
  onMac: vi.fn(() => true),
}));

let host: HTMLDivElement, root: ReturnType<typeof createRoot>;
const sheets = new Map<string, Document>();
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.mocked(onMac).mockReturnValue(true);
  vi.mocked(native).mockImplementation(async (kind, args) => {
    if (kind !== "webSheet") return true;
    const token = String(args?.token);
    if (args?.operation === "open") {
      const doc = document.implementation.createHTMLDocument("sheet");
      sheets.set(token,doc);
      const event = new CustomEvent("ops-sheet-open-" + token, { detail: { document:doc }, cancelable:true });
      window.dispatchEvent(event);
      return event.defaultPrevented;
    }
    if (args?.operation === "close") sheets.delete(token);
    return true;
  });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0,0,640,420));
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  sheets.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("presents a single AppKit sheet per layer and preserves the parent draft", async () => {
  const outer = vi.fn(), inner = vi.fn();
  const render = (nested: boolean) => act(async () => root.render(<StrictMode>
    <DialogHost dismiss={outer} className="overlay-scrim">
      <div role="dialog" aria-modal="true" aria-label="Edit">
        <input />
        {nested && <DialogHost dismiss={inner}>
          <div role="dialog" aria-modal="true" aria-label="More" />
        </DialogHost>}
      </div>
    </DialogHost>
  </StrictMode>));
  await render(false);
  expect(native).toHaveBeenCalledWith("webSheet",expect.objectContaining({
    operation:"present", title:"Edit", width:640, height:420,
  }));
  expect(sheets.size).toBe(1);
  const parent = Array.from(sheets.values())[0];
  const input = parent.querySelector("input")!;
  input.value = "draft";
  await render(true);
  expect(host.querySelector("dialog, input, .overlay-scrim")).toBeNull();
  expect(sheets.size).toBe(2);
  const child = Array.from(sheets.values())[1];
  const escape = (ime: boolean) => child.dispatchEvent(new KeyboardEvent("keydown", {
    key:"Escape", isComposing:ime, cancelable:true, bubbles:true,
  }));
  escape(true);
  expect(inner).not.toHaveBeenCalled();
  escape(false);
  expect(inner).toHaveBeenCalledTimes(1);
  expect(outer).not.toHaveBeenCalled();
  await render(false);
  expect(parent.querySelector("input")?.value).toBe("draft");
  await act(async () => root.render(null));
  expect(sheets.size).toBe(0);
});

it("fits a form to the current content and stops resizing after dismissal", async () => {
  let changed!: () => void;
  const disconnect = vi.fn();
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback: () => void) { changed = callback; }
    observe() {}
    disconnect = disconnect;
  });
  vi.stubGlobal("innerWidth", 480);
  await act(async () => root.render(<DialogHost fitContent dismiss={vi.fn()}>
    <div role="dialog" aria-label="Form" />
  </DialogHost>));
  const panel = Array.from(sheets.values())[0].querySelector<HTMLElement>('[role="dialog"]')!;
  expect(panel.dataset.opsSheet).toBe("form");
  expect(native).toHaveBeenCalledWith("webSheet", expect.objectContaining({
    operation: "present", width: 456, height: 420,
  }));
  vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 456, 250));
  changed();
  await vi.waitFor(() => expect(native).toHaveBeenCalledWith("webSheet", expect.objectContaining({
    operation: "resize", width: 456, height: 250,
  })));
  await act(async () => root.render(null));
  expect(disconnect).toHaveBeenCalled();
});

it("reports failure without showing an HTML dialog or scrim", async () => {
  vi.mocked(native).mockResolvedValueOnce(false);
  const dismiss = vi.fn();
  await act(async () => root.render(<DialogHost dismiss={dismiss} className="overlay-scrim">
    <div role="dialog" />
  </DialogHost>));
  expect(dismiss).toHaveBeenCalledOnce();
  expect(native).toHaveBeenCalledWith("toast", expect.anything());
  expect(host.querySelector("dialog, .overlay-scrim")).toBeNull();
});

it("keeps the existing Windows host and handlers", async () => {
  vi.mocked(onMac).mockReturnValue(false);
  const down = vi.fn();
  await act(async () => root.render(<DialogHost dismiss={vi.fn()} onMouseDown={down} className="overlay-scrim">
    <div role="dialog" />
  </DialogHost>));
  host.querySelector(".overlay-scrim")!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  expect(down).toHaveBeenCalledOnce();
  expect(native).not.toHaveBeenCalled();
});
