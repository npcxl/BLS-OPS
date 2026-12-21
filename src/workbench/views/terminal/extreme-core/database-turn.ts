import { listen } from "@tauri-apps/api/event";
import { opsApi } from "@/api/ops-api";
import type { ContextUsage } from "@/api/types/agent";
import type { DatabaseGrant, DbDatabase, DbTable, DbTableDetail } from "@/api/types/database";
import { i18n } from "@/i18n";
import { useExtremeStore, type ExtremeMessage } from "@/stores/extreme-store";
import { parseAction, splitDatabaseReply, streamedProse, type Action, type Target } from "./database-actions";
import { completedDatabaseUsage, databaseBudget, databaseUsage } from "./database-context-usage";
import type { TaskCardModel } from "./task-view";
import { signalOperation } from "./operation-feedback";
import type { DeployStep } from "./deploy-plan";
import { finishToolBatch, partsText, stepPartId, type MessagePart, type MessageStepPart } from "./message-parts";

type CardRow = {
  name: string; kind: string; detail: string; database?: string;
  primary?: boolean; unique?: boolean; nullable?: boolean; estimate?: number | null;
};

export type DatabaseCard = {
  id: string; owner: string; profileId: string; revision: number; connection: string;
  kind: "databases" | "tables" | "schema" | "result" | "scan" | "key" | "expire";
  database?: string; table?: string; rows: CardRow[]; count: number;
  affected?: number; truncated?: boolean; elapsed?: number;
};

export interface DatabasePart {
  kind: "database-card";
  id: string;
  taskId: string;
  card: DatabaseCard;
}

// Older replies sometimes saved a tool request as prose. Render a draft
// only. No approval, result or execution is inferred from old model text.
export function databaseMessageView(message: ExtremeMessage, profile?: Target["profile"]): ExtremeMessage {
  if (message.role !== "assistant" || message.local) return message;
  const protocol = /"tool"|[<＜]|\bDATABASE_RESULT\s*[:：]/i;
  if (!protocol.test(message.text) && !message.parts?.some(p => p.kind === "text" && protocol.test(p.text))) return message;
  const render = (text: string) => {
    const { prose, tool, ambiguous, unsupported, resultEcho } = splitDatabaseReply(text);
    if (resultEcho) return prose || i18n.t("这条回复只包含查询结果摘要，无法据此确认操作是否执行。");
    if (unsupported) return [prose, i18n.t("这一步未执行，未获得新的查询结果。")].filter(Boolean).join("\n\n");
    if (!profile || !tool || ambiguous) return text;
    const action = parseAction(tool, profile);
    if (action?.tool !== "sql") return text;
    const fence = "~".repeat((action.sql.match(/~+/g) ?? []).reduce((max, run) => Math.max(max, run.length + 1), 3));
    return [prose, i18n.t("历史语句，未确认执行"), fence + "sql\n" + action.sql + "\n" + fence].filter(Boolean).join("\n\n");
  };
  const parts = message.parts?.map(p => p.kind === "text" ? { ...p, text: render(p.text) } : p);
  return { ...message, parts, text: parts?.length ? partsText(parts) : render(message.text) };
}

export function actionTitle(action: Action) {
  if (action.tool === "sql") {
    const verb = action.sql.trim().split(/\s+/)[0].toUpperCase();
    const label: Record<string, string> = {
      SELECT: "查询数据", EXPLAIN: "查看执行计划", SHOW: "查看数据库信息", DESC: "查看表结构", DESCRIBE: "查看表结构",
      INSERT: "新增数据", UPDATE: "更新数据", DELETE: "删除数据", CREATE: "新建对象",
      ALTER: "修改表结构", DROP: "删除对象", TRUNCATE: "清空表",
    };
    return label[verb] ? i18n.t(label[verb]) + " · " + verb : i18n.t("执行查询");
  }
  const titles = { databases: "查看数据库", tables: "查看表列表", schema: "查看表结构",
    scan: "扫描键", key: "查看键信息", expire: "设置键过期时间", sql: "执行查询" };
  return [i18n.t(titles[action.tool]), "table" in action ? action.table :
    "database" in action ? action.database : ""].filter(Boolean).join(" · ");
}

