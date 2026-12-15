import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setCollapsed } from "@/desktop-notification/visibility";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { DEFAULT_EXTREME_SETTINGS, useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { OperationFeedback } from "../OperationFeedback";
import { signalOperation } from "../operation-feedback";
import * as sound from "../operation-sound";

let holder: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const originalLanguage = i18n.language;
const original = useExtremeStore.getState();
const settings = useExtremeSettingsStore.getState();

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useExtremeStore.setState({ active: true, workspaceId: "a" });
  useExtremeSettingsStore.setState({ ...DEFAULT_EXTREME_SETTINGS });
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
  await act(async () => root.render(<OperationFeedback />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  setCollapsed(false);
  useExtremeStore.setState(original);
  useExtremeSettingsStore.setState(settings);
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  await i18n.changeLanguage(originalLanguage);
});

it("当前对话只显示最新回执，快速重复事件不叠音，静音时文字仍保留", () => {
  vi.useFakeTimers();
  const play = vi.spyOn(sound, "playCue").mockReturnValue(true);
  act(() => signalOperation("a", "sent"));
  expect(holder.querySelector('[role="status"]')?.textContent).toBe("已发送");
  expect(play).toHaveBeenCalledWith("send", 30);
  act(() => signalOperation("a", "queued"));
  expect(holder.textContent).toBe("已排队");
  expect(play).toHaveBeenCalledTimes(1);
  act(() => signalOperation("a", "failed"));
  expect(play).toHaveBeenLastCalledWith("failed", 30);
  act(() => signalOperation("a", "failed"));
  expect(play).toHaveBeenCalledTimes(2);
  act(() => vi.advanceTimersByTime(1600));
  useExtremeSettingsStore.setState({ soundMode: "important" });
  act(() => signalOperation("a", "added"));
  expect(play).toHaveBeenCalledTimes(2);
  act(() => signalOperation("a", "question"));
  expect(play).toHaveBeenLastCalledWith("attention", 30);
  act(() => vi.advanceTimersByTime(900));
  expect(holder.textContent).toBe("等待回答");
  useExtremeSettingsStore.setState({ soundMode: "off" });
  act(() => signalOperation("a", "done"));
  expect(holder.textContent).toBe("已完成");
  expect(play).toHaveBeenCalledTimes(3);
  act(() => vi.advanceTimersByTime(2200));
  expect(holder.textContent).toBe("");
});

it("后台任务、已隐藏窗口和旧对话都不打扰用户", () => {
  const play = vi.spyOn(sound, "playCue").mockReturnValue(false);
  act(() => signalOperation("b", "failed"));
  setCollapsed(true);
  act(() => signalOperation("a", "question"));
  expect(play).not.toHaveBeenCalled();
  expect(holder.textContent).toBe("");
  setCollapsed(false);
  act(() => signalOperation("a", "unverified"));
  expect(holder.textContent).toBe("待核实");
  act(() => useExtremeStore.setState({ workspaceId: "b" }));
  expect(holder.textContent).toBe("");
  act(() => useExtremeStore.setState({ workspaceId: "a" }));
  expect(holder.textContent).toBe("");
});

it("没有音频设备时安静降级，正常时用独立包络生成轻提示音", () => {
  vi.stubGlobal("AudioContext", undefined);
  expect(sound.playCue("success", 30)).toBe(false);
  const frequencies: number[] = [];
  const levels: number[] = [];
  const stop = vi.fn();
  vi.stubGlobal("AudioContext", class {
    state = "running";
    currentTime = 0;
    createOscillator() {
      return { frequency: { setValueAtTime: (hz: number) => frequencies.push(hz) },
        connect: vi.fn(), start: vi.fn(), stop };
    }
    createGain() {
      return { connect: vi.fn(), gain: {
        setValueAtTime: vi.fn(), exponentialRampToValueAtTime: vi.fn(),
        linearRampToValueAtTime: (gain: number) => levels.push(gain),
      } };
    }
  });
  expect(sound.playCue("send", 0)).toBe(false);
  expect(sound.playCue("success", 30)).toBe(true);
  expect(frequencies[1]).toBeGreaterThan(frequencies[0]);
  expect(sound.playCue("failed", 30)).toBe(true);
  expect(frequencies[3]).toBeLessThan(frequencies[2]);
  expect(stop).toHaveBeenCalledTimes(4);
  expect(Math.max(...levels)).toBeLessThanOrEqual(.045);
});
