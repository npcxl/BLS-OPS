/*
 * 官方 React Bits Line Sidebar（LineSidebar-TS-TW）。
 * https://reactbits.dev/components/line-sidebar
 *
 * 许可同 React Bits：MIT + Commons Clause —— 可以随应用分发，但不得单独
 * 转售 / 再分发组件本身。
 *
 * # 本项目的五处适配（不改动效模型）
 *
 * 1. 去掉 `'use client'`（Vite 不需要）；
 * 2. 补受控 `activeIndex`（`undefined` 时仍用内部状态，`defaultActive` 保留）；
 * 3. `showLabel = false`：只留刻度。刻度在流内、由真正的 `<button>` 承载，
 *    点击区域比线本身大，键盘可聚焦、Enter / Space 可触发；
 * 4. `wrapTick` / `itemLabel`：把刻度包进项目现有 Tooltip，并提供无障碍名称；
 * 5. `useReducedMotion`：减少动态效果时不做缓动，直接落到目标值。
 */
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactElement,
  type ReactNode
} from 'react';
import { useReducedMotion } from 'motion/react';

type Falloff = 'linear' | 'smooth' | 'sharp';

export interface LineSidebarProps {
  items?: string[];
  accentColor?: string;
  textColor?: string;
  markerColor?: string;
  showIndex?: boolean;
  showMarker?: boolean;
  /** 是否显示常驻标题。本项目的时间轴传 false，只留刻度。 */
  showLabel?: boolean;
  proximityRadius?: number;
  maxShift?: number;
  falloff?: Falloff;
  markerLength?: number;
  /** 刻度线粗细（px）。默认 1px；时间轴这类"细刻度"可以调粗到 2px。 */
  markerThickness?: number;
  markerGap?: number;
  tickScale?: number;
  scaleTick?: boolean;
  itemGap?: number;
  fontSize?: number;
  smoothing?: number;
  /** 受控高亮；不传时由组件内部维护（初始值取 `defaultActive`）。 */
  activeIndex?: number | null;
  defaultActive?: number | null;
  onItemClick?: (index: number, label: string) => void;
  /** tick 模式下包裹刻度按钮（Tooltip 用）；返回的元素必须能接收 ref。 */
  wrapTick?: (index: number, label: string, tick: ReactElement) => ReactNode;
  /** 刻度的无障碍名称（tick 模式下没有可见标题）。 */
  itemLabel?: (index: number, label: string) => string;
  className?: string;
}

const FALLOFF_CURVES: Record<Falloff, (p: number) => number> = {
  linear: p => p,
  smooth: p => p * p * (3 - 2 * p),
  sharp: p => p * p * p
};

const DEFAULT_ITEMS = [
  'Overview',
  'Components',
  'Animations',
  'Backgrounds',
  'Showcase',
  'Playground',
  'Templates',
  'Changelog',
  'Community',
  'Resources',
  'Documentation',
  'Support'
];