// Only metadata goes into history. SQL rows, Redis keys and statements are
// available from the originating live conversation, never from model prose.
export function databaseCard(owner: string, target: Target, action: Action, value: unknown): DatabaseCard {
  const { profile, session } = target;
  const card: DatabaseCard = {
    id: crypto.randomUUID(), owner, profileId: profile.id, revision: profile.updated_at, connection: profile.name,
    kind: action.tool === "sql" ? "result" : action.tool, count: 0, rows: [],
    database: "database" in action ? action.database : "index" in action ? String(action.index) : session?.current_database ?? undefined,
  };
  if (action.tool === "databases" && Array.isArray(value)) {
    card.rows = (value as DbDatabase[]).map(d => ({
      name: d.name, kind: d.system ? "system" : "database", detail: [d.charset, d.collation].filter(Boolean).join(" · "),
    }));
  } else if (action.tool === "tables" && Array.isArray(value)) {
    card.rows = (value as DbTable[]).map(row => ({
      name: row.name, kind: row.kind, detail: row.engine ?? "", estimate: row.estimated_rows,
    }));
  } else if (action.tool === "schema") {
    const schema = value as DbTableDetail;
    if (schema.database !== action.database || schema.table !== action.table) throw new Error(i18n.t("请核对当前数据库"));
    card.table = schema.table;
    card.rows = [
      ...schema.columns.map(c => ({ name: c.name, kind: "column", detail: c.column_type || c.data_type,
        primary: c.primary_key, nullable: c.nullable })),
      ...schema.indexes.map(i => ({ name: i.name, kind: "index", detail: i.columns.map(c => c.name).join(", "),
        primary: i.primary, unique: i.unique })),
    ];
  } else if (action.tool === "sql") {
    const result = value as { results: unknown[]; elapsed_ms?: number; truncated?: boolean };
    const columns = (result.results[0] as { columns?: string[] } | undefined)?.columns ?? [];
    const rows = result.results.filter(Array.isArray);
    card.count = rows.length;
    card.elapsed = result.elapsed_ms;
    card.truncated = result.truncated;
    if (!columns.length) card.affected = (result.results.find(r => r && typeof r === "object" && "affected" in r) as { affected: number } | undefined)?.affected;
    // SHOW TABLES and catalog projections can carry the same metadata as
    // the native list tool. Never manufacture a table from a random first column.
    const col = columns.findIndex(c => /^tables_in_/i.test(c) || /^table_name$/i.test(c));
    const schema = columns.findIndex(c => /^table_schema$/i.test(c));
    const listDatabases = columns.length === 1 && /^database$/i.test(columns[0])
      && /^\s*show\s+databases\s*;?\s*$/i.test(action.sql);
    const tableCounts = schema === 0 && columns.length === 2 && /^table_count$/i.test(columns[1])
      && /^\s*select\s+table_schema\s*,\s*count\s*\(\s*\*\s*\)\s+(?:as\s+)?table_count\s+from\s+information_schema\.tables\s+(?:where\s+table_schema\s+not\s+in\s*\(\s*'[\w]+'(?:\s*,\s*'[\w]+')*\s*\)\s+)?group\s+by\s+table_schema(?:\s+order\s+by\s+table_schema)?\s*;?\s*$/i.test(action.sql)
      && rows.every(r => /^\d+$/.test(String(r[1])));
    if ((listDatabases || tableCounts) && rows.every(r => typeof r[0] === "string")) {
      card.kind = "databases";
      card.database = undefined;
      card.rows = rows.map(r => ({ name: r[0], kind: "database",
        detail: tableCounts ? i18n.t("{{n}} 张表", { n: r[1] }) : "" }));
    } else if (col >= 0 && /^\s*(?:show\s+(?:full\s+)?tables\s*;?\s*$|select\s+(?:table_schema\s*,\s*)?table_name\s+from\s+information_schema\.tables\b(?![\s\S]*\b(?:union|intersect|except|join)\b))/i.test(action.sql)
        && rows.every(r => typeof r[col] === "string" && typeof (schema >= 0 ? r[schema] : card.database) === "string")) {
      card.kind = "tables";
      card.rows = rows.map(r => ({ name: r[col], kind: "table", detail: "", database: schema >= 0 ? r[schema] : card.database }));
    }
  } else if (action.tool === "scan") {
    card.count = (value as { keys: unknown[] }).keys.length;
  }
  if (card.rows.length) card.count = card.rows.length;
  return card;
}

