import { useTranslation } from "react-i18next";
import type { Incident } from "@/api/security-center";
import { Tooltip } from "@/components/ui/tooltip";
import { dateText, label } from "./use-security";

// The collector keeps the last 20 observations. A repeated slot is a new
// cumulative lower bound for the same time bucket, never an additional count.
export function incidentSeries(evidence: Incident["evidence"]) {
  const latest = new Map<number, Incident["evidence"][number]>();
  for (const observation of evidence) {
    const { at, slot, total } = observation;
    const time = slot > 0 ? slot * 1000 : at;
    if (!Number.isSafeInteger(time) || time <= 0 || !Number.isSafeInteger(total) || total < 0) continue;
    const previous = latest.get(time);
    if (!previous || at >= previous.at) latest.set(time, observation);
  }
  return Array.from(latest, ([time, point]) => ({ time, count: point.total }))
    .sort((a, b) => a.time - b.time);
}

type Measure = { title: string; count: number; value: string };
function Comparison({ rows, baseline = false }: { rows: Measure[]; baseline?: boolean }) {
  const max = Math.max(1, ...rows.map(r => r.count));
  return <div className="grid min-w-0 grid-cols-[fit-content(42%)_1fr_auto] items-center gap-x-3 gap-y-2 text-12">
    {rows.map((row, i) => <div key={i} className="contents">
      <span className="break-words text-fg-muted">{row.title}</span>
      <div className="h-2 overflow-hidden rounded-full bg-fg/[0.055]" aria-hidden="true">
        <div className={baseline && i === 1 ? "h-full rounded-full bg-slate-400" :
          "h-full rounded-full bg-gradient-to-r from-teal-500 to-emerald-400"}
          style={{ width: (100 * row.count / max) + "%" }} />
      </div>
      <strong className="text-right font-medium tabular-nums">{row.value}</strong>
    </div>)}
  </div>;
}

export function EventStatistics({ item, series }: { item: Incident; series: ReturnType<typeof incidentSeries> }) {
  const { t } = useTranslation();
  const max = Math.max(0, ...series.map(row => row.count));
  const trend = series.length >= 3;
  const compare = item.baseline > 0;
  const current = t("至少 {{n}} 次", { n: item.count });
  const baseline = t("近期同类事件均值");
  return <section aria-label={t("事件统计")} className="mt-4 flex min-w-0 flex-wrap items-center gap-x-8 gap-y-4 rounded-2xl border border-fg/[0.08] px-5 py-4">
    <div className="min-w-0 grow basis-60">
      {compare ? <Comparison baseline rows={[
        { title: t("本次事件"), count: item.count, value: current },
        { title: baseline, count: item.baseline, value: t("{{n}} 次", { n: item.baseline }) },
      ]}/> : <>
        <div className="text-12 text-fg-muted">{t("本次事件")}</div>
        <strong className="text-[22px] font-semibold tabular-nums">{current}</strong>
      </>}
    </div>
    {trend && <figure className="min-w-0 grow-[1.5] basis-72">
      <figcaption className="mb-2 flex flex-wrap justify-between gap-1 text-12 text-fg-muted">
        <span>{t("各时段次数下限")}</span>
        <span>{t("峰值 {{n}} 次", { n: max })}</span>
      </figcaption>
      <div className="relative flex h-16 items-end justify-around border-b border-fg/10">
        <div className="absolute inset-x-0 top-1/2 border-t border-dashed border-fg/10" />
        {series.map(({ time, count }) => {
          const hint = dateText(time) + " · " + t("至少 {{n}} 次", { n: count });
          return <Tooltip key={time} label={hint} delay={60}>
            <span tabIndex={0} role="img" aria-label={hint}
              className="group relative flex h-full min-w-0 flex-1 items-end justify-center rounded-sm px-[1.5px] hover:bg-teal-500/5 focus-visible:outline-teal-500">
              <span aria-hidden="true" style={{ height: (100 * count / (max || 1)) + "%", minHeight: count ? 2 : 0 }}
                className={"w-full max-w-9 rounded-t-[4px] group-hover:bg-teal-600 group-focus-visible:bg-teal-600 " +
                  (count === max ? "bg-teal-500" : "bg-teal-400/55")} />
            </span>
          </Tooltip>;
        })}
      </div>
      <div className="mt-1 flex justify-between gap-3 text-11 tabular-nums text-fg-muted">
        <span>{dateText(series[0].time)}</span><span>{dateText(series[series.length - 1].time)}</span>
      </div>
    </figure>}
  </section>;
}

type Aggregate = { signal: string; groups: number; countLowerBound: number };
function parseAggregates(text: string): Aggregate[] | undefined {
  try {
    const rows = JSON.parse(text);
    if (Array.isArray(rows) && rows.length && rows.length <= 10 && rows.every(row =>
      typeof row?.signal === "string" && Number.isSafeInteger(row.groups) && row.groups > 0 &&
      Number.isSafeInteger(row.countLowerBound) && row.countLowerBound >= 0)) return rows;
  } catch { /* Keep the original assessment if it has a different format. */ }
}

// The backend prefixes reviews with the model, event signal and E1/E2 sources.
// Preserve unfamiliar or historical formats verbatim.
export function Assessment({ text, signal }: { text: string; signal: string }) {
  const { t } = useTranslation();
  const header = /^([^\n]+) · "([^"\n]+)"\r?\nE1(?: · E2 (same_source|same_service|host_health) ([^\n]+))?\r?\n\r?\n/.exec(text);
  const extra = header?.[3] ? parseAggregates(header[4]) : undefined;
  if (!header || header[2] !== signal || (header[3] && !extra))
    return <p className="select-text whitespace-pre-wrap">{text}</p>;
  const scope = header[3] === "same_source" ? t("同一来源") :
    header[3] === "same_service" ? t("同一服务") : t("同一服务器");
  const paragraphs = text.slice(header[0].length).trim().split(/\r?\n+/);
  return <div className="select-text">
    <div className="mb-3 flex flex-wrap items-center gap-x-2 text-12 text-fg-muted">
      <span>{header[1]}</span><span aria-hidden="true">·</span><span>E1 {label(signal)}</span>
    </div>
    {extra && <figure className="mb-4 rounded-xl bg-surface-2 px-4 py-3">
      <figcaption className="mb-2 text-12 font-medium">E2 · {scope} · {t("研判时近 15 分钟")}</figcaption>
      <Comparison rows={extra.map(row => ({
        title: label(row.signal) + " · " + t("{{n}} 组", { n: row.groups }),
        count: row.countLowerBound, value: t("至少 {{n}} 次", { n: row.countLowerBound }),
      }))}/>
    </figure>}
    <div className="space-y-2.5">
      {paragraphs.map((line, i) => {
        const part = /^\s*(?:\*\*)?(依据|可能原因及反证|未知影响|下一步人工核验)(?:\*\*)?[：:]\s*(?:\*\*)?(.+)$/.exec(line);
        return part ? <div key={i} className="flex flex-wrap gap-x-4 gap-y-0.5">
          <strong className="w-[7.5em] shrink-0 font-medium text-fg-muted">{part[1]}</strong>
          <p className="min-w-0 flex-1 basis-56 whitespace-pre-wrap">{part[2]}</p>
        </div> : <p key={i} className="whitespace-pre-wrap">{line}</p>;
      })}
    </div>
  </div>;
}

