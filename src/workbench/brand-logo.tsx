import { useEffect, useState, useSyncExternalStore } from "react";
import ElectricLogo from "@/components/reactbits/ElectricLogo";

/** 超能模式 Logo 与文字渐变的轮换周期（ms）。 */
export const EXTREME_COLOR_CYCLE_MS = 14000;

/** 将 HSL（色相 0-360，饱和度/亮度 0-1）转为十六进制颜色。 */
function hslToHex(hue: number, s: number, l: number): string {
  const normalized = ((hue % 360) + 360) % 360;
  const k = (n: number) => (n + normalized / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  const to = (v: number) => Math.round(255 * v).toString(16).padStart(2, "0");
  return `#${to(f(0))}${to(f(8))}${to(f(4))}`;
}

/** 选出与当前色相柔和区分的下一个色相（70°–125°），过渡自然不跳脱。 */
function pickNextHue(currentHue: number): number {
  const step = 70 + Math.random() * 55;
  return (currentHue + step) % 360;
}

interface HuePair {
  current: number;
  next: number;
}

let sharedHues: HuePair = {
  current: 217,
  next: pickNextHue(217),
};
const listeners = new Set<() => void>();
let runningCount = 0;
let intervalId: number | null = null;

function subscribeHues(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getHues(): HuePair {
  return sharedHues;
}

function advanceHues(): void {
  sharedHues = {
    current: sharedHues.next,
    next: pickNextHue(sharedHues.next),
  };
  for (const listener of listeners) listener();
}

function retainCycle(): () => void {
  runningCount += 1;
  if (intervalId === null && typeof window !== "undefined") {
    intervalId = window.setInterval(advanceHues, EXTREME_COLOR_CYCLE_MS);
  }
  return () => {
    runningCount = Math.max(0, runningCount - 1);
    if (runningCount === 0 && intervalId !== null && typeof window !== "undefined") {
      window.clearInterval(intervalId);
      intervalId = null;
    }
  };
}

export function usePrefersReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() =>
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-reduced-motion: reduce)").matches
      : false,
  );

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return undefined;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const sync = () => setReduced(mq.matches);
    sync();
    mq.addEventListener?.("change", sync);
    return () => mq.removeEventListener?.("change", sync);
  }, []);

  return reduced;
}

/**
 * 超能模式共享颜色接力循环：
 * - 当前色（current）驱动电光 Logo 及「超能模式」左侧起点色；
 * - 预告色（next）作为「超能模式」右侧终点色；
 * - 每到下一拍，预告色接棒成为新的当前色，并生成下一轮预告色。
 *
 * 采用模块级共享时钟：即使在 macOS 上 Logo 位于左下栏、文字位于左上顶栏，
 * 二者仍严格同拍接力；离开超能模式或开启减少动态效果后自动释放定时器。
 */
export function useExtremeColorCycle(running: boolean, isDark: boolean) {
  const hues = useSyncExternalStore(subscribeHues, getHues, getHues);

  useEffect(() => {
    if (!running) return undefined;
    return retainCycle();
  }, [running]);

  // 文字采用更轻浅、低饱和的柔和渐变，浅/深主题都克制耐看；Logo 保持同色相电光感。
  const textSaturation = isDark ? 0.56 : 0.52;
  const textLightness = isDark ? 0.76 : 0.58;
  return {
    logoColor: hslToHex(hues.current, 0.82, 0.6),
    textFrom: hslToHex(hues.current, textSaturation, textLightness),
    textTo: hslToHex(hues.next, textSaturation, textLightness),
    nextLogoColor: hslToHex(hues.next, 0.82, 0.6),
  };
}

/**
 * 应用品牌 Logo：
 * - 超能模式且未开启减少动态效果时挂载电光 Logo（跟随共享颜色循环）；
 * - 普通模式或减少动态效果时渲染静态 `/logo.png`。
 */
export function BrandLogoMark({
  animated,
  color,
  isDark,
}: {
  animated: boolean;
  color: string;
  isDark: boolean;
}) {
  if (animated) {
    return (
      <span
        data-testid="extreme-logo-electric"
        data-color={color}
        data-tauri-drag-region="false"
        className="pointer-events-none relative block h-8 w-8 shrink-0"
      >
        <ElectricLogo
          src="/logo.png"
          color={color}
          glowColor={color}
          scale={0.8}
          intensity={0.5}
          glow={0.65}
          fill={0}
          thickness={0.5}
          strands={6}
          bend={0.45}
          crackle={0.95}
          arcs={0.85}
          flicker={0.5}
          speed={2.4}
          interactive={false}
          cursorIntensity={0.75}
          cursorRadius={100}
          theme={isDark ? "dark" : "light"}
        />
      </span>
    );
  }

  return (
    <img
      src="/logo.png"
      alt="Ops Workbench"
      data-tauri-drag-region="false"
      className="pointer-events-none h-6 w-6 shrink-0 rounded-[6px]"
      draggable={false}
    />
  );
}