export class DatabaseTurn {
  readonly id = crypto.randomUUID();
  private messageId = crypto.randomUUID();
  private parts: MessagePart[] = [];
  private index = 0;
  get stepId() { return this.current?.id; }
  private started = 0;
  private current?: MessageStepPart;
  private model?: string;
  private usage?: ContextUsage;

  private readonly createdAt = Date.now();
  private requesting = false;

  // Supply the same live task model as SSH without registering SQL with the SSH runner.
  taskCard(server: string): TaskCardModel {
    return { id: this.id, workspaceId: this.owner, source: "agent", kind: "query",
      goal: this.text, title: this.text, server, sessionId: "", result: "", artifacts: [],
      createdAt: this.createdAt, updatedAt: Date.now(),
      status: this.current?.databaseStep?.state === "waiting" ? "confirming" : "running",
      runtimePhase: this.requesting ? "model_requesting" :
        this.current?.databaseStep?.state === "waiting" ? "waiting" : this.current ? "executing" : null,
      steps: this.parts.flatMap(part => part.kind === "step" && part.databaseStep ? [part.databaseStep] : []) };
  }

  constructor(readonly owner: string, readonly text: string, private readonly budget = databaseBudget()) {
    const store = useExtremeStore.getState();
    store.pushMessageTo(owner, { id: crypto.randomUUID(), role: "user", text });
    signalOperation(owner, "sent");
    store.pushMessageTo(owner, { id: this.messageId, role: "assistant", taskId: this.id,
      text: "" });
  }

  resumeAfterInput() {
    this.publish();
    this.messageId = crypto.randomUUID();
    this.parts = [];
    useExtremeStore.getState().pushMessageTo(this.owner, { id: this.messageId, role: "assistant",
      taskId: this.id, text: "" });
  }

  private publish(text = "", interrupted?: "failed" | "cancelled") {
    const parts: MessagePart[] = text ? [...this.parts, { kind: "text", id: "text-" + this.messageId, text }] : this.parts;
    useExtremeStore.getState().patchMessageIn(this.owner, this.messageId, {
      text: partsText(parts), parts, awaitingReply: false, model: this.model, interrupted,
    });
  }

  start(action: Action, target: Target) {
    const stepIndex = this.index++;
    if (this.usage) this.recordUsage({ ...this.usage, toolCalls: this.index });
    this.started = Date.now();
    const label = actionTitle(action);
    this.current = { kind: "step", taskId: this.id, id: stepPartId(this.id, stepIndex), stepIndex, label,
      databaseStep: { id: "agent-" + stepIndex, kind: "tool", state: "running", title: label,
        detail: [target.profile.name, "database" in action ? action.database : target.session?.current_database].filter(Boolean).join(" · "),
        sourceTool: "database_" + action.tool } };
    this.parts = [...this.parts, this.current];
    this.publish();
  }

  phase(state: DeployStep["state"], kind?: DatabaseGrant, blocked?: string) {
    if (!this.current) return;
    const step = this.current.databaseStep!;
    const risk = !kind ? step.risk : kind === "read" ? "read" : kind === "delete" ? "danger" : "write";
    if (state === "running") this.started = Date.now();
    const next: MessageStepPart = { ...this.current, denied: blocked === "user_denied",
      databaseStep: { ...step, state, risk, blocked, category: blocked === "uncertain" ? undefined : blocked ? "denied" : undefined,
        elapsedMs: state === "success" || state === "failed" ? Date.now() - this.started : undefined } };
    this.parts = this.parts.map(p => p === this.current ? next : p);
    this.current = next;
    this.publish();
  }

