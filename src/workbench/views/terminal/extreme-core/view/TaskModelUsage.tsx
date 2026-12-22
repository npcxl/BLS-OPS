import { useState } from "react";
import type { ContextUsage, TokenUsage } from "@/api/types/agent";
import { Activity, Bot } from "@/components/icons";
import { useExtremeStore } from "@/stores/extreme-store";
import type { TaskTools } from "./use-task-tools";
import { useOpsLanguage } from "./ops-language";
import { formatModelName } from "@/workbench/model-display";

type Counts = Pick<TokenUsage, "requests" | "inputTokens" | "outputTokens">;
type Breakdown = { reported: Counts; estimated: Counts };
const empty = (): Counts => ({ requests: 0, inputTokens: 0, outputTokens: 0 });
const breakdown = (): Breakdown => ({ reported: empty(), estimated: empty() });
const total = (c: Counts) => c.inputTokens + c.outputTokens;
const number = (value: number) => value.toLocaleString();

function add(target: Counts, entry: Counts) {
  target.requests += entry.requests;
  target.inputTokens += entry.inputTokens;
  target.outputTokens += entry.outputTokens;
}

// Task snapshots are cumulative. A message or step can reference the same run more than once.
export function summarizeUsage(tools: Pick<TaskTools, "own" | "messages">, usage: Record<string, ContextUsage>) {
  const models = new Map<string, Breakdown>();
  const sums = breakdown();
  function collect(u: TokenUsage | undefined, fallback: string) {
    if (!u?.requests) return;
    const rows = Array.isArray(u.byModel) && u.byModel.length ? u.byModel : [{ ...u, model: fallback, estimated: true }];
    for (const row of rows) {
      if (!row?.requests || ![row.requests, row.inputTokens, row.outputTokens].every(n => Number.isSafeInteger(n) && n >= 0)) continue;
      const model = row.model || fallback;
      const group = models.get(model) ?? breakdown();
      const key = row.estimated === false ? "reported" : "estimated";
      add(group[key], row);
      add(sums[key], row);
      models.set(model, group);
    }
  }

  const tasks = new Map<string, string>();
  const children = new Map<string, { model: string; usage: TokenUsage }>();
  for (const task of tools.own) {
    tasks.set(task.id, "");
    for (const { childUsage, childRun } of task.steps) {
      if (!childUsage || !childRun?.id) continue;
      const previous = children.get(childRun.id);
      if (!previous || previous.usage.requests < childUsage.requests) {
        children.set(childRun.id, { model: childRun.model, usage: childUsage });
      }
    }
  }
  for (const msg of tools.messages) {
    if (msg.taskId && !tasks.get(msg.taskId)) tasks.set(msg.taskId, msg.model || "");
  }
  for (const [id, model] of tasks) collect(usage[id]?.cumulative, model);
  for (const [id, child] of children) {
    if (!tasks.has(id) || !usage[id]?.cumulative?.requests) collect(child.usage, child.model);
  }
  return { sums, models: [...models].sort(([, a], [, b]) =>
    total(b.reported) - total(a.reported) || total(b.estimated) - total(a.estimated)) };
}

export function Usage({ tools }: { tools: Pick<TaskTools, "own" | "messages"> }) {
  const l = useOpsLanguage();
  const usage = useExtremeStore(s => s.taskUsage);
  const { sums: { reported, estimated }, models } = summarizeUsage(tools, usage);
  const requests = reported.requests + estimated.requests;
  if (!requests) return (
    <div className="flex flex-col items-center gap-2 py-12 text-center">
      <Activity size={24} className="text-fg-muted" />
      <strong>{l("暂无用量记录", "No usage data")}</strong>
      <p className="text-fg-muted">{l("当前对话收到模型回复后，用量会显示在这里。", "Usage appears here when the model replies in this chat.")}</p>
    </div>
  );
  return (
    <section className="space-y-4 tabular-nums">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium">{l("当前对话 · 模型用量", "This chat · Model usage")}</h3>
        <span className="text-12 text-fg-muted">{l("接口已返回用量", "Usage reported")} · {number(reported.requests)} / {number(requests)} {l("次回复", "replies")}</span>
      </div>
      <dl className="grid grid-cols-[repeat(auto-fit,minmax(112px,1fr))] gap-3 rounded-xl bg-fg/[0.04] px-4 py-3">
        {([
          [l("接口 Token 合计", "Reported tokens"), total(reported)],
          [l("输入", "Input"), reported.inputTokens],
          [l("输出", "Output"), reported.outputTokens],
        ] as const).map(([label, value]) => (
          <div key={label} className="min-w-0">
            <dt className="text-12 text-fg-muted">{label}</dt>
            <dd className="mt-1 break-all text-[20px] font-semibold">{reported.requests ? number(value) : "—"}</dd>
          </div>
        ))}
      </dl>
      {!!estimated.requests && <p className="text-12 leading-5 text-fg-muted">
        {l("有 ", "")}{number(estimated.requests)}{l(" 次回复缺少完整用量，仅列出本地估算，不计入上方合计。", " replies lack complete usage. Local estimates are excluded from the totals above.")}
      </p>}
      <div className="divide-y divide-line/70">
        {models.map(([model, row]) => <ModelRow key={model} model={model} row={row} />)}
      </div>
      <p className="text-12 leading-5 text-fg-muted">{l("统计当前对话的主任务和已记录的子任务。每轮重复发送的上下文会重复计入。", "Includes this chat’s tasks and recorded subagents. Repeated context counts each time it is sent.")}</p>
    </section>
  );
}

