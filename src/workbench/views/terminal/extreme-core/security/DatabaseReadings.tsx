import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { DatabaseHistory, DatabaseMetric, DatabasePoint } from "@/api/security-center";
import { i18n } from "@/i18n";
import { Select } from "@/components/ui/select";
import { dateText } from "./use-security";
import { locateEventIp } from "./event-location";

type Metric = DatabaseMetric;
type Point = DatabasePoint;
type Readings = Pick<DatabaseHistory, "metrics" | "history">;
const reasons: Record<string, string> = {
  noChannels: "未配置复制通道或直连副本",
  noDatabase: "未选默认数据库，请在连接中指定库名",
  denied: "当前账号无权读取这项统计",
  unsupported: "引擎不支持或未启用对应统计",
  readFailed: "读取失败，请检查统计视图和权限",
  noStats: "没有可见的语句指纹，请检查统计功能与权限",
  waiting: "等待两次可比较的采样",
  tooMany: "连接来源超过采集上限",
  primary: "主节点没有上游复制链路",
  aofOff: "未开启 AOF",
  noLimit: "未设置内存上限",
  hiddenSessions: "当前账号无法查看全部会话状态",
  noRequests: "尚无请求，暂不能计算比率",
  lagUnavailable: "复制通道未返回延迟",
  notExposed: "当前引擎未提供此计数器",
  missing: "未取得读数，请检查权限和统计支持",
};
const skipped = new Set(["noChannels", "primary", "aofOff", "noLimit", "notExposed"]);
const reason = (point: Point, key: string) => point.reasons?.[key] || "missing";
export function incomplete({ history, metrics }: Readings) {
  const p = history[history.length - 1];
  return !p || metrics.some(m => p.values[m.key] == null && !skipped.has(reason(p, m.key)) && reason(p, m.key) !== "waiting");
}

function number(value: number) {
  return value.toLocaleString(i18n.language, Math.abs(value) > 0 && Math.abs(value) < 0.01 ?
    { maximumSignificantDigits: 2 } : { maximumFractionDigits: 2 });
}
function format(m: Metric, value: number) {
  if (m.unit === "bool") return i18n.t(value ? "是" : "否");
  if (m.key === "uptime" && value >= 3600) {
    const hours = Math.floor(value / 3600);
    return i18n.t("{{days}} 天 {{hours}} 小时", { days: Math.floor(hours / 24), hours: hours % 24 });
  }
  const unit = m.unit === "次/s" ? i18n.t("次/s") : m.unit;
  return number(value) + (unit ? " " + unit : "");
}
const warn = (m: Metric, x: number) => m.limit != null && x >= m.limit;
const pct = (n: number, max: number) => Math.min(100, max > 0 ? 100 * n / max : 0) + "%";
function Meter({ value, max, warning }: { value: number; max: number; warning?: boolean }) {
  return <div className="h-1.5 overflow-hidden rounded-full bg-fg/[0.07]">
    <div className={"h-full rounded-full " + (warning ? "bg-warning" : "bg-fg/55")} style={{ width: pct(value, max) }} />
  </div>;
}

function Coverage({ available, missing, na, waiting }: { available: number; missing: number; na: number; waiting: number }) {
  const { t } = useTranslation();
  const parts = [
    { name: "可读指标", value: available, color: "rgb(var(--fg) / 0.72)" },
    { name: "需检查", value: missing, color: "#f59e0b" },
    { name: "等待采样", value: waiting, color: "#60a5fa" },
    { name: "不适用", value: na, color: "#94a3b8" },
  ].filter(p => p.value);
  const total = available + missing + na + waiting;
  return <div className="flex items-center justify-center gap-5 py-2">
    <div className="relative size-[100px] shrink-0" role="img" aria-label={t("可读指标") + " " + available + "/" + total}>
      <svg viewBox="0 0 100 100" className="size-full -rotate-90" aria-hidden="true">
        {parts.map((p, i) => <circle key={p.name} cx="50" cy="50" r="43" fill="none" strokeWidth="9" stroke={p.color}
          pathLength={total} strokeDasharray={String(p.value - (parts.length > 1 ? 0.12 : 0)) + " " + total}
          strokeDashoffset={-parts.slice(0, i).reduce((sum, v) => sum + v.value, 0)} />)}
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center">
        <strong className="text-[19px] tabular-nums">{available}<span className="text-12 font-normal text-fg-muted"> / {total}</span></strong>
        <span className="text-11 text-fg-muted">{t("已采集")}</span>
      </div>
    </div>
    <div className="min-w-24 space-y-2">{parts.map(p => <div key={p.name} className="flex items-center gap-2 text-12">
      <span className="size-2 shrink-0 rounded-full" style={{ background: p.color }} />
      <span className="mr-auto text-fg-muted">{t(p.name)}</span><b>{p.value}</b>
    </div>)}</div>
  </div>;
}