  explain(text: string) {
    if (!text.trim()) return;
    this.parts = [...this.parts, { kind: "text", id: crypto.randomUUID(), text: text.trimEnd() + "\n\n" }];
    this.publish();
  }

  readFailed() {
    this.phase("failed");
    this.current = undefined;
    this.parts = finishToolBatch(this.parts, this.id);
    this.publish();
  }

  complete(card: DatabaseCard) {
    this.phase("success");
    this.parts = this.parts.map(p => p === this.current ? { ...p, databaseCardId: card.id } : p);
    this.current = undefined;
    this.parts = [...finishToolBatch(this.parts, this.id), {
      kind: "database-card", taskId: this.id, id: card.id, card: { ...card, rows: card.rows.slice(0, 200) },
    }];
    this.publish();
  }

  unverified(text: string) {
    this.phase("skipped", undefined, "uncertain");
    this.publish(text);
    signalOperation(this.owner, "unverified");
  }

  finish(text: string, interrupted?: "failed" | "cancelled") {
    if (this.current && this.current.databaseStep?.state !== "skipped")
      this.phase(interrupted === "cancelled" ? "skipped" : "failed");
    const names = this.parts.flatMap(part => part.kind === "database-card"
      ? part.card.rows.map(r => r.name) : []);
    // Drop a duplicate Markdown listing only when the same names already
    // appear on this turn's verified cards. Keep explanations and other tables.
    if (names.length && !interrupted) {
      const known = new Set(names);
      text = text.replace(/(?:^ *\|[^\n]*\| *$\n?){3,}/gm, table => {
        const rows = table.trim().split("\n").slice(2);
        return rows.length && rows.every(row => row.split("|").some(cell => known.has(cell.trim().replace(/`/g, ""))))
          ? "" : table;
      }).trim();
    }
    this.requesting = false;
    this.publish(text, interrupted);
    signalOperation(this.owner, interrupted === "cancelled" ? "stopped" : interrupted ?? (this.index ? "done" : "replied"));
  }

  private recordUsage(usage: ContextUsage) {
    this.usage = usage;
    useExtremeStore.getState().setTaskUsage(this.id, usage);
  }

  finishResultEcho(readOnly: boolean) {
    const message = this.index
      ? "模型只返回了结果摘要，请查看本轮数据库操作记录。"
      : readOnly ? "当前任务为只读，本轮未执行数据库操作。"
      : "模型只返回了历史结果摘要，本轮未执行数据库操作。";
    this.finish(i18n.t(message));
  }

  async request(messages: Parameters<typeof opsApi.aiChatStream>[0],
    selection: Parameters<typeof opsApi.aiChatStream>[2], signal: AbortSignal) {
    this.requesting = true;
    this.publish();
    const id = crypto.randomUUID();
    let content = "";
    let accepting = true;
    let flush: ReturnType<typeof setTimeout> | undefined;
    const cancel = () => void opsApi.aiChatCancel(id).catch(() => undefined);
    const off = await listen<{ taskId: string; delta: string }>("ai-chat-delta", ({ payload }) => {
      if (!accepting || signal.aborted || payload.taskId !== id) return;
      content += payload.delta;
      // Tool JSON must never flash in the assistant bubble.
      if (content.trim() && !/^[{`]/.test(content.trimStart()) && !flush) {
        flush = setTimeout(() => {
          flush = undefined;
          if (accepting && !signal.aborted) {
            const prose = streamedProse(content);
            if (prose) {
              this.requesting = false;
              this.publish(prose);
            }
          }
        }, 35);
      }
    }).catch(() => undefined);
    try {
      signal.throwIfAborted();
      signal.addEventListener("abort", cancel);
      const usage = databaseUsage(messages, this.budget, this.index, this.usage?.cumulative);
      this.recordUsage(usage);
      const reply = await opsApi.aiChatStream(messages, id, selection);
      signal.throwIfAborted();
      this.model = reply.model;
      this.recordUsage(completedDatabaseUsage(usage, reply));
      return reply.content;
    } finally {
      this.requesting = false;
      accepting = false;
      clearTimeout(flush);
      off?.();
      signal.removeEventListener("abort", cancel);
    }
  }
}
