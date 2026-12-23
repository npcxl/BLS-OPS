import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useSimpleSheet } from "./controls";
import { useNativeSearch, searchEvent } from "./search";
import { native, request } from "./bridge";
import { prepareNavigation } from "./navigation";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";

vi.mock("./bridge", async original => ({
  ...(await original<typeof import("./bridge")>()),
  nativeReady: () => true,
  request: vi.fn(),
  native: vi.fn(async () => true),
}));

const host = document.createElement("div");
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("opens one sheet per cycle across StrictMode, label changes and fresh callbacks", async () => {
  let finish!: (answer: string) => void;
  const confirm = vi.mocked(request).mockImplementation(() => new Promise<string>(resolve => { finish = resolve; }));
  const submit = vi.fn();
  function Sheet({ title }: { title: string }) {
    useSimpleSheet({ enabled: !!title, title, description: title, confirm: "OK", cancel: "Cancel",
      submit: () => submit(title), close: vi.fn() });
    return null;
  }
  const show = (title: string) => act(async () => root.render(<StrictMode><Sheet title={title} /></StrictMode>));
  await show("first");
  await show("second");
  expect(confirm).toHaveBeenCalledWith("alert", expect.objectContaining({ title: "first" }), expect.any(AbortSignal));
  await vi.waitFor(() => expect(confirm).toHaveBeenCalledTimes(1));
  await act(async () => finish("ok"));
  expect(submit).toHaveBeenCalledWith("second");
  await show("");
  await show("third");
  await vi.waitFor(() => expect(confirm).toHaveBeenCalledTimes(2));
  await show("");
  await act(async () => finish("ok"));
  expect(submit).toHaveBeenCalledTimes(1);
});

it("debounces search and rejects stale revisions and previous window actions", async () => {
  vi.useFakeTimers();
  const close = vi.fn(), select = vi.fn();
  function Search() {
    useNativeSearch(true, close, term => [{ id: "task:1", title: term, category: "Task", onSelect: select }]);
    return null;
  }
  await act(async () => root.render(<Search />));
  const { token } = vi.mocked(native).mock.calls[0][1] as { token: string };
  searchEvent("dismiss:obsolete");
  searchEvent("pick:obsolete:task:1");
  searchEvent("query:" + token + ":1:s");
  searchEvent("query:" + token + ":3:主机:abc");
  searchEvent("query:" + token + ":2:主");
  await vi.advanceTimersByTimeAsync(60);
  expect(native).toHaveBeenCalledTimes(2);
  expect(native).toHaveBeenLastCalledWith("results", expect.objectContaining({ token, revision: 3, query: "主机:abc" }));
  expect(close).not.toHaveBeenCalled();
  searchEvent("pick:" + token + ":task:1");
  searchEvent("dismiss:" + token);
  expect(select).toHaveBeenCalledTimes(1);
  expect(close).toHaveBeenCalledTimes(1);
});

it("closes transient search and history but protects an actual modal", () => {
  const saved = useExtremeStore.getState(), ops = useWorkbenchStore.getState();
  const dialog = document.body.appendChild(document.createElement("div"));
  try {
    useExtremeStore.setState({ chatSearchOpen: true, historyOpen: true });
    useWorkbenchStore.setState({ commandPaletteOpen: true });
    dialog.setAttribute("aria-modal", "true");
    expect(prepareNavigation("ops")).toBe(false);
    expect(useExtremeStore.getState().chatSearchOpen).toBe(true);
    dialog.dataset.toolbarTransient = "";
    expect(prepareNavigation("settings")).toBe(true);
    expect(useExtremeStore.getState().chatSearchOpen).toBe(false);
    expect(useExtremeStore.getState().historyOpen).toBe(false);
    expect(useWorkbenchStore.getState().commandPaletteOpen).toBe(false);
  } finally {
    dialog.remove();
    useExtremeStore.setState(saved);
    useWorkbenchStore.setState(ops);
  }
});
