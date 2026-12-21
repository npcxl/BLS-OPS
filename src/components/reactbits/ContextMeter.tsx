/**
 * React Bits Context Meter (TS-CSS) · https://reactbits.dev/micro/context-meter
 * Copyright (c) 2026 David Haz. See LICENSE.txt.
 * The composer owns the toggle and portal. Both sizes share the same budget and segment data.
 */
import { useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import "./ContextMeter.css";

export interface ContextItem {
  label: string;
  tokens: number;
  color: string;
}

interface MeterData {
  items: readonly ContextItem[];
  total: number;
  limit: number;
}

function percentage(value: number, max: number) {
  const pct = Math.round((value / max) * 100);
  return pct > 999 ? "999%+" : value > 0 && value * 100 < max ? "<1%" : `${pct}%`;
}

function Dial({ items, limit, total, compact = false, current = -1, time = 0 }: MeterData & {
  compact?: boolean;
  current?: number;
  time?: number;
}) {
  const count = compact ? 24 : 48;
  let sum = 0;
  const ends = items.map(item => {
    sum += item.tokens;
    return sum / limit;
  });
  const chosen = items[current];
  return (
    <span className="context-meter__dial" data-compact={compact || undefined} aria-hidden="true">
      <svg viewBox="0 0 80 80" width="100%" height="100%">
        {Array.from({ length: count }, (_, i) => {
          // Even a small request on a 1M budget needs a visible first tick.
          const owner = ends.findIndex(end => end > (i === 0 ? 0 : (i + 0.5) / count));
          const lit = chosen && owner === current;
          const line = {
            x1: 40, y1: 3, x2: 40, y2: compact ? 16 : 12,
            stroke: items[owner]?.color ?? "var(--cm-empty)",
            strokeWidth: Math.min(5, 138 / count),
            strokeLinecap: "round" as const,
          };
          return (
            <g key={i} transform={`rotate(${(360 * i) / count} 40 40)`}>
              {compact ? <line {...line} /> : (
                <motion.line {...line} initial={false}
                  animate={{ opacity: chosen && !lit ? 0.24 : 1, y2: lit ? 15 : 12 }}
                  transition={{ duration: time * 0.5, delay: lit ? (time * 0.18 * i) / count : 0 }} />
              )}
            </g>
          );
        })}
      </svg>
      {!compact && <span className="context-meter__percent">{percentage(chosen?.tokens ?? total, limit)}</span>}
    </span>
  );
}

export function CompactContextMeter({ data }: { data: MeterData | null }) {
  return (
    <span className="context-meter context-meter--compact" aria-hidden="true">
      <Dial {...(data ?? { items: [], limit: 1, total: 0 })} compact />
      {data && <span className="context-meter__reading-compact">{percentage(data.total, data.limit)}</span>}
    </span>
  );
}

export default function ContextMeter({ data, title, remainingLabel, summary, reducedMotion }: {
  data: MeterData;
  title: string;
  remainingLabel: string;
  summary: string;
  reducedMotion?: boolean;
}) {
  const { items, total, limit } = data;
  const [hover, setHover] = useState(-1);
  const [focused, setFocused] = useState(-1);
  const [pinned, setPinned] = useState(-1);
  const current = hover >= 0 ? hover : focused >= 0 ? focused : pinned;
  const chosen = items[current];
  const reduce = useReducedMotion();
  const time = reduce || reducedMotion ? 0 : 0.36;
  const over = total > limit;

  return (
    <div className="context-meter" data-over={over || undefined}>
      <div className="context-meter__reading">
        <Dial {...data} current={current} time={time} />
        <div className="min-w-0">
          <div className="context-meter__name">{chosen?.label ?? title}</div>
          <div className="context-meter__sub">
            {chosen ? `${chosen.tokens.toLocaleString()} Token` : summary}
          </div>
        </div>
      </div>
      <div className="context-meter__list" onPointerLeave={() => setHover(-1)}>
        {items.map((item, i) => (
          <button key={i} type="button" className="context-meter__row"
            data-active={current === i ? "" : undefined}
            aria-pressed={pinned === i}
            onPointerMove={e => { if (e.pointerType === "mouse") setHover(i); }}
            onFocus={e => {
              if (e.currentTarget.matches(":focus-visible")) {
                setHover(-1);
                setFocused(i);
              }
            }}
            onBlur={() => setFocused(-1)}
            onClick={() => setPinned(pinned === i ? -1 : i)}
          >
            <span className="context-meter__swatch" style={{ background: item.color }} />
            <span className="context-meter__item" title={item.label}>{item.label}</span>
            <span className="context-meter__bar">
              <motion.span className="context-meter__fill" style={{ background: item.color }}
                initial={time ? { width: 0 } : false}
                animate={{
                  width: `${Math.min(100, (item.tokens / limit) * 100)}%`,
                  opacity: chosen && current !== i ? 0.45 : 1,
                }}
                transition={{ type: "spring", duration: time, bounce: 0, delay: time * 0.045 * i }}
              />
            </span>
            <span className="context-meter__count">{item.tokens.toLocaleString()}</span>
          </button>
        ))}
        <div className="context-meter__remaining" onPointerEnter={() => setHover(-1)}>
          <span>{remainingLabel}</span>
          <span>{Math.abs(limit - total).toLocaleString()} Token</span>
        </div>
      </div>
    </div>
  );
}
