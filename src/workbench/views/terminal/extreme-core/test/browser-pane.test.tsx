import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import { BrowserPane } from "../BrowserPane";

const listeners = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/event", async (importOriginal) => ({
  ...await importOriginal<typeof import("@tauri-apps/api/event")>(),
  listen: async (name: string, receive: (event: { payload: unknown }) => void) => {
    listeners.set(name, receive);
    return () => { listeners.delete(name); };
  },
}));

it("keeps loading until a page event and resumes the same view after a tab switch", async () => {
  vi.useFakeTimers();
  const open = vi.spyOn(opsApi, "extremeBrowserOpen").mockResolvedValue(true);
  const navigate = vi.spyOn(opsApi, "extremeBrowserNavigate").mockResolvedValue(undefined);
  const bounds = vi.spyOn(opsApi, "extremeBrowserBounds").mockResolvedValue(undefined);
  const show = vi.spyOn(opsApi, "extremeBrowserShow").mockResolvedValue(undefined);
  const history = vi.spyOn(opsApi, "extremeBrowserHistoryState")
    .mockResolvedValue({ canGoBack: false, canGoForward: false });
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const onUrlChange = vi.fn();
  const render = (url: string | null, suspended = false) => act(async () => {
    root.render(<BrowserPane workspaceId="chat-a" url={url} suspended={suspended} onUrlChange={onUrlChange} />);
  });
  const frame = () => act(async () => { await vi.advanceTimersByTimeAsync(40); });
  const toolbar = () => holder.querySelector<HTMLElement>(".extreme-browser-toolbar")!;
  const navigation = () => Array.from(holder.querySelectorAll<HTMLButtonElement>(".extreme-browser-navigation button"));

  try {
    await render(null);
    const host = holder.querySelector(".extreme-browser > .relative")!;
    Object.defineProperty(host, "offsetParent", { value: holder });
    vi.spyOn(host, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 80, 240, 300));

    await render("https://example.com/");
    await frame();
    expect(open).toHaveBeenCalledTimes(1);
    expect(toolbar().dataset.busy).toBe("true");
    expect(navigation().slice(0, 2).map((button) => button.disabled)).toEqual([true, true]);

    history.mockResolvedValue({ canGoBack: true, canGoForward: false });
    const { session } = open.mock.calls[0][0];
    await act(async () => listeners.get("extreme-browser-load")?.({ payload: { session: "stale", loading: false } }));
    expect(toolbar().dataset.busy).toBe("true");
    await act(async () => listeners.get("extreme-browser-load")?.({ payload: { session, loading: false } }));
    expect(toolbar().dataset.busy).toBe("false");
    expect(navigation().slice(0, 2).map((button) => button.disabled)).toEqual([false, true]);

    await render("https://example.com/", true);
    expect(show).toHaveBeenLastCalledWith(false, session);
    await render("https://example.com/");
    await frame();
    expect(show).toHaveBeenLastCalledWith(true, session);
    expect(bounds).toHaveBeenCalled();
    expect(open).toHaveBeenCalledTimes(1);
    expect(navigate).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    holder.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
  }
});

it("keeps unsubmitted addresses separate when switching browser tabs without navigating", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const open = vi.spyOn(opsApi, "extremeBrowserOpen").mockResolvedValue(false);
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const drafts = new Map<string, string>();
  const show = (scope: string) => act(async () => {
    root.render(<BrowserPane key={scope} workspaceId={scope} drafts={drafts} url={null} onUrlChange={vi.fn()} />);
  });
  const address = () => holder.querySelector("input")!;
  const type = (text: string) => act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(address(), text);
    address().dispatchEvent(new Event("input", { bubbles: true }));
  });
  try {
    await show("a#browser:one");
    await type("first.example.test");
    await show("a#browser:two");
    expect(address().value).toBe("");
    await type("second.example.test");
    await show("a#browser:one");
    expect(address().value).toBe("first.example.test");
    expect(open).not.toHaveBeenCalled();
  } finally {
    act(() => root.unmount());
    holder.remove();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  }
});
