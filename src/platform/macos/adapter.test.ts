import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { pickRows } from "./pickers";
import { deliver, macMenu, menuEvent, native, nativeReady } from "./bridge";
import { watchLayout } from "./layout";
import { fileKey, mayPreview } from "./files";
import { updateMonitor } from "./monitor";
import { useMonitorStore } from "@/stores/monitor-store";
import { useSessionStore } from "@/stores/session-store";
import { pushOverlayLayer, popOverlayLayer } from "@/components/ui/overlay";
import { simpleMenu } from "./controls";

vi.mock("@tauri-apps/api/core", async (original) => ({
  ...(await original<typeof import("@tauri-apps/api/core")>()),
  isTauri: () => true,
  invoke: vi.fn(async () => true),
}));

function platform(name: string) {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue(name);
  document.documentElement.dataset.opsMac = "ready";
}
afterEach(() => {
  delete document.documentElement.dataset.opsMac;
  vi.restoreAllMocks();
  vi.clearAllMocks();
});
describe("native UI isolation", () => {
  it("routes task submenus to AppKit and preserves the active output preference", async () => {
    platform("Macintosh");
    const { openDesktopMenu } = await import("@/desktop-menu/bridge");
    const choose = vi.fn();
    await openDesktopMenu([
      { label: "输出偏好", children: [{ label: "自动", hint: "✓", onSelect: choose }] },
      { label: "删除对话", danger: true },
    ], { x: 20, y: 30 });
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("mac_ui", expect.objectContaining({
      payload: expect.objectContaining({ kind: "context", rows: [
        expect.objectContaining({ children: [expect.objectContaining({ checked: true, reason: undefined })] }),
        expect.objectContaining({ danger: true }),
      ] }),
    }));
    const { payload } = vi.mocked(invoke).mock.calls[0][1] as { payload: { token: string } };
    menuEvent(`context:${payload.token}:2`);
    expect(choose).toHaveBeenCalledTimes(1);
  });
  it("only places glass under a docked tools pane", async () => {
    platform("Macintosh");
    const pane = document.body.appendChild(document.createElement("aside"));
    pane.dataset.extremeRightPane = "";
    pane.dataset.paneView = "split";
    pane.style.visibility = "visible";
    vi.spyOn(pane, "offsetWidth", "get").mockReturnValue(360);
    const stop = watchLayout();
    const hasTools = async () => {
      await new Promise(resolve => setTimeout(resolve, 20));
      const updates = vi.mocked(invoke).mock.calls.map(([, args]) =>
        (args as { payload: { kind: string; frames: Record<string, number[]> } }).payload
      ).filter(p => p.kind === "frames");
      return Boolean(updates[updates.length - 1]?.frames.tools);
    };
    try {
      expect(await hasTools()).toBe(true);
      pane.dataset.paneView = "expanded";
      expect(await hasTools()).toBe(false);
      pane.dataset.paneView = "split";
      expect(await hasTools()).toBe(true);
      pane.dataset.paneOverlay = "true";
      expect(await hasTools()).toBe(false);
    } finally {
      stop();
      pane.remove();
    }
  });
  it("never invokes the Apple bridge on Windows, even with a stray data attribute", async () => {
    platform("Windows NT 10.0; Win64");
    expect(nativeReady()).toBe(false);
    expect(await native("state")).toBe(false);
    expect(invoke).not.toHaveBeenCalled();
  });
  it("leaves Space and Cmd+C/V to text inputs and nested editable descendants", () => {
    platform("Macintosh");
    const host = document.createElement("div");
    host.innerHTML = '<input><textarea></textarea><div contenteditable="true"><span></span></div><div contenteditable="plaintext-only"></div>';
    const preventDefault = vi.fn();
    for (const target of host.querySelectorAll("*")) for (const key of [" ", "c", "v"]) {
      const event = { target, key, metaKey: key !== " ", nativeEvent: {}, preventDefault } as unknown as Parameters<typeof fileKey>[0];
      expect(fileKey(event, {} as Parameters<typeof fileKey>[1], "session", vi.fn(), "/", () => false)).toBe(false);
    }
    expect(preventDefault).not.toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalled();
  });
  it("clears pointer state when the rail loses the pointer or window focus", async () => {
    platform("Macintosh");
    const nav = document.body.appendChild(document.createElement("nav"));
    nav.dataset.macRail = "";
    nav.style.visibility = "visible";
    const button = nav.appendChild(document.createElement("button"));
    button.dataset.macItem = "home";
    vi.spyOn(nav, "offsetWidth", "get").mockReturnValue(52);
    vi.spyOn(document, "elementFromPoint").mockReturnValue(button);
    const stop = watchLayout();
    async function check(target: EventTarget, type: string, hover: boolean, pressed: boolean) {
      target.dispatchEvent(new Event(type, { bubbles: true }));
      await new Promise(requestAnimationFrame);
      const calls = vi.mocked(invoke).mock.calls.map(([, args]) =>
        (args as { payload: { kind: string; items: unknown[] } }).payload).filter(p => p.kind === "rail");
      expect(calls[calls.length - 1]?.items[0]).toMatchObject({ hover, pressed });
    }
    try {
      await check(button, "pointerdown", true, true);
      await check(nav, "pointerleave", false, false);
      await check(button, "pointerover", true, false);
      await check(window, "blur", false, false);
    } finally {
      stop();
      nav.remove();
    }
  });
  it("sends descriptions, warnings and menu state to AppKit without React nodes", () => {
    platform("Macintosh");
    const button = document.createElement("button");
    expect(simpleMenu(button, [
      {value:"a",label:"A",description:"scope",icon:"moon"},
      {value:"b",label:"B",tone:"danger",disabled:true,separatorBefore:true},
    ], "a", vi.fn(), vi.fn())).toBe(true);
    expect(invoke).toHaveBeenCalledWith("mac_ui", {payload:expect.objectContaining({kind:"context", rows:[
      expect.objectContaining({subtitle:"scope",checked:true}),
      expect.objectContaining({separator:true}),
      expect.objectContaining({disabled:true, danger:true, symbol:"exclamationmark.triangle"}),
    ]})});
  });
  it("ignores delayed native picker actions for unmounted controls", async () => {
    platform("Macintosh");
    const choose = vi.fn();
    const anchor = document.createElement("button");
    document.body.append(anchor);
    expect(pickRows(anchor, "Find", [{label:"Model",select:choose}], [])).toBe(true);
    const args = vi.mocked(invoke).mock.calls[0][1] as {payload:{token:string}};
    anchor.remove();
    deliver(args.payload.token + ":0");
    await Promise.resolve();
    expect(choose).not.toHaveBeenCalled();
  });
  it("delivers a native menu selection once and never dispatches disabled actions", async () => {
    platform("Macintosh");
    const pick = vi.fn();
    for (const disabled of [true, false]) {
      await macMenu([{ label: "A", disabled, onSelect: pick }], { x: 0, y: 0 });
      const call = vi.mocked(invoke).mock.calls.slice(-1)[0]?.[1] as { payload: { rows: { id: string }[] } };
      const key = "context:" + call.payload.rows[0].id;
      menuEvent(key);
      menuEvent(key);
      expect(pick).toHaveBeenCalledTimes(disabled ? 0 : 1);
    }
  });
  it("retains menu actions until dismissal and ignores late picks after cancellation", async () => {
    platform("Macintosh");
    const pick = vi.fn();
    vi.useFakeTimers();
    try {
      for (const cancel of [true, false]) {
        await macMenu([{ label: "A", onSelect: pick }], { x: 1, y: 2 });
        const args = vi.mocked(invoke).mock.calls.slice(-1)[0][1] as { payload: { token: string } };
        vi.advanceTimersByTime(125_000);
        if (cancel) menuEvent("contextEnd:" + args.payload.token);
        menuEvent("context:" + args.payload.token + ":1");
        expect(pick).toHaveBeenCalledTimes(cancel ? 0 : 1);
      }
    } finally {
      vi.useRealTimers();
    }
  });
  it("keeps native rail icons for dropdowns and dims them behind modal scrims", async () => {
    platform("Macintosh");
    const nav = document.createElement("nav");
    nav.dataset.macRail = "";
    nav.style.visibility = "visible";
    nav.innerHTML = '<button data-mac-item="home" aria-current="page"></button>';
    document.body.append(nav);
    vi.spyOn(nav, "offsetWidth", "get").mockReturnValue(52);
    const hit = vi.spyOn(document, "elementFromPoint").mockReturnValue(nav.firstElementChild);
    const scrim = document.createElement("div");
    scrim.innerHTML = '<div role="dialog" aria-modal="true"></div>';
    const tick = () => new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
    pushOverlayLayer("select", 1);
    const stop = watchLayout(vi.fn());
    try {
      await tick();
      expect(document.documentElement.dataset.macRail).toBe("on");
      hit.mockReturnValue(scrim);
      document.body.append(scrim);
      await tick();
      expect(invoke).toHaveBeenCalledWith("mac_ui", { payload: { kind: "rail",
        items: [expect.objectContaining({ symbol: "house", dimmed: true, obscured: false })] } });
      hit.mockReturnValue(scrim.firstElementChild);
      window.dispatchEvent(new Event("resize"));
      await tick();
      expect(invoke).toHaveBeenCalledWith("mac_ui", { payload: { kind: "rail",
        items: [expect.objectContaining({ obscured: true })] } });
    } finally {
      popOverlayLayer("select");
      stop();
      nav.remove();
      scrim.remove();
    }
  });
  it("ignores streaming descendants while tracking navigation and portal changes", async () => {
    platform("Macintosh");
    const host = document.createElement("div");
    host.className = "app-shell";
    host.innerHTML = `<div class="extreme-core">
      <nav data-mac-rail><button data-mac-item="collapse" aria-expanded="true"></button></nav>
      <div class="extreme-core-chat-content"><article></article></div>
      <aside data-extreme-right-pane><pre></pre></aside></div>`;
    document.body.append(host);
    const nav = host.querySelector("nav")!;
    nav.style.visibility = "visible";
    vi.spyOn(document, "elementFromPoint").mockReturnValue(nav.querySelector("button"));
    vi.spyOn(nav, "offsetWidth", "get").mockReturnValue(52);
    const tick = () => new Promise((resolve) => setTimeout(resolve, 10));
    const measured = vi.fn();
    const stop = watchLayout(measured);
    const dialog = document.createElement("dialog");
    try {
      await tick();
      expect(measured).toHaveBeenCalledWith(true);
      measured.mockClear();
      for (const target of host.querySelectorAll("article, pre")) {
        for (let i = 0; i < 100; i++) target.append(document.createElement("div"));
        target.dispatchEvent(new Event("transitionend", { bubbles: true }));
      }
      await tick();
      expect(measured).not.toHaveBeenCalled();
      nav.querySelector("button")!.remove();
      await tick();
      expect(measured).toHaveBeenCalledWith(false);
      measured.mockClear();
      document.body.append(dialog);
      await tick();
      expect(measured).toHaveBeenCalled();
    } finally {
      stop();
      dialog.remove();
      host.remove();
    }
  });
  it("reads existing stores, deduplicates session IDs by server and does not poll SSH", async () => {
    platform("Macintosh");
    const original = useSessionStore.getState().sessions;
    const session = { title: "Test", serverId: "server-id", status: "connected" as const };
    const refresh = vi.spyOn(useMonitorStore.getState(), "refresh");
    useSessionStore.setState({
      sessions: {
        one: { ...session, sessionId: "one", tabId: "one" },
        two: { ...session, sessionId: "two", tabId: "two" },
      },
    });
    try {
      await updateMonitor(false);
      expect(refresh).not.toHaveBeenCalled();
      expect(invoke).toHaveBeenCalledTimes(1);
      const data = vi.mocked(invoke).mock.calls[0][1] as { payload: { rows: string[] } };
      expect(data.payload.rows[0]).toBe("Connected servers  1");
      expect(data.payload.rows[2].trim()).toBe("No data");
    } finally {
      useSessionStore.setState({ sessions: original });
    }
  });
});
describe("Quick Look allowlist", () => {
  const file = { name: "report.pdf", path: "/reports/report.pdf", kind: "file", size: 128, hidden: false };
  it("allows a small regular document", () => expect(mayPreview(file)).toBe(true));
  it.each([
    "/.ssh/a.txt",
    "/etc/hosts.txt",
    "/reports/id_rsa.txt",
    "/reports/credentials.csv",
    "/server/secret.txt",
    "/logs/.env.txt",
    "/private/key.pdf",
  ])("rejects %s before reading", (path) => expect(mayPreview({ ...file, path })).toBe(false));
  it("does not follow links or read a partial large document", () => {
    expect(mayPreview({ ...file, kind: "symlink" })).toBe(false);
    expect(mayPreview({ ...file, size: 9 * 1024 * 1024 })).toBe(false);
  });
});
