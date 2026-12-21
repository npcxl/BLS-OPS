import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import ContextMeter, { CompactContextMeter } from "@/components/reactbits/ContextMeter";
import { Tooltip } from "@/components/ui/tooltip";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { ComposerMenu } from "../ComposerMenu";
import type { ComposerPanelProps } from "../ComposerPanel";
import { formatTokens } from "../model-choice";
import { UsageSource } from "./UsageSource";

type Props = Pick<ComposerPanelProps,
  "contextUsage" | "running" | "busy" | "attachmentNames" | "planSteps" | "contextMode" |
  "onContextModeChange" | "onNewWorkspace" | "onClearContext" | "hasContext"
> & {
  budgets?: number[];
  budget?: number | null;
  contextWindow?: number;
  onBudgetChange?: (value: number | null) => void;
};

export function ContextUsageButton({
  budgets = [], budget, contextWindow, onBudgetChange,
  contextUsage, running, busy, attachmentNames = [], planSteps = 0, contextMode,
  onContextModeChange, onNewWorkspace, onClearContext, hasContext,
}: Props) {
  const { t } = useTranslation();
  const reduced = useExtremeSettingsStore(state => state.motion === "reduced");
  const keyboard = useRef(false);
  const usageAnchorRef = useRef<HTMLButtonElement | null>(null);
  const [usageOpen, setUsageOpen] = useState(false);
  const usage = contextUsage && contextUsage.budget > 0 ? contextUsage : null;
  // 支持滚动压缩的任务按当前请求占用显示。旧快照保留其原始口径。
  const compaction = usage?.compaction;
  const database = usage?.source === "database";
  const historyOnly = usage?.source === "database-history";
  const taskTokens = usage ? usage.report.beforeTokens : 0;
  const sentTokens = usage ? usage.report.afterTokens : 0;
  const trimmed = Boolean(
    usage &&
      (sentTokens < taskTokens ||
        usage.report.slimmed > 0 ||
        usage.report.folded > 0 ||
        usage.report.droppedUnits > 0),
  );
  const total = compaction ? sentTokens : taskTokens;
  const usagePercent = usage ? (total / usage.budget) * 100 : 0;
  const usageTone = !usage
    ? undefined
    : usagePercent >= 92
      ? "rgb(var(--danger))"
      : usagePercent >= 75 || (trimmed && !compaction)
        ? "rgb(var(--warning))"
        : undefined;
  const usageSummary = usage
    ? compaction || database || historyOnly
      ? t(historyOnly ? "历史消息约 {{used}} / {{budget}} Token（{{percent}}%）" : "当前上下文约 {{used}} / {{budget}} Token（{{percent}}%）", {
          used: sentTokens.toLocaleString(), budget: usage.budget.toLocaleString(), percent: usagePercent > 0 && usagePercent < 0.1 ? "<0.1" : usagePercent.toFixed(1),
        })
      : trimmed
      ? t("任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）；本轮实际发送 {{sent}}", {
          used: taskTokens.toLocaleString(),
          budget: usage.budget.toLocaleString(),
          percent: usagePercent.toFixed(1),
          sent: sentTokens.toLocaleString(),
        })
      : t("任务对话 {{used}} / {{budget}} token（已占 {{percent}}%）", {
          used: taskTokens.toLocaleString(),
          budget: usage.budget.toLocaleString(),
          percent: usagePercent.toFixed(1),
        })
    : t(running ? "正在计算上下文用量…" : "暂无上下文用量");

  // The breakdown covers the sent request. Older snapshots show the pre-pruning total.
  const data = usage && {
    limit: usage.budget,
    total,
    items: [
      { label: t("会话历史"), tokens: usage.breakdown.history, color: "rgb(var(--accent))" },
      ...(!historyOnly ? [{ label: t("系统提示"), tokens: usage.breakdown.system, color: "rgb(var(--success))" }] : []),
      { label: t(historyOnly ? "结果摘要" : "工具调用与结果"), tokens: usage.breakdown.tools, color: "rgb(var(--warning))" },
      ...(!compaction && taskTokens > sentTokens
        ? [{ label: t("本轮未发送"), tokens: taskTokens - sentTokens, color: "rgb(var(--fg-subtle))" }]
        : []),
    ],
  };

  return (
    <>
      <Tooltip label={usageOpen ? t("本任务上下文与用量") : usageSummary} side="top">
        <button
          ref={usageAnchorRef}
          className="extreme-context-toggle inline-flex h-7 shrink-0 items-center gap-1 rounded-full px-1.5 text-11 tabular-nums text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
          type="button"
          aria-label={t("上下文用量")}
          aria-expanded={usageOpen}
          aria-haspopup="menu"
          onClick={(event) => {
            event.stopPropagation();
            keyboard.current = event.detail === 0;
            setUsageOpen((value) => !value);
          }}
          /* 接近或超过预算 / 已发生裁剪时给清晰视觉提醒。 */
          style={usageTone ? { color: usageTone } : undefined}
        >
          <CompactContextMeter data={data} />
        </button>
      </Tooltip>
      <ComposerMenu
        open={usageOpen}
        onClose={() => setUsageOpen(false)}
        anchor={usageAnchorRef.current}
        label={t("本任务上下文与用量")}
        align="end"
        focusOnOpen={keyboard.current}
        opaque
      >
        {data ? (
          <ContextMeter
            data={data}
            title={t(historyOnly ? "历史消息估算" : "上下文用量")}
            remainingLabel={t(total > data.limit ? "超出输入预算" : historyOnly ? "扣除历史后剩余" : "剩余输入预算")}
            summary={compaction || database || historyOnly ? `≈ ${sentTokens.toLocaleString()} / ${data.limit.toLocaleString()} Token` : usageSummary}
            reducedMotion={reduced}
          />
        ) : (
          <p className="px-2 py-2 text-11 text-fg-muted">{usageSummary}</p>
        )}
        {historyOnly && <p className="px-2 py-1.5 text-11 text-fg-muted">
          {t("仅估算当前预算内保留的对话和结果摘要，不含当时的系统提示和完整工具返回。")}
        </p>}
        {contextUsage && !historyOnly && (
          <div className="space-y-2 px-2 py-1.5 text-11">
            {database ? <div className="text-fg-muted">
              {t("按最近一次数据库请求的输入估算。")} {t("工具调用 {{n}} 次", { n: contextUsage.toolCalls })}
            </div> : <>
            <div>
              <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                {t("用户目标")}
              </p>
              <p className="mt-0.5 line-clamp-2 text-12 text-fg">
                {contextUsage.goal || t("未记录")}
              </p>
            </div>

            <div className="border-t border-line/60 pt-1.5">
              <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                {t("本次材料")}
              </p>
              <ul className="mt-1 space-y-0.5 text-fg-muted">
                <li>
                  {t("附件 {{n}} 个（内容已计入历史）", { n: attachmentNames.length })}
                  {attachmentNames.length > 0 && (
                    <span className="block truncate text-10 text-fg-subtle">
                      {attachmentNames.join("、")}
                    </span>
                  )}
                </li>
                <li>{t("计划步骤 {{n}} 步", { n: planSteps })}</li>
                <li>{t("工具调用 {{n}} 次", { n: contextUsage.toolCalls })}</li>
              </ul>
            </div>

            <div className="border-t border-line/60 pt-1.5">
              <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                {compaction ? t("自动压缩") : t("上下文裁剪")}
                {(trimmed || !!compaction?.count) && (
                  <span className="ml-2 rounded-full bg-fg/[.06] px-1.5 py-0.5 text-fg-muted">{t("已压缩")}</span>
                )}
              </p>
              {compaction ? (
                <div className="mt-1 space-y-1 text-fg-muted">
                  {compaction.count > 0 && (
                    <p>{t("已压缩 {{n}} 次，最近一次约 {{before}} → {{after}} Token", {
                      n: compaction.count,
                      before: compaction.lastBefore.toLocaleString(),
                      after: compaction.lastAfter.toLocaleString(),
                    })}</p>
                  )}
                  <p>{t("下次达到约 {{tokens}} Token 时检查是否需要压缩。", {
                    tokens: compaction.trigger.toLocaleString(),
                  })}</p>
                  <p className="text-10 text-fg-subtle">{t("仅整理发给模型的历史和工具结果，原始对话保留。")}</p>
                  {contextUsage.report.droppedUnits > 0 && <p className="text-warning">
                    {t("本轮受输入预算限制，另有 {{n}} 组历史未发送。", { n: contextUsage.report.droppedUnits })}
                  </p>}
                </div>
              ) : <><p className="mt-1 text-fg-muted">
                {t("L1 瘦身 {{slimmed}} 条 · L2 折叠 {{folded}} 单元 · L3 丢弃 {{dropped}} 单元", {
                  slimmed: contextUsage.report.slimmed,
                  folded: contextUsage.report.folded,
                  dropped: contextUsage.report.droppedUnits,
                })}
              </p>
              <p className="mt-0.5 text-fg-subtle">
                {t("任务对话 {{before}} → 本轮实际发送 {{after}}", {
                  before: formatTokens(contextUsage.report.beforeTokens),
                  after: formatTokens(contextUsage.report.afterTokens),
                })}
              </p></>}
            </div>

            </>}
            <div className="border-t border-line/60 pt-1.5">
              <p className="text-10 font-medium tracking-wide text-fg-subtle uppercase">
                {t("本任务累计")} · <UsageSource usage={contextUsage.cumulative} />
              </p>
              <p className="mt-1 text-fg-muted">
                {t("{{requests}} 次请求 · 输入 {{input}} · 输出 {{output}}", {
                  requests: contextUsage.cumulative.requests,
                  input: formatTokens(contextUsage.cumulative.inputTokens),
                  output: formatTokens(contextUsage.cumulative.outputTokens),
                })}
              </p>
              <p className="mt-1 text-10 leading-4 text-fg-subtle">
                {t("同一段历史会在多次请求里重复计入，所以累计与「当前上下文」不是一回事。")}
              </p>
            </div>
          </div>
        )}
        <div className="space-y-2 border-t border-line/60 px-2 py-2 text-11 text-fg-muted">
          <div role="group" aria-label={t("上下文范围")} className="flex gap-1">
            {(["session", "only", "picked"] as const).map(mode => (
              <button key={mode} type="button" aria-pressed={contextMode === mode}
                className="flex-1 rounded-md px-2 py-1 hover:bg-surface-hover aria-pressed:bg-surface-2 aria-pressed:text-fg"
                onClick={() => { onContextModeChange(mode); setUsageOpen(false); }}>
                {mode === "session" ? t("当前会话") : mode === "only" ? t("仅本条") : t("自选")}
              </button>
            ))}
          </div>
          {onBudgetChange && <div role="group" aria-label={t("上下文长度")} className="flex flex-wrap items-center gap-1">
            <span className="mr-1">{t("上下文长度")}</span>
            {[null, ...budgets].map(value => (
              <button key={value ?? "auto"} type="button" aria-pressed={(budget ?? null) === value}
                className="rounded-md px-2 py-1 hover:bg-surface-hover aria-pressed:bg-surface-2 aria-pressed:text-fg"
                onClick={() => { onBudgetChange(value); setUsageOpen(false); }}>
                {value ? formatTokens(value) : t("自动") + (contextWindow ? " · " + formatTokens(contextWindow) : "")}
              </button>
            ))}
          </div>}
        </div>
        <div className="flex flex-wrap items-center gap-1.5 px-2 pb-1.5">
          {onNewWorkspace && !busy && (
            <button
              type="button"
              onClick={() => {
                setUsageOpen(false);
                onNewWorkspace();
              }}
              className="rounded-md bg-surface-2 px-2 py-1 text-11 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg"
            >
              {t("新开干净上下文")}
            </button>
          )}
          {onClearContext && hasContext && !busy && (
            <button
              type="button"
              onClick={() => {
                setUsageOpen(false);
                onClearContext();
              }}
              className="rounded-md bg-surface-2 px-2 py-1 text-11 text-fg-muted transition-colors hover:bg-surface-hover hover:text-danger"
            >
              {t("清空对话")}
            </button>
          )}
        </div>
      </ComposerMenu>
    </>
  );
}