function Trend({ history, metric: m }: { history: Point[]; metric: Metric }) {
  const { t } = useTranslation();
  const [hover, setHover] = useState<number>();
  const gradient = useId();
  const last = history.length - 1;
  const selected = hover != null && hover <= last ? hover : last;
  const value = history[selected].values[m.key];
  const max = Math.max(0, ...history.map(p => p.values[m.key] ?? 0));
  const x = (i: number) => 2 + 396 * i / Math.max(last, 1);
  const y = (v: number) => 76 - 67 * v / (max || 1);
  const segments: number[][] = [];
  history.forEach((p, i) => {
    if (p.values[m.key] == null) return;
    if (!i || history[i - 1].values[m.key] == null || p.at - history[i - 1].at > 105000 || p.at <= history[i - 1].at) segments.push([]);
    segments[segments.length - 1].push(i);
  });
  const label = t(m.title) + " · " + t("采样趋势");
  return <div className="min-w-0">
    <div className="flex flex-wrap items-baseline justify-between gap-1">
      <strong className={"text-[21px] tabular-nums " + (warn(m, value) ? "text-warning" : "")}>{value == null ? "—" : format(m, value)}</strong>
      <span className="text-12 tabular-nums text-fg-muted">{dateText(history[selected].at)}</span>
    </div>
    {last === 0 ? <div role="img" aria-label={label} className="mt-3 space-y-2">
      {(m.limit || m.unit === "%") && value != null && <Meter value={value} max={m.unit === "%" ? 100 : m.limit!} warning={warn(m, value)} />}
      <div className="text-12 text-fg-muted">{m.limit != null && t("告警阈值") + " ≥ " + format(m, m.limit) + " · "}{t("单次读数")}</div>
    </div> : <div className="relative mt-1">
      <svg className="h-20 w-full overflow-visible" viewBox="0 0 400 80" preserveAspectRatio="none" role="img" aria-label={label}>
        <defs><linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1"><stop stopColor="rgb(var(--fg) / 0.72)" stopOpacity=".26" /><stop offset="1" stopColor="rgb(var(--fg) / 0.72)" stopOpacity=".02" /></linearGradient></defs>
        {[9, 43, 76].map(top => <line key={top} x1="0" y1={top} x2="400" y2={top} stroke="currentColor" strokeOpacity=".10" strokeDasharray="3 4" />)}
        {m.limit != null && m.limit <= max && <line x1="0" x2="400" y1={y(m.limit)} y2={y(m.limit)} stroke="#f59e0b" strokeDasharray="5 3" />}
        {segments.map(seg => {
          const points = seg.map(i => x(i) + "," + y(history[i].values[m.key])).join(" ");
          return <g key={seg[0]}>
            <polygon points={x(seg[0]) + ",76 " + points + " " + x(seg[seg.length - 1]) + ",76"} fill={"url(#" + gradient + ")"} />
            <polyline points={points} fill="none" stroke="rgb(var(--fg) / 0.80)" strokeWidth="2" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
          </g>;
        })}
        {history.map((p, i) => p.values[m.key] != null && <circle key={i} cx={x(i)} cy={y(p.values[m.key])} r={selected === i ? 3.6 : 2}
          fill={warn(m, p.values[m.key]) ? "#f59e0b" : "rgb(var(--fg) / 0.80)"} />)}
      </svg>
      <div className="absolute inset-x-0 top-0 flex h-20" onMouseLeave={() => setHover(undefined)}>
        {history.map((p, i) => <button type="button" key={i} className="min-w-0 flex-1 hover:bg-fg/5"
          aria-label={dateText(p.at) + " " + (p.values[m.key] == null ? t("未取得读数") : format(m,p.values[m.key]))}
          onFocus={() => setHover(i)} onBlur={() => setHover(undefined)} onMouseEnter={() => setHover(i)} onClick={() => setHover(i)} />)}
      </div>
      <div className="flex flex-wrap justify-between gap-x-2 text-11 text-fg-muted">
        <span>{dateText(history[0].at).slice(-8)}</span><span>{t("峰值")} {format(m,max)}{m.limit != null && " · " + t("告警阈值") + " " + format(m,m.limit)}</span><span>{dateText(history[last].at).slice(-8)}</span>
      </div>
    </div>}
  </div>;
}

