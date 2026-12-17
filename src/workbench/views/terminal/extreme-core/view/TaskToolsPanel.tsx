import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Modal } from "@/components/ui/modal";
import { useExtremeStore } from "@/stores/extreme-store";
import { opsApi } from "@/api/ops-api";
import { deployStepOutcome } from "../step-state";
import { isTerminal, statusLabel } from "../task";
import type { TaskCardModel } from "../task-view";
import { stepProgress } from "../task-view";
import type { TaskTools } from "./use-task-tools";
import { useOpsLanguage } from "./ops-language";
import { ChatActions } from "./TaskActions";
import { TaskRunResult } from "../TaskRunResult";
import { StepSkill } from "../StepSkill";
import { McpOutput } from "./McpInspector";

const btn = "rounded-md px-2 py-1 text-11 text-accent hover:bg-accent/10 disabled:opacity-40";
const field = "min-w-0 rounded-md border border-line bg-surface-1 px-2 py-1.5 text-12 text-fg";
const card = "space-y-1.5 rounded-xl border border-line/70 p-3";
function when(time: number) {
  return new Date(time).toLocaleString();
}

export function TaskToolsPanel({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  const { panel, open, close } = tools;
  const tabs = [
    ["tasks", l("任务总览", "Tasks")],
    ["tools", l("调用与报告", "Calls and reports")],
    ["library", l("模板与定时", "Templates and schedules")],
    ["history", l("版本与分支", "Versions and branches")],
    ["usage", l("模型用量", "Usage")],
  ] as const;
  const jobs = tools.jobs.filter((j) => j.state === "armed" || j.state === "missed" || j.state === "failed");
  return (
    <>
      <button
        type="button"
        className="rounded-full px-2 py-1 text-11 text-fg-muted hover:bg-fg/5"
        onClick={() => open(jobs.length ? "library" : "tasks")}
      >
        {l("任务工具", "Task tools")}
        {jobs.length ? " · " + jobs.length : ""}
      </button>
      {panel && (
        <Modal open title={l("任务工具", "Task tools")} width={740} onClose={close}>
          <div className="flex flex-wrap gap-1 border-b border-line pb-2">
            {tabs.map(([tab, label]) => (
              <button
                key={tab}
                type="button"
                className={btn + (panel.tab === tab ? " bg-accent/10 font-medium" : " text-fg-muted")}
                aria-pressed={panel.tab === tab}
                onClick={() => open(tab)}
              >
                {label}
              </button>
            ))}
          </div>
          <div className="mt-3 max-h-[60vh] space-y-2 overflow-auto text-12 text-fg">
            {panel.tab === "tasks" && <Overview tools={tools} />}
            {panel.tab === "tools" && <Calls tools={tools} taskId={panel.taskId} />}
            {panel.tab === "library" && <Library tools={tools} />}
            {panel.tab === "history" && <Versions tools={tools} />}
            {panel.tab === "usage" && <Usage tools={tools} />}
          </div>
        </Modal>
      )}
    </>
  );
}

function Overview({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  const { t } = useTranslation();
  const tasks = useExtremeStore((s) => s.tasks);
  const all = Object.values(tasks).sort(
    (a, b) => Number(isTerminal(a.status)) - Number(isTerminal(b.status)) || b.updatedAt - a.updatedAt,
  );
  const groups = new Map<string, TaskCardModel[]>();
  for (const task of all) {
    const id = task.serverId || task.sessionId || task.id;
    if (!groups.has(id)) groups.set(id, []);
    groups.get(id)!.push(task);
  }
  if (!all.length) return <p>{l("当前没有任务", "No tasks loaded")}</p>;
  return (
    <>
      {[...groups].map(([id, list]) => {
        const active = list.filter((t) => !isTerminal(t.status)).length;
        const failed = list.filter((t) => t.status === "failed").length;
        return (
          <div key={id} className={card}>
            <div className="flex flex-wrap justify-between gap-1">
              <strong title={id}>{list[0].server || id}</strong>
              <span>
                {l("进行中", "Active")} {active} · {l("失败", "Failed")} {failed} · {l("总计", "Total")}{" "}
                {list.length}
              </span>
            </div>
            {list.map((task) => {
              const p = stepProgress(task.steps);
              const owner = task.workspaceId;
              return (
                <button
                  type="button"
                  key={task.id}
                  className="flex w-full items-center gap-2 rounded-md p-1 text-left hover:bg-fg/5"
                  disabled={!owner}
                  onClick={() => {
                    const state = useExtremeStore.getState();
                    if (owner === tools.workspaceId) tools.open("tools", task.id);
                    else if (owner && state.workspaces.some((w) => w.id === owner)) {
                      tools.close();
                      state.openWorkspace(owner);
                    }
                  }}
                >
                  <span className="truncate">{task.goal || task.title}</span>
                  <span className="ml-auto shrink-0 text-fg-muted">
                    {t(statusLabel(task.status))} · {p.done}/{p.total}
                  </span>
                </button>
              );
            })}
          </div>
        );
      })}
    </>
  );
}

function Result({ value }: { value: string }) {
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    parsed = null;
  }
  if (parsed && typeof parsed === "object")
    return (
      <McpOutput
        result={Array.isArray(parsed) ? { structuredContent: parsed } : (parsed as Record<string, unknown>)}
      />
    );
  return <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-all text-11">{value}</pre>;
}

function Calls({ tools, taskId }: { tools: TaskTools; taskId?: string }) {
  const l = useOpsLanguage();
  const { t } = useTranslation();
  const [target, setTarget] = useState(taskId || "");
  const [filter, setFilter] = useState("");
  const [mcp, setMcp] = useState(false);
  const [notice, setNotice] = useState("");
  const calls = tools.own
    .filter((a) => !target || a.id === target)
    .flatMap((task) =>
      task.steps
        .filter(
          (s) =>
            s.category !== "internal" &&
            (!mcp || s.sourceTool?.startsWith("mcp__") || s.command?.startsWith("mcp://")),
        )
        .filter((s) =>
          [s.title, s.sourceTool, s.command, s.server, task.server]
            .join(" ")
            .toLowerCase()
            .includes(filter.trim().toLowerCase()),
        )
        .map((step) => ({ task, step, outcome: deployStepOutcome(step, { ended: isTerminal(task.status) }) })),
    );
  const selected = tools.own.find((task) => task.id === target);
  const completed = calls.filter((c) => c.outcome === "success" || c.outcome === "failed");
  const timed = completed.flatMap(({ step }) => (step.elapsedMs != null ? [step.elapsedMs] : []));
  const ok = completed.filter((c) => c.outcome === "success").length;
  const rate = completed.length ? ((100 * ok) / completed.length).toFixed(1) + "%" : "—";
  async function exportReport() {
    const lines = [
      "# BLS-OPS · " + when(Date.now()),
      l("当前筛选范围，省略原始参数和输出。", "Filtered view. Raw arguments and output omitted."),
      l("成功率", "Success rate") + " " + rate,
    ];
    for (const task of tools.own.filter((a) => !target || a.id === target)) {
      const steps = calls.filter((c) => c.task.id === task.id);
      if (!steps.length && (mcp || filter.trim())) continue;
      lines.push(
        "## " + task.server + " · " + task.title,
        when(task.createdAt) + " · " + t(statusLabel(task.status)),
        task.goal,
        task.result,
        task.outcome?.reason || "",
      );
      for (const { step, outcome } of steps)
        lines.push(
          "- " +
            (step.server || task.server) +
            " · " +
            step.title +
            " · " +
            outcome +
            " · " +
            (step.elapsedMs == null ? "—" : step.elapsedMs + " ms"),
        );
    }
    try {
      setNotice((await opsApi.extremeExportReport(lines.join("\n\n"))) ? l("已导出", "Exported") : "");
    } catch (e) {
      setNotice(String(e));
    }
  }
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <select
          aria-label={l("选择任务", "Select task")}
          className={field + " max-w-60"}
          value={target}
          onChange={(e) => setTarget(e.target.value)}
        >
          <option value="">{l("当前对话全部任务", "All tasks in chat")}</option>
          {tools.own.map((task) => (
            <option key={task.id} value={task.id}>
              {task.goal || task.title}
            </option>
          ))}
        </select>
        <input
          className={field + " flex-1"}
          placeholder={l("查找工具或操作", "Filter tools and steps")}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
        <label>
          <input type="checkbox" checked={mcp} onChange={(e) => setMcp(e.target.checked)} /> MCP
        </label>
        <button type="button" className={btn} disabled={!tools.own.length} onClick={() => void exportReport()}>
          {l("导出报告", "Export report")}
        </button>
      </div>
      <p className="text-fg-muted">
        {l("已知结果", "Known outcomes")} {completed.length} · {l("成功率", "Success rate")} {rate} ·{" "}
        {l("平均耗时", "Mean duration")}{" "}
        {timed.length ? Math.round(timed.reduce((a, b) => a + b, 0) / timed.length) + " ms" : "—"}
      </p>
      {notice && <p role="status">{notice}</p>}
      {selected && (
        <div className={card}>
          <p className="break-words">{selected.goal}</p>
          <p className="break-words text-fg-muted">{selected.result}</p>
          <ChatActions.Provider value={tools.actions}>
            <TaskRunResult task={selected} />
          </ChatActions.Provider>
        </div>
      )}
      {!calls.length && <p>{l("暂无匹配的操作记录", "No matching operations")}</p>}
      {calls.map(({ task, step, outcome }) => (
        <details key={task.id + ":" + step.id} className={card}>
          <summary className="cursor-pointer break-all">
            <StepSkill steps={[step]} />{" "}{step.title} · {step.server || task.server} · {outcome}{" "}
            {step.elapsedMs != null && " · " + step.elapsedMs + " ms"}
          </summary>
          <p className="break-all text-fg-muted">
            {when(task.createdAt)} · {step.sourceTool || step.kind} · {step.risk}{" "}
            {step.exitCode != null && " · exit " + step.exitCode}
          </p>
          <p className="whitespace-pre-wrap break-all">{step.detail}</p>
          {step.command && <code className="block whitespace-pre-wrap break-all">{step.command}</code>}
          {step.stdout && <Result value={step.stdout} />}
          {step.stderr && (
            <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-all text-warning">
              {step.stderr}
            </pre>
          )}
          {step.truncated && <p>{l("输出已截断", "Output truncated")}</p>}
          {(step.stdout || step.stderr) && (
            <button
              type="button"
              className={btn}
              onClick={() =>
                tools.insert(
                  JSON.stringify({
                    server: step.server || task.server,
                    task: task.id,
                    step: step.title,
                    excerpt: (step.stdout || step.stderr || "").slice(0, 2000),
                  }),
                )
              }
            >
              {l("引用结果到草稿", "Quote result in draft")}
            </button>
          )}
        </details>
      ))}
    </>
  );
}