function ModelRow({ model, row }: { model: string; row: Breakdown }) {
  const l = useOpsLanguage();
  const key = "bls-ops.prices.v1." + model;
  const [prices, set] = useState<string[]>(() => {
    try {
      const value = JSON.parse(localStorage.getItem(key) || "[]");
      if (Array.isArray(value) && value.length === 2 && value.every(p => typeof p === "string")) return value;
    } catch { /* Optional local preference. */ }
    return ["", ""];
  });
  const { reported } = row;
  const cost = reported.requests && prices.every(p => p.trim() && Number.isFinite(Number(p)) && Number(p) >= 0)
    ? (reported.inputTokens * Number(prices[0]) + reported.outputTokens * Number(prices[1])) / 1e6
    : null;
  return (
    <article className="space-y-2.5 py-3">
      <h4 className="flex min-w-0 items-center gap-2 font-medium">
        <Bot className="shrink-0 text-fg-muted" size={16} /><span className="break-all">{model ? formatModelName(model) : l("模型未知", "Unknown model")}</span>
      </h4>
      {([["reported", l("接口返回", "Reported")], ["estimated", l("本地估算", "Estimated")]] as const).map(([source, label]) => {
        const counts = row[source];
        if (!counts.requests) return null;
        return <div key={source} className="flex flex-wrap items-center gap-x-4 gap-y-1 text-12 text-fg-muted">
          <span className="min-w-24">{label} · {number(counts.requests)} {l("次", "calls")}</span>
          <span>{l("输入", "In")} <b className="font-medium text-fg">{number(counts.inputTokens)}</b></span>
          <span>{l("输出", "Out")} <b className="font-medium text-fg">{number(counts.outputTokens)}</b></span>
          <span className="ml-auto font-medium text-fg">{number(total(counts))} Token</span>
        </div>;
      })}
      {!!reported.requests && model && <details className="text-12 text-fg-muted">
        <summary className="cursor-pointer hover:text-fg">{l("估算费用", "Estimated cost")} · {cost != null && Number.isFinite(cost) ? cost.toFixed(6) : l("设置单价", "Set rates")}</summary>
        <div className="mt-2 space-y-2 rounded-lg bg-fg/[0.035] p-3">
          <p>{l("按每百万 Token 填写单价，仅计算接口返回部分。未计缓存折扣和税费，实际费用以供应商账单为准。", "Rates per million tokens apply only to reported usage. Cache discounts and taxes excluded. Check your provider’s bill for actual charges.")}</p>
          <div className="flex flex-wrap gap-3">
            {[l("输入单价", "Input rate"), l("输出单价", "Output rate")].map((label, i) => (
              <label key={i}>{label}
                <input className="ml-2 w-28 rounded-md border border-line bg-surface-1 px-2 py-1 text-fg"
                  type="number" step="any" min="0" value={prices[i]} onChange={(e) => {
                    const next = [...prices];
                    next[i] = e.target.value;
                    set(next);
                    try { localStorage.setItem(key, JSON.stringify(next)); } catch { /* Session only. */ }
                  }} />
              </label>
            ))}
          </div>
        </div>
      </details>}
    </article>
  );
}
