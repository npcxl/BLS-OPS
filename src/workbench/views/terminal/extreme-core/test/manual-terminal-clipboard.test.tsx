import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { ManualTerminal } from "../ManualTerminal";

const fixture = vi.hoisted(() => ({
  read: vi.fn(),
  copy: vi.fn(),
  terminal: {
    element: null as HTMLElement | null,
    getSelection: vi.fn(() => ""),
    clearSelection: vi.fn(),
    paste: vi.fn(),
    focus: vi.fn(),
    modes: { bracketedPasteMode: false },
  },
}));

vi.mock("@/lib/clipboard", () => ({ readText: fixture.read }));
vi.mock("@/lib/clipboard-feedback", () => ({ copyTextWithFeedback: fixture.copy }));
vi.mock("@/lib/platform", async (load) => ({
  ...await load<typeof import("@/lib/platform")>(),
  isMacOS: () => false,
}));
vi.mock("../manual-shell", () => ({
  ensureManualShell: async () => undefined,
  attachManualShell: (_workspaceId: string, host: HTMLElement) => {
    fixture.terminal.element = host.appendChild(document.createElement("textarea"));
  },
  detachManualShell: () => fixture.terminal.element?.remove(),
  manualShellTerminal: () => fixture.terminal,
}));

it("handles keyboard and menu paste on the same terminal while preserving bare Ctrl+C", async () => {
  await i18n.changeLanguage("zh-CN");
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  try {
    await act(async () => root.render(<ManualTerminal workspaceId="chat-a" sessionId="session-a" />));
    const key = (value: "c" | "v") => new KeyboardEvent("keydown", {
      key: value, code: `Key${value.toUpperCase()}`, ctrlKey: true, bubbles: true, cancelable: true,
    });
    const sendKey = async (value: "c" | "v") => {
      const event = key(value);
      await act(async () => fixture.terminal.element?.dispatchEvent(event));
      return event.defaultPrevented;
    };

    expect(await sendKey("c")).toBe(false);
    fixture.terminal.getSelection.mockReturnValue("selected output");
    expect(await sendKey("c")).toBe(true);
    expect(fixture.copy).toHaveBeenCalledWith("selected output");

    fixture.read.mockResolvedValueOnce("pwd");
    expect(await sendKey("v")).toBe(true);
    expect(fixture.terminal.paste).toHaveBeenCalledExactlyOnceWith("pwd");

    const menu = new MouseEvent("contextmenu", { button: 2, bubbles: true, cancelable: true });
    await act(async () => fixture.terminal.element?.dispatchEvent(menu));
    expect(menu.defaultPrevented).toBe(true);
    fixture.read.mockResolvedValueOnce("ls -la");
    const pasteItem = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')]
      .find((item) => item.textContent?.includes("粘贴"))!;
    await act(async () => pasteItem.click());
    expect(fixture.terminal.paste.mock.calls).toEqual([["pwd"], ["ls -la"]]);
    expect(fixture.terminal.clearSelection).toHaveBeenCalledTimes(3);

    fixture.read.mockResolvedValueOnce("pwd\nls");
    await sendKey("v");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("粘贴多行文本");
    expect(fixture.terminal.paste).toHaveBeenCalledTimes(2);
  } finally {
    await act(async () => root.unmount());
    holder.remove();
  }
});