function Address({ ip }: { ip: string }) {
  const { t, i18n } = useTranslation();
  const [place, setPlace] = useState("");
  const locale = i18n.language;
  useEffect(() => {
    let alive = true;
    void locateEventIp(ip, locale).then(v => {
      if (alive) setPlace(v.kind === "region" ? v.place : v.kind === "private" ? t("本地或内网地址") : t("暂无归属地数据"));
    });
    return () => { alive = false; };
  }, [ip, locale, t]);
  return <span className="min-w-0 break-all"><span className="select-text font-mono">{ip}</span> <span className="text-11 text-fg-muted">{place}</span></span>;
}

function Activity({ history, metrics, once }: Readings & { once?: boolean }) {
  const { t } = useTranslation();
  const last = history[history.length - 1], prev = history[history.length - 2];
  const v = last.values;
  const rate = metrics.find(m => m.key === "repeatRate");
  const clients = metrics.some(m => m.key === "clientSessions");
  if (!metrics.some(m => ["slow", "newSlow", "longest", "clientSessions", "repeatRate", "runningSlow"].includes(m.key))) return null;
  const slowDelta = metrics.some(m => m.key === "newSlow") ? v.newSlow : prev && v.slow != null && prev.values.slow != null && v.slow >= prev.values.slow &&
    last.at > prev.at && last.at - prev.at <= 105000 && !(v.uptime < prev.values.uptime) ? v.slow - prev.values.slow : null;
  const hint = (key: string) => t(reasons[reason(last,key)] || reasons.missing);
  return <div className="grid gap-x-7 gap-y-4 border-t border-fg/10 pt-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,275px),1fr))]">
    <div className="min-w-0 space-y-2">
      <h3 className="font-semibold">{t("慢查询与高频调用")}</h3>
      {!["slow", "newSlow", "longest", "runningSlow", "repeatRate"].some(k => metrics.some(m => m.key === k)) &&
        <p className="text-12 text-fg-muted">{t("未选择慢查询指标")}</p>}
      {(v.slow != null || slowDelta != null) && <div className="flex flex-wrap items-center justify-between gap-1">
        {v.slow != null && <span>{t("累计慢查询")} <b>{number(v.slow)}</b></span>}
        <span className="text-12 text-fg-muted">{slowDelta != null ? t("本轮新增 {{n}}", { n: slowDelta }) : t("暂无可比增量")}</span>
      </div>}
      {v.longest != null && <p>{t("最长活跃请求")} <b>{number(v.longest)} s</b></p>}
      {v.runningSlow != null && <p>{t("运行至少 30 秒的请求")} <b>{v.runningSlow}</b></p>}
      {v.slow != null && <p className="text-12 text-fg-muted">{t("慢查询按数据库自身阈值累计，长请求按采样时长统计。")}</p>}
      {rate && <div className="space-y-2 border-t border-fg/10 pt-2 text-12">
        <div className="flex flex-wrap justify-between gap-1"><span>{t("高频语句指纹")}</span>
          {warn(rate, v.repeatRate) && <span className="text-warning">{t("高频调用，建议核对脚本")}</span>}</div>
        {last.hot?.length ? last.hot.map(row => <div key={row.id}>
          <div className="mb-1 flex justify-between gap-2 tabular-nums">
            <span className="font-mono">#{row.id}</span><span>{t("{{n}} 次", { n: row.calls })} · {number(row.rate)} {t("次/s")}</span>
          </div>
          <Meter value={row.rate} max={Math.max(v.repeatRate, rate.limit ?? 0)} warning={warn(rate,row.rate)} />
        </div>) : <p className="text-fg-muted">{v.repeatRate == null ? hint("repeatRate") : t("可比指纹没有新增执行")}</p>}
        <p className="leading-5 text-fg-muted">{t("比较两次采样中重合的语句指纹，每次最多 128 个。高频也可能来自正常业务，无法确认脚本死循环。")}</p>
      </div>}
      {!rate && !once && <p className="text-12 text-fg-muted">{t("可在编辑中勾选单一指纹最高执行频率，观察重复调用。")}</p>}
    </div>
    <div className="min-w-0 space-y-2">
      <div className="flex flex-wrap justify-between gap-1"><h3 className="font-semibold">{t("访问 IP 分布")}</h3>
        {v.clientSessions != null && <span className="text-12 text-fg-muted">{t("{{n}} 个可见连接", { n: v.clientSessions })}</span>}</div>
      {!clients ? <p className="text-12 leading-5 text-fg-muted">{t("未开启来源统计。在值守设置的「访问来源」中勾选「按来源统计连接」。")}</p> :
        v.clientSessions == null ? <p className="text-12 text-fg-muted">{hint("clientSessions")}</p> : <>
          {v.clientSessions === 0 && <p className="text-12 text-fg-muted">{t("本次未观察到其他客户端连接")}</p>}
          {last.clients?.map(c => <div className="space-y-1" key={c.ip}>
            <div className="flex justify-between gap-2 text-12"><Address ip={c.ip} /><b>{c.count}</b></div>
            <Meter value={c.count} max={v.clientSessions} />
          </div>)}
          {!!last.unresolved && <p className="text-12">{t("本地连接或未返回 IP")} · {last.unresolved}</p>}
        </>}
      <p className="text-12 leading-5 text-fg-muted">{t("显示采样时可见的前 8 个 IP。代理或隧道可能隐藏真实来源，短连接可能漏采。归属地为离线估算。")}</p>
    </div>
  </div>;
}

