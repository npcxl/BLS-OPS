import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { TerminalComposer } from "../TerminalComposer";

const clipboard = vi.hoisted(() => ({ readText: vi.fn() }));
vi.mock("@/lib/clipboard", () => ({ ...clipboard, copyText: vi.fn() }));
vi.mock("../use-composer-completion", () => ({
  useComposerCompletion: () => ({ items: [], usable: false }),
}));

it("pastes multiline text at the selection and submits only on plain Enter", async () => {
  const holder = document.body.appendChild(document.createElement("div"));
  const root = createRoot(holder);
  const onSubmit = vi.fn();
  try {
    await act(async () => root.render(<TerminalComposer sessionId="test" cwd={null} home={null}
      disabled={false} interactive={false} history={[]} onSubmit={onSubmit} onInterrupt={vi.fn()} />));
    const field = holder.querySelector("textarea")!;
    const typeKey = async (key: string, options: KeyboardEventInit = {}) => {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options });
      await act(async () => { field.dispatchEvent(event); });
      return event;
    };
    await act(async () => {
      field.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, "pwd\nreplace me");
      field.setSelectionRange(4, 14);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    clipboard.readText.mockResolvedValueOnce("whoami\r\ndate");
    expect((await typeKey("v", { ctrlKey: true })).defaultPrevented).toBe(true);
    expect(field.value).toBe("pwd\nwhoami\ndate");
    expect(field.selectionStart).toBe(field.value.length);
    expect((await typeKey("Enter", { shiftKey: true })).defaultPrevented).toBe(false);
    expect(onSubmit).not.toHaveBeenCalled();
    await typeKey("Enter");
    expect(onSubmit).toHaveBeenCalledExactlyOnceWith("pwd\nwhoami\ndate");
  } finally {
    await act(async () => root.unmount());
    holder.remove();
  }
});