const LineSidebar = ({
  items = DEFAULT_ITEMS,
  accentColor = '#A855F7',
  textColor = '#c4c4c4',
  markerColor = '#6c6c6c',
  showIndex = true,
  showMarker = true,
  showLabel = true,
  proximityRadius = 100,
  maxShift = 30,
  falloff = 'smooth',
  markerLength = 60,
  markerThickness = 1,
  markerGap = 0,
  tickScale = 0.5,
  scaleTick = true,
  itemGap = 20,
  fontSize = 1.1,
  smoothing = 100,
  activeIndex,
  defaultActive = null,
  onItemClick,
  wrapTick,
  itemLabel,
  className = ''
}: LineSidebarProps) => {
  const reduce = useReducedMotion();
  const listRef = useRef<HTMLUListElement>(null);
  const itemRefs = useRef<(HTMLLIElement | null)[]>([]);
  const centersRef = useRef<number[]>([]);
  const currentRef = useRef<number[]>([]);
  const writtenRef = useRef<number[]>([]);
  const hoveringRef = useRef(false);
  const pointerClientYRef = useRef<number | null>(null);
  const rafRef = useRef<number | null>(null);
  const lastRef = useRef(0);
  const smoothingRef = useRef(smoothing);
  const reduceRef = useRef(reduce);
  const falloffRef = useRef(falloff);
  const proximityRef = useRef(proximityRadius);
  const itemGapRef = useRef(itemGap);
  const showLabelRef = useRef(showLabel);
  const itemCountRef = useRef(items.length);
  const [innerActive, setInnerActive] = useState<number | null>(defaultActive);
  /** 受控优先；`undefined` 才算非受控（`null` 是"没有高亮"的有效值）。 */
  const resolvedActive = activeIndex !== undefined ? activeIndex : innerActive;
  const activeRef = useRef<number | null>(resolvedActive);

  activeRef.current = resolvedActive;
  smoothingRef.current = smoothing;
  reduceRef.current = reduce;
  falloffRef.current = falloff;
  proximityRef.current = proximityRadius;
  itemGapRef.current = itemGap;
  showLabelRef.current = showLabel;
  itemCountRef.current = items.length;

  // 仅在刻度数量或间距变化时缓存各刻度中心坐标，避免 pointermove 期间循环读取 offsetTop 触发强制同步重排。
  useLayoutEffect(() => {
    const count = items.length;
    const centers = new Array<number>(count);
    if (!showLabel) {
      // 刻度模式下每行固定 10px 高 + itemGap 间距（首行含 py-2 = 8px 上内边距）。
      const step = 10 + itemGap;
      for (let i = 0; i < count; i++) {
        centers[i] = 8 + i * step + 5;
      }
    } else {
      for (let i = 0; i < count; i++) {
        const el = itemRefs.current[i];
        centers[i] = el ? el.offsetTop + el.offsetHeight / 2 : 0;
      }
    }
    centersRef.current = centers;
    currentRef.current.length = count;
    writtenRef.current.length = count;
    for (let i = 0; i < count; i++) {
      if (currentRef.current[i] === undefined) currentRef.current[i] = 0;
      if (writtenRef.current[i] === undefined) writtenRef.current[i] = -1;
    }
  }, [items.length, itemGap, showLabel]);

  // Single continuous rAF loop: never cancelled on pointermove.
  // Reads list top at most once per frame, updates only changed ticks, and drives
  // pure GPU compositor properties (transform + opacity) at locked 60/120fps.
  const runFrame = useCallback((now: number) => {
    const dt = Math.min(Math.max((now - lastRef.current) / 1000, 0.001), 0.05);
    lastRef.current = now;
    const tau = Math.max(smoothingRef.current, 1) / 1000;
    const k = reduceRef.current ? 1 : 1 - Math.exp(-dt / tau);
    const ease = FALLOFF_CURVES[falloffRef.current] ?? FALLOFF_CURVES.smooth;
    const active = activeRef.current;
    const hovering = hoveringRef.current && pointerClientYRef.current !== null;
    const radius = Math.max(proximityRef.current, 1);

    let pointerY = 0;
    if (hovering && listRef.current) {
      pointerY = (pointerClientYRef.current as number) - listRef.current.getBoundingClientRect().top;
    }

    let moving = false;
    const count = itemCountRef.current;
    const nodes = itemRefs.current;
    const centers = centersRef.current;
    const curArr = currentRef.current;
    const writtenArr = writtenRef.current;

    for (let i = 0; i < count; i++) {
      const el = nodes[i];
      if (!el) continue;

      let pointerWave = 0;
      if (hovering) {
        const distance = Math.abs(pointerY - (centers[i] ?? 0));
        if (distance < radius) {
          pointerWave = ease(1 - distance / radius);
        }
      }

      let activeWave = 0;
      if (active !== null) {
        const stepDist = Math.abs(i - active);
        if (stepDist === 0) {
          activeWave = 1;
        } else if (!hovering && stepDist < 4) {
          // 未悬停时以当前活跃刻度为中心形成对称波浪渐变，与指针靠近时的弧线一致。
          activeWave = ease(Math.max(0, 1 - stepDist / 4));
        }
      }

      const target = pointerWave > activeWave ? pointerWave : activeWave;
      const cur = curArr[i] || 0;
      const next = cur + (target - cur) * k;
      const settled = reduceRef.current || Math.abs(target - next) < 0.001;
      const value = settled ? target : next;
      curArr[i] = value;

      const prevWritten = writtenArr[i] ?? -1;
      if (Math.abs(value - prevWritten) >= 0.0005 || (settled && value !== prevWritten)) {
        writtenArr[i] = value;
        el.style.setProperty('--effect', value.toFixed(4));
      }
      if (!settled) moving = true;
    }

    rafRef.current = moving ? requestAnimationFrame(runFrame) : null;
  }, []);

  const startLoop = useCallback(() => {
    // 绝不取消正在进行的 rAF：高频 pointermove 下只更新指针坐标，由单条 rAF 连续平滑推进。
    if (rafRef.current != null) return;
    lastRef.current = performance.now() - 16;
    rafRef.current = requestAnimationFrame(runFrame);
  }, [runFrame]);

  const handlePointerMove = useCallback(
    (e: React.PointerEvent<HTMLUListElement>) => {
      hoveringRef.current = true;
      pointerClientYRef.current = e.clientY;
      startLoop();
    },
    [startLoop]
  );

  const handlePointerLeave = useCallback(() => {
    hoveringRef.current = false;
    pointerClientYRef.current = null;
    startLoop();
  }, [startLoop]);

  const handleClick = useCallback(
    (index: number, label: string) => {
      if (activeIndex === undefined) setInnerActive(index);
      onItemClick?.(index, label);
    },
    [activeIndex, onItemClick]
  );

  useEffect(() => {
    startLoop();
  }, [resolvedActive, items.length, startLoop]);

  useEffect(
    () => () => {
      if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    },
    []
  );

  const tickClass = showMarker
    ? `after:absolute after:left-[calc(-1*var(--marker-length)-var(--marker-gap))] after:top-[calc(100%+var(--item-gap)/2)] after:h-[length:var(--marker-thickness)] after:opacity-50 after:content-[''] last:after:content-none after:[background-color:var(--marker-color)] after:[width:calc(var(--marker-length)*var(--tick-scale))] ${
        scaleTick
          ? "after:origin-left after:[transform:translateY(-50%)_scaleX(calc(0.7+var(--effect,0)*0.6))]"
          : 'after:-translate-y-1/2'
      }`
    : '';

  return (
    <nav
      className={`relative flex justify-start${
        showLabel && showMarker ? ' [padding-left:calc(var(--marker-length)+var(--marker-gap))]' : ''
      }${className ? ` ${className}` : ''}`}
      style={
        {
          '--accent-color': accentColor,
          '--text-color': textColor,
          '--marker-color': markerColor,
          '--marker-length': `${markerLength}px`,
          '--marker-thickness': `${markerThickness}px`,
          '--marker-gap': `${markerGap}px`,
          '--tick-scale': tickScale,
          '--max-shift': `${maxShift}px`,
          '--item-gap': `${itemGap}px`,
          '--font-size': `${fontSize}rem`,
          '--smoothing': `${smoothing}ms`
        } as CSSProperties
      }
    >
      <ul
        ref={listRef}
        onPointerMove={handlePointerMove}
        onPointerLeave={handlePointerLeave}
        onWheel={() => {
          if (hoveringRef.current) startLoop();
        }}
        className={`m-0 flex list-none flex-col [gap:var(--item-gap)] ${showLabel ? 'py-4' : 'py-2'}`}
      >
        {items.map((label, index) => {
          const current = resolvedActive === index;
          if (!showLabel) {
            /*
             * 刻度模式：紧凑细尺样式（单行 10px 高 × 20px 宽，点击仍顺手），
             * 仅由 GPU 合成属性（transform + opacity）驱动波浪形变，零主线程重绘与 transition 冲突。
             */
            const tick = (
              <button
                type="button"
                aria-label={itemLabel?.(index, label)}
                aria-current={current ? 'true' : undefined}
                onClick={() => handleClick(index, label)}
                className="group flex h-2.5 w-5 cursor-pointer touch-manipulation items-center border-0 bg-transparent p-0 outline-none select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
              >
                <span
                  aria-hidden="true"
                  className={
                    current
                      ? 'block h-[length:var(--marker-thickness)] w-[length:var(--marker-length)] origin-left rounded-full will-change-[transform,opacity] [background-color:var(--accent-color)] [transform:translateZ(0)_scaleX(calc(var(--tick-scale)+var(--effect,0)*(1-var(--tick-scale))))]'
                      : 'block h-[length:var(--marker-thickness)] w-[length:var(--marker-length)] origin-left rounded-full will-change-[transform,opacity] [background-color:var(--marker-color)] [opacity:calc(0.36+var(--effect,0)*0.34)] [transform:translateZ(0)_scaleX(calc(var(--tick-scale)+var(--effect,0)*(1-var(--tick-scale))))] group-hover:[background-color:var(--accent-color)] group-hover:opacity-100 group-focus-visible:[background-color:var(--accent-color)] group-focus-visible:opacity-100 group-focus-visible:[transform:translateZ(0)_scaleX(1)]'
                  }
                />
              </button>
            );
            return (
              <li
                key={index}
                ref={el => {
                  itemRefs.current[index] = el;
                }}
                data-line-item={index}
                data-active={current ? '' : undefined}
                className="relative flex h-2.5 w-5 flex-none items-center"
              >
                {wrapTick ? wrapTick(index, label, tick) : tick}
              </li>
            );
          }

          return (
            <li
              key={`${label}-${index}`}
              ref={el => {
                itemRefs.current[index] = el;
              }}
              aria-current={current ? 'true' : undefined}
              data-line-item={index}
              data-active={current ? '' : undefined}
              onClick={() => handleClick(index, label)}
              className={`relative cursor-pointer before:absolute before:-inset-x-12 before:-inset-y-[6px] before:content-[''] ${tickClass}`}
            >
              {showMarker && (
                <span
                  aria-hidden="true"
                  className="absolute left-[calc(-1*var(--marker-length)-var(--marker-gap))] top-1/2 h-[length:var(--marker-thickness)] w-[length:var(--marker-length)] origin-left [background-color:color-mix(in_srgb,var(--accent-color)_calc(var(--effect,0)*100%),var(--marker-color))] [transform:translateY(-50%)_scaleX(calc(0.7+var(--effect,0)*0.5))]"
                />
              )}
              <span className="relative inline-flex items-baseline leading-[1.2] [color:color-mix(in_srgb,var(--accent-color)_calc(var(--effect,0)*100%),var(--text-color))] [font-size:var(--font-size)] [transform:translateX(calc(var(--effect,0)*var(--max-shift)))]">
                {showIndex && (
                  <span className="mr-[0.6rem] font-mono text-[0.85em] [opacity:calc(0.55+var(--effect,0)*0.45)]">
                    {String(index + 1).padStart(2, '0')}
                  </span>
                )}
                <span>{label}</span>
              </span>
            </li>
          );
        })}
      </ul>
    </nav>
  );
};

export default memo(LineSidebar);