export function DatabaseReadings({ metrics, history, once }: Readings & { once?: boolean }) {
  const { t } = useTranslation();
  const [key, setKey] = useState("latency");
  const last = history[history.length - 1];
  if (!last || !metrics.length) return null;
  const available = metrics.filter(m => last.values[m.key] != null);
  const unseen = metrics.filter(m => last.values[m.key] == null);
  const na = unseen.filter(m => skipped.has(reason(last, m.key))).length;
  const waiting = unseen.filter(m => reason(last, m.key) === "waiting").length;
  const missing = unseen.length - na - waiting;
  const missingGroups = new Map<string, string[]>();
  for (const m of unseen) {
    const why = reason(last, m.key);
    missingGroups.set(why, [...missingGroups.get(why) ?? [], t(m.title)]);
  }
  const choices = metrics.filter(m => history.some(p => p.values[m.key] != null));
  const current = choices.find(m => m.key === key) ?? choices[0] ?? metrics[0];
  const top = [...new Set([...available.filter(m => warn(m,last.values[m.key])).map(m => m.key),
    "latency", "utilization", "active", "waits", "memPct", "memory", "size", "tables", "connections", "free", "ops",
    ...available.map(m => m.key)])].map(k => available.find(m => m.key === k)).filter((m): m is Metric => !!m).slice(0,4);
  const groups = [...new Set(available.map(m => m.group))];
  return <section className="@container mb-6 min-w-0 space-y-3 text-13">
    <header className="flex flex-wrap items-center justify-between gap-2" role={once ? "status" : undefined}>
      <h2 className="text-14 font-semibold">{once ? t("单次检查") : t("采样趋势")}</h2>
      <span className="text-12 text-fg-muted">{once ? t("本次检查不写入趋势，不发通知。") :
        t("最近 {{n}} 次成功采样", { n: history.length })} · {dateText(last.at)}</span>
    </header>
    <div className="grid min-w-0 grid-cols-1 gap-1 @[300px]:grid-cols-2 @[620px]:grid-cols-4">
      {top.map(m => {
        const value = last.values[m.key];
        const warning = warn(m,value);
        const limit = m.limit == null ? t("仅记录") : t("告警阈值") + " ≥ " + format(m,m.limit);
        return <button key={m.key} type="button" aria-pressed={current.key === m.key} onClick={() => setKey(m.key)}
          title={t(m.title) + " · " + limit}
          className="flex min-w-0 flex-col items-start gap-0.5 rounded-lg px-3 py-2 text-left hover:bg-fg/[0.05] aria-pressed:bg-fg/[0.09] aria-pressed:text-fg">
          <span className="text-12 text-fg-muted">{t(m.title)}</span>
          <strong className={"break-all text-[17px] font-semibold tabular-nums " + (warning ? "text-warning" : "")}>{format(m,value)}</strong>
        </button>;
      })}
    </div>
    <div className="grid items-center gap-x-5 gap-y-2 px-1 [grid-template-columns:repeat(auto-fit,minmax(min(100%,285px),1fr))]">
      <div className="min-w-0 space-y-2">
        <Select value={current.key} ariaLabel={t("趋势指标")} onChange={setKey}
          options={choices.map(m => ({ value: m.key, label: t(m.title) }))} />
        <Trend metric={current} history={history} />
      </div>
      <Coverage available={available.length} missing={missing} na={na} waiting={waiting} />
    </div>
    {!!unseen.length && <details className="rounded-xl bg-fg/[0.035] px-3.5 py-2.5 text-12">
      <summary className="cursor-pointer leading-5">
        <span className={missing ? "font-medium text-warning" : "text-fg-muted"}>{t("指标说明")} · {unseen.length}</span>
        <span className="ml-3 text-fg-muted">{[...missingGroups.keys()].slice(0, 2).map(k => t(reasons[k] || reasons.missing)).join(" / ")}{missingGroups.size > 2 && " …"}</span>
      </summary>
      {[...missingGroups].map(([id,names]) => <div key={id} className="mt-2 border-t border-fg/10 pt-2 leading-5">
        <p className="font-medium">{names.join(" · ")}</p>
        <p className="text-fg-muted">{t(reasons[id] || reasons.missing)}</p>
      </div>)}
    </details>}
    <Activity metrics={metrics} history={history} once={once} />
    <details className="border-y border-fg/10 py-3">
      <summary className="cursor-pointer font-medium">{t("全部可读指标")} <span className="ml-1 text-12 tabular-nums text-fg-muted">{available.length}</span></summary>
      <div className="mt-4 grid items-start gap-x-6 gap-y-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,290px),1fr))]">
        {groups.map(group => <div key={group} className="min-w-0">
          <h4 className="mb-1 text-12 font-medium text-fg-muted">{t(group)}</h4>
          {available.filter(m => m.group === group).map(m => {
            const v = last.values[m.key];
            return <div key={m.key} className="flex items-center justify-between gap-3 border-b border-fg/[0.06] py-2 last:border-0">
              <span className="min-w-0">{t(m.title)}{m.limit != null && <span className="ml-2 inline-block text-11 text-fg-muted">≥ {format(m,m.limit)}</span>}</span>
              <span className={"shrink-0 text-right font-medium tabular-nums " + (warn(m,v) ? "text-warning" : "")}>{format(m,v)}</span>
            </div>;
          })}
        </div>)}
      </div>
    </details>
  </section>;
}

