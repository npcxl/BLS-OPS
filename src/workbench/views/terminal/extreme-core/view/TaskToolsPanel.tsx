import { MacSegmentGroup } from "@/components/ui/mac-controls";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Activity, Clock, History, ListTodo, ScrollText, Workflow } from "@/components/icons";
import { Usage } from "./TaskModelUsage";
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
import { formatModelName } from "@/workbench/model-display";
import { StepSkill } from "../StepSkill";
import { McpOutput } from "./McpInspector";
import { AutomationTimePicker, useLocalMinute } from "../automation/AutomationTimePicker";

const btn = "rounded-lg px-2.5 py-1.5 text-12 font-medium text-fg hover:bg-fg/[0.06] disabled:opacity-40";
const field = "min-w-0 rounded-lg border border-line bg-surface-1 px-3 py-2 text-13 text-fg";
const card = "space-y-2 rounded-xl border border-line/70 p-4";
function when(time: number) {
  return new Date(time).toLocaleString();
}

export function TaskToolsButton({ expanded, count = 0, inComposer = false, onClick }: {
  inComposer?: boolean;
  expanded: boolean;
  count?: number;
  onClick: () => void;
}) {
  const l = useOpsLanguage();
  return (
    <button
      type="button"
      className={`relative grid ${inComposer ? "size-7" : "size-8"} shrink-0 place-items-center rounded-lg text-fg-muted hover:bg-surface-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent aria-expanded:bg-fg/10`}
      aria-label={l("任务工具", "Task tools")}
      title={l("任务工具", "Task tools")}
      data-testid="sidebar-task-tools"
      aria-haspopup="dialog"
      aria-expanded={expanded}
      onClick={event => {
        if (inComposer) event.stopPropagation(); // PromptBar otherwise refocuses its textarea.
        onClick();
      }}
    >
      <Workflow size={16} aria-hidden="true" />
      {!!count && <span className="absolute -right-0.5 -top-0.5 min-w-3.5 rounded-full bg-fg px-1 text-10 leading-[14px] text-surface-1">{count}</span>}
    </button>
  );
}

export function TaskToolsPanel({ tools }: { tools: TaskTools }) {
  const l = useOpsLanguage();
  const { panel, open, close } = tools;
  const tabs = [
    ["tasks", l("任务总览", "Tasks"), ListTodo],
    ["tools", l("调用与报告", "Calls and reports"), ScrollText],
    ["library", l("模板与定时", "Templates and schedules"), Clock],
    ["history", l("版本与分支", "Versions and branches"), History],
    ["usage", l("模型用量", "Usage"), Activity],
  ] as const;
  return (
    <>
      {panel && (
        <Modal open title={l("任务工具", "Task tools")} size="xl" className="task-tools-dialog" onClose={close}>
          <div className="task-tools-tabs sticky top-0 z-10 flex flex-wrap gap-1 border-b border-line bg-surface-1 pb-2"
            role="group" aria-label={l("任务工具", "Task tools")}>
            <MacSegmentGroup value={panel.tab}>
              {tabs.map(([tab, label, Icon]) => (
                <button
                  key={tab}
                  type="button"
                  className="inline-flex items-center gap-1.5 rounded-lg px-3 py-2 text-13 text-fg-muted hover:bg-fg/[0.04] aria-pressed:bg-fg/[0.07] aria-pressed:font-medium aria-pressed:text-fg"
                  aria-pressed={panel.tab === tab}
                  onClick={() => open(tab)}
                >
                  <Icon size={15} aria-hidden="true" />{label}
                </button>
              ))}
            </MacSegmentGroup>
          </div>
          <div key={panel.tab} className="task-tools-content mt-4 min-h-[min(44vh,320px)] space-y-3 text-13 leading-relaxed text-fg">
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
                  className="flex w-full items-center gap-3 rounded-lg px-2 py-2 text-left hover:bg-fg/5"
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
                  <span className="min-w-0 truncate">{task.goal || task.title}</span>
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
      <dl className="grid grid-cols-3 gap-2 rounded-xl bg-fg/[0.04] px-4 py-3 tabular-nums">
        {[
          [l("已知结果", "Known outcomes"), completed.length],
          [l("成功率", "Success rate"), rate],
          [l("平均耗时", "Mean duration"), timed.length
            ? Math.round(timed.reduce((a, b) => a + b, 0) / timed.length) + " ms" : "—"],
        ].map(([label, value]) => <div key={label}>
          <dt className="text-12 text-fg-muted">{label}</dt>
          <dd className="mt-1 text-16 font-semibold">{value}</dd>
        </div>)}
      </dl>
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
  const [time, setTime] = useState(0);
  const now = useLocalMinute();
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
        <AutomationTimePicker value={time} now={now} onChange={setTime} />
        <button
          className={btn}
          type="button"
          disabled={!text.trim() || !(time > now) || !tools.workspaceId || !tools.serverId}
          onClick={() => {
            tools.schedule(text, time);
            setTime(0);
          }}
        >
          {l("预约一次只读执行", "Schedule one read-only run")}
        </button>
      </div>
      <p className="text-11 text-fg-muted">
        {l(
          "仅本次打开期间有效。需原对话处于 Work 模式、连接和模型未变且空闲。错过 1 分钟不补发，不携带附件或外接 MCP。",
          "Current app session only. Requires this idle chat in Work mode with the same connection and model. Skips after one minute. No attachments or external MCP.",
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
                  {msg.role === "user" ? l("我", "You") : msg.model ? formatModelName(msg.model) : l("助手", "Assistant")} · {msg.createdAt ? when(msg.createdAt) : "—"}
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