function Library({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  const [text, setText] = useState(tools.draft);
  const [date, setDate] = useState("");
  const time = Date.parse(date);
  const server = useExtremeStore((s) => s.server);
  return (
    <>
      <strong>
        {server} · {l("仅保存正文，模板存在本机，请勿填写密钥", "Local text templates only. Omit secrets.")}
      </strong>
      <textarea
        className={field + " w-full"}
        rows={4}
        value={text}
        placeholder={l("输入任务内容", "Task instructions")}
        onChange={(e) => setText(e.target.value)}
      />
      <div className="flex flex-wrap items-center gap-2">
        <button
          className={btn}
          type="button"
          disabled={!text.trim() || !tools.serverId}
          onClick={() => tools.save(text)}
        >
          {l("收藏为模板", "Save template")}
        </button>
        <input
          className={field}
          type="datetime-local"
          aria-label={l("本地时间", "Local time")}
          value={date}
          onChange={(e) => setDate(e.target.value)}
        />
        <button
          className={btn}
          type="button"
          disabled={!text.trim() || !(time > Date.now()) || !tools.workspaceId || !tools.serverId}
          onClick={() => {
            tools.schedule(text, time);
            setDate("");
          }}
        >
          {l("预约一次只读执行", "Schedule one read-only run")}
        </button>
      </div>
      <p className="text-11 text-fg-muted">
        {l(
          "按本机时间执行，仅本次打开期间有效。需原对话处于超能模式、连接和模型未变且空闲。错过 1 分钟不补发，不携带附件或外接 MCP。",
          "Local time, current app session only. Requires this idle chat in Extreme Mode with the same connection and model. Skips after one minute. No attachments or external MCP.",
        )}
      </p>
      {tools.jobs.map((j) => (
        <div className={card} key={j.id}>
          <p>
            {when(j.when)} · {j.selection.model} ·{" "}
            {
              {
                armed: l("已预约", "Scheduled"),
                missed: l("已错过", "Missed"),
                sent: l("已发送", "Sent"),
                sending: l("发送中", "Sending"),
                failed: l("未发送", "Not sent"),
              }[j.state]
            }
          </p>
          <p className="break-words">{j.text}</p>
          <button
            className={btn}
            type="button"
            disabled={j.state === "sending"}
            onClick={() => tools.cancel(j.id)}
          >
            {j.state === "armed" ? l("取消预约", "Cancel run") : l("移除记录", "Dismiss")}
          </button>
        </div>
      ))}
      {tools.favorites.map((f) => (
        <div className={card} key={f.id}>
          <p className="whitespace-pre-wrap break-words">{f.text}</p>
          <button className={btn} type="button" onClick={() => tools.insert(f.text)}>
            {l("插入草稿", "Insert")}
          </button>
          <button className={btn} type="button" onClick={() => setText(f.text)}>
            {l("用于定时", "Use for schedule")}
          </button>
          <button className={btn} type="button" onClick={() => tools.remove(f.id)}>
            {l("取消收藏", "Remove")}
          </button>
        </div>
      ))}
    </>
  );
}

function Versions({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  return (
    <>
      <p>
        {l(
          "从指定消息创建同服务器的新对话。仅复制截至该处的文字，不复制授权、附件和运行状态。",
          "Fork the text up to a message on this server. Permissions, attachments and live tasks are excluded.",
        )}
      </p>
      {tools.messages
        .map(
          (msg, i) =>
            msg.text.trim() && (
              <div className={card} key={msg.id}>
                <p className="text-fg-muted">
                  {msg.role} · {msg.createdAt ? when(msg.createdAt) : "—"}
                </p>
                <p className="max-h-28 overflow-auto whitespace-pre-wrap break-words">{msg.text}</p>
                <button className={btn} type="button" disabled={tools.blocked} onClick={() => tools.branch(i)}>
                  {l("从此处分支", "Branch here")}
                </button>
                <button className={btn} type="button" onClick={() => tools.insert(msg.text)}>
                  {l("插入草稿", "Insert")}
                </button>
                {msg.role === "user" && (
                  <button className={btn} type="button" onClick={() => tools.save(msg.text)}>
                    {tools.favorites.some((f) => f.text === msg.text.trim())
                      ? l("已收藏", "Saved")
                      : l("收藏为模板", "Save template")}
                  </button>
                )}
              </div>
            ),
        )
        .reverse()}
    </>
  );
}

function Usage({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  const usage = useExtremeStore((s) => s.taskUsage);
  const groups = new Map<string, { input: number; output: number; requests: number }>();
  const seenRuns = new Set<string>();
  for (const task of tools.own) {
    for (const step of task.steps) {
      const u = step.childUsage;
      const run = step.childRun;
      if (!u || !run || seenRuns.has(run.id)) continue;
      seenRuns.add(run.id);
      const entry = groups.get(run.model) || { input: 0, output: 0, requests: 0 };
      entry.input += u.inputTokens;
      entry.output += u.outputTokens;
      entry.requests += u.requests;
      groups.set(run.model, entry);
    }
  }
  const ids = new Set([...tools.own.map((task) => task.id), ...tools.messages.map((m) => m.taskId)]);
  for (const id of ids) {
    if (!id || !usage[id]?.cumulative) continue;
    const model =
      tools.messages.find((m) => m.taskId === id && m.model)?.model || l("模型未知", "Unknown model");
    const entry = groups.get(model) || { input: 0, output: 0, requests: 0 };
    const u = usage[id].cumulative;
    entry.input += u.inputTokens;
    entry.output += u.outputTokens;
    entry.requests += u.requests;
    groups.set(model, entry);
  }
  return (
    <>
      <p>
        {l(
          "按主任务及有独立运行记录的子代理累计估算。单价按每百万 Token 填写，未计缓存折扣及税费。",
          "Includes the main task and recorded subagent runs. Enter rates per million tokens. Excludes cache discounts and taxes.",
        )}
      </p>
      {!groups.size && <p>{l("暂无用量记录", "No usage data")}</p>}
      {[...groups].map(([model, row]) => (
        <Cost key={model} model={model} {...row} />
      ))}
    </>
  );
}
function Cost({
  model,
  input,
  output,
  requests,
}: {
  model: string;
  input: number;
  output: number;
  requests: number;
}) {
  const l = useOpsLanguage();
  const key = "bls-ops.prices.v1." + model;
  const [prices, set] = useState<string[]>(() => {
    try {
      const value = JSON.parse(localStorage.getItem(key) || "[]");
      if (Array.isArray(value) && value.length === 2 && value.every((p) => typeof p === "string")) return value;
    } catch {}
    return ["", ""];
  });
  const cost = prices.every((p) => p !== "" && Number.isFinite(Number(p)) && Number(p) >= 0)
    ? (input * Number(prices[0]) + output * Number(prices[1])) / 1e6
    : null;
  return (
    <div className={card}>
      <strong>
        {model} · {requests} {l("次请求", "requests")}
      </strong>
      <p>
        {l("输入", "Input")} {input.toLocaleString()} · {l("输出", "Output")} {output.toLocaleString()} ·{" "}
        {l("估算费用", "Estimated cost")} {cost == null ? "—" : cost.toFixed(6)}
      </p>
      <div className="flex flex-wrap gap-2">
        {[l("输入单价", "Input rate"), l("输出单价", "Output rate")].map((label, i) => (
          <label key={i}>
            {label}{" "}
            <input
              className={field + " w-28"}
              type="number"
              step="any"
              min="0"
              value={prices[i]}
              onChange={(e) => {
                const next = [...prices];
                next[i] = e.target.value;
                set(next);
                try {
                  localStorage.setItem(key, JSON.stringify(next));
                } catch {}
              }}
            />
          </label>
        ))}
      </div>
    </div>
  );
}
