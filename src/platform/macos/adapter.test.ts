import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { macMenu, menuEvent, native, nativeReady } from "./bridge";
import { mayPreview } from "./files";
import { updateMonitor } from "./monitor";
import { useMonitorStore } from "@/stores/monitor-store";
import { useSessionStore } from "@/stores/session-store";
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
  it("never invokes the Apple bridge on Windows, even with a stray data attribute", async () => {
    platform("Windows NT 10.0; Win64");
    expect(nativeReady()).toBe(false);
    expect(await native("state")).toBe(false);
    expect(invoke).not.toHaveBeenCalled();
  });
  it("leaves permission descriptions and danger options in React", () => {
    platform("Macintosh");
    const button = document.createElement("button");
    for (const option of [{ description: "scope" }, { tone: "danger" as const }]) {
      expect(simpleMenu(button, [{ value: "a", label: "A", ...option }], "a", vi.fn(), vi.fn())).toBe(false);
    }
    expect(invoke).not.toHaveBeenCalled();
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
