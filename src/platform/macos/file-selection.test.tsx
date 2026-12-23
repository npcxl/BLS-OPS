import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { RemoteFileList } from "@/workbench/views/remote-file/RemoteFileList";

vi.mock("@tauri-apps/api/core", async original => ({
  ...(await original<typeof import("@tauri-apps/api/core")>()),
  isTauri: () => true,
}));

it("selects nonadjacent files, extends a range and does not forward a batch delete", () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Macintosh");
  document.documentElement.dataset.opsMac = "ready";
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const entries = ["a", "b", "c", "d"].map(name => ({
    name, path: "/" + name, kind: "file" as const, size: 5, modified_at: 1000, hidden: false,
  }));
  const action = vi.fn();
  function Files() {
    const [path, setPath] = useState<string | null>(null);
    return <RemoteFileList sessionId="local" cwd="/" entries={entries} showList
      selected={path} renaming={null} onSelect={entry => setPath(entry.path)}
      onClearSelection={() => setPath(null)} onOpen={action} onContextMenu={action}
      onBackgroundContextMenu={action} onRenameSubmit={() => false} onRenameCancel={action}
      onKeyDown={action} />;
  }
  try {
    act(() => root.render(<Files />));
    const click = (index: number, init: MouseEventInit = {}) => act(() => {
      host.querySelectorAll('[role="option"]')[index].dispatchEvent(new MouseEvent("click", { bubbles: true, ...init }));
    });
    const key = (key: string) => act(() => {
      host.querySelector('[role="listbox"]')!.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key, metaKey: true }));
    });
    const count = () => host.querySelectorAll('[aria-selected="true"]').length;
    click(0);
    click(3, { metaKey: true });
    expect(count()).toBe(2);
    click(1, { shiftKey: true });
    expect(count()).toBe(3);
    key("a");
    expect(count()).toBe(4);
    key("Backspace");
    expect(action).not.toHaveBeenCalled();
    click(1);
    expect(count()).toBe(1);
  } finally {
    act(() => root.unmount());
    host.remove();
    delete document.documentElement.dataset.opsMac;
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  }
});
