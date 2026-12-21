import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  disposeAllManualShells, disposeManualShell, ensureManualShell, manualShellId, manualShellSend,
} from "../manual-shell";

const io = vi.hoisted(() => ({
  listen: vi.fn(),
  sshShellOpen: vi.fn(),
  sshShellClose: vi.fn(),
  sshShellInput: vi.fn(),
  dispose: vi.fn(),
}));

vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    options = {};
    dispose = io.dispose;
    loadAddon() {}
    open() {}
    onData() {}
    write() {}
  },
}));
vi.mock("@/api/ops-api", () => ({ opsApi: io }));
vi.mock("@tauri-apps/api/event", () => ({ listen: io.listen }));
vi.mock("@/workbench/views/terminal/terminal-font", () => ({ subscribeTerminalFont: () => () => {} }));

beforeEach(() => {
  vi.resetAllMocks();
  io.listen.mockImplementation(async () => vi.fn());
  io.sshShellOpen.mockResolvedValue(undefined);
  io.sshShellClose.mockResolvedValue(undefined);
});
afterEach(disposeAllManualShells);

it("disposes subscriptions even if the workspace closes during registration", async () => {
  const first = vi.fn();
  const second = vi.fn();
  io.listen.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
  const opening = ensureManualShell("w", "a");
  await Promise.resolve();
  expect(io.listen).toHaveBeenCalledTimes(2);
  disposeManualShell("w");
  expect(await opening).toBe(false);
  expect(first).toHaveBeenCalledOnce();
  expect(second).toHaveBeenCalledOnce();
  expect(io.sshShellOpen).not.toHaveBeenCalled();
  expect(io.dispose).toHaveBeenCalledOnce();
});

it("closes only the obsolete channel when a delayed connection completes", async () => {
  let finish!: () => void;
  io.sshShellOpen.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
  const opening = ensureManualShell("w", "a");
  const oldId = manualShellId("w");
  await vi.waitFor(() => expect(io.sshShellOpen).toHaveBeenCalledOnce());
  const next = await ensureManualShell("w", "b");
  const newId = manualShellId("w");
  finish();
  expect(await opening).toBe(false);
  expect(next).toBe(true);
  expect(manualShellId("w")).toBe(newId);
  expect(io.sshShellClose).toHaveBeenCalledExactlyOnceWith(oldId);
  expect(await manualShellSend("w", "echo test", "a")).toBe(false);
  expect(io.sshShellInput).not.toHaveBeenCalled();
  disposeAllManualShells();
  expect(io.sshShellClose).toHaveBeenLastCalledWith(newId);
});

it("reuses one opening request and releases both listeners on a failed open", async () => {
  const first = vi.fn();
  const second = vi.fn();
  io.listen.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
  io.sshShellOpen.mockRejectedValueOnce(new Error("closed"));
  const results = await Promise.all([ensureManualShell("w", "a"), ensureManualShell("w", "a")]);
  expect(results).toEqual([false, false]);
  expect(io.sshShellOpen).toHaveBeenCalledOnce();
  disposeAllManualShells();
  expect(first).toHaveBeenCalledOnce();
  expect(second).toHaveBeenCalledOnce();
});

it("same SSH session, two terminal tabs: closing one leaves the other channel untouched", async () => {
  const a = "w#terminal:a";
  const b = "w#terminal:b";
  await Promise.all([ensureManualShell(a, "same-session"), ensureManualShell(b, "same-session")]);
  const first = manualShellId(a);
  const second = manualShellId(b);
  expect(first).toBeTruthy();
  expect(second).toBeTruthy();
  expect(first).not.toBe(second);
  expect(io.sshShellOpen).toHaveBeenCalledTimes(2);
  disposeManualShell(a);
  expect(io.sshShellClose).toHaveBeenCalledExactlyOnceWith(first);
  expect(manualShellId(b)).toBe(second);
  expect(await ensureManualShell(b, "same-session")).toBe(true);
  expect(io.sshShellOpen).toHaveBeenCalledTimes(2);
});
