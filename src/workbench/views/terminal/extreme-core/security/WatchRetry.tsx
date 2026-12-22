import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type Watch } from "@/api/security-center";
import { RefreshCw } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { i18n } from "@/i18n";
import { incomplete } from "./DatabaseReadings";
import { isService } from "./WatchTargets";
import {
  canReconnectWatch, recentWatchSample, watchState, watchStates, watchTimeIssue, type SecurityCenterState,
} from "./use-security";

export function coverageGap(watch: Watch, state = watchState(watch)) {
  if (state === "paused") return "";
  if (state === "waiting" || state === "pending") return watchStates[state];
  const timeIssue = watchTimeIssue(watch);
  if (timeIssue) return timeIssue;
  if (state === "review") {
    if (!watch.lastRead) return "尚无采集记录";
    if (!recentWatchSample(watch.lastRead)) return "采集已过期";
    if (isService(watch.source) && watch.checked === 0 && !watch.issue) return "未检查到对象";
    return "采集未确认";
  }
  if (watch.source === "database") {
    return !watch.database || incomplete(watch.database) ? "部分指标未采集" : "";
  }
  // Older clients only recorded matching events. A successful empty read still
  // cannot establish that a log source is producing data.
  const evidence = Math.max(watch.lastLogAt ?? 0, watch.lastEvent);
  if (state === "active" && !isService(watch.source) &&
      (!recentWatchSample(evidence) || evidence > watch.lastRead)) return "新日志未确认";
  return "";
}

const collecting = (w: Watch) => w.collecting || w.lastAttempt === 0;
const eligible = (w: Watch) => !!coverageGap(w) && !canReconnectWatch(w) && !collecting(w);

async function enqueue(watches: Watch[]) {
  const accepted: Watch[] = [];
  let failed = 0;
  for (const watch of watches.filter(eligible)) {
    if (!watch.revision) { failed++; continue; }
    try {
      await securityApi.retryWatch(watch.id, watch.revision);
      accepted.push(watch);
    } catch { failed++; }
  }
  return { accepted, failed };
}

export function WatchRetry({ center, watches }: { center: SecurityCenterState; watches: Watch[] }) {
  const { t } = useTranslation();
  const lock = useRef(false);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<Awaited<ReturnType<typeof enqueue>>>();
  const gaps = watches.filter(w => !!coverageGap(w));
  const ready = gaps.filter(eligible);
  const waiting = gaps.filter(w => !canReconnectWatch(w) && collecting(w)).length;
  const reconnect = gaps.some(canReconnectWatch);
  const reasons = new Set(gaps.map(w => coverageGap(w)));
  const quiet = reasons.has("新日志未确认") || reasons.has("等待审计数据");
  const retry = async () => {
    if (lock.current || !ready.length || !center.ready || center.error) return;
    lock.current = true;
    setBusy(true);
    try {
      setReport(await enqueue(ready));
      await center.refresh();
    } finally {
      setBusy(false);
      lock.current = false;
    }
  };
  if (!gaps.length && !report) return null;
  const recovered = report?.accepted.filter(old => center.data.watches.some(w =>
    w.id === old.id && w.revision === old.revision && w.enabled && w.lastRead > old.lastRead && !coverageGap(w))).length;
  return <div className="my-2 flex flex-wrap items-center gap-2 rounded-lg bg-fg/[0.035] px-3 py-2 text-12 text-fg-muted">
    <div className="min-w-0 flex-1 basis-52 space-y-0.5">
      {!!gaps.length && <p>{t("最近 90 秒内采集依据不足，暂时无法判断这些任务的监控情况。")}</p>}
      {quiet && <p>{t("日志可读但没有确认新记录。重试只读取新增内容，请核对日志路径和写入情况。")}</p>}
      {reasons.has("未检查到对象") && <p>{t("请确认目标服务仍存在，检查名称和筛选范围。")}</p>}
      {reasons.has("部分指标未采集") && <p>{t("打开任务详情，查看哪些指标缺少权限或暂时没有读数。")}</p>}
      {reconnect && <p>{t("SSH 连接异常的任务请先重连，连接恢复后自动采集。")}</p>}
      <div role="status">
        {busy ? t("正在提交重试…") : waiting ? t("等待采集 {{n}} 项", { n: waiting })
          : report && !center.error && report.accepted.length > 0
            ? t("已提交 {{n}} 项，已恢复覆盖 {{ok}} 项。", { n: report.accepted.length, ok: recovered }) : null}
      </div>
      {!!report?.failed && <p role="alert" className="text-warning">{t("{{n}} 项未能提交，请刷新后重试。", { n: report.failed })}</p>}
    </div>
    {(ready.length > 0 || busy) && <Button size="sm" variant="secondary"
      disabled={busy || !center.ready || !!center.error} onClick={() => void retry()}>
      <RefreshCw size={14} className={busy ? "motion-safe:animate-spin" : ""} />
      {t("重试采集")} {ready.length}
    </Button>}
  </div>;
}

export function wantsCoverageRetry(text: string) {
  return /^(?:请|帮我|请帮我)?(?:重试|重新采集|补采)(?:当前服务器的?)?(?:安全中心的?|安全值守的?|值守)?(?:覆盖不足|采集失败)的?(?:项|任务|值守任务)?[。！! ]*$/u.test(text.trim()) ||
    /^(?:please )?retry (?:security )?(?:coverage gaps|failed collections)(?: on (?:this|the current) server)?[.!]?$/i.test(text.trim());
}

export async function retryServerCoverage(serverId: string) {
  const { t } = i18n;
  try {
    const snapshot = await securityApi.snapshot();
    const gaps = snapshot.watches.filter(w => w.serverId === serverId && w.source !== "database" && coverageGap(w));
    if (!gaps.length) return t("当前服务器没有覆盖不足的值守任务。");
    const waiting = gaps.filter(w => !canReconnectWatch(w) && collecting(w)).length;
    const { accepted, failed } = await enqueue(gaps);
    return [
      t("当前服务器有 {{n}} 项覆盖不足，已提交 {{count}} 项重试。采集结果以安全中心为准。", { n: gaps.length, count: accepted.length }),
      waiting > 0 && t("其中 {{n}} 项正在等待采集结果。", { n: waiting }),
      gaps.some(canReconnectWatch) && t("SSH 连接异常的任务请先重连，连接恢复后自动采集。"),
      failed && t("{{n}} 项未能提交，请刷新后重试。", { n: failed }),
    ].filter(Boolean).join("\n");
  } catch { return t("无法读取安全中心数据"); }
}
