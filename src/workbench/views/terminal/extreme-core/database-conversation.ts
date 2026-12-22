import { useEffect, useReducer, useRef } from "react";
import { databaseApi as db } from "@/api/ops-api";
import type { DatabaseGrant, DbTableDetail, DbSessionInfo } from "@/api/types/database";
import { i18n } from "@/i18n";
import { QueryJournal, selectDraft, type DatabaseTab, type QueryTab, type CatalogAction, type HistoryEntry } from "./database-workspace";
import { defaultQueryDatabase } from "../../database/db-engines";
import { QueryStopped, QueryUnknown, type QueryWatch } from "./database-query-watch";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { bounded, CatalogReadError, describeError, execute, grantLabel, instructions, parseAction, splitDatabaseReply, requiredGrant, type Action, type Target } from "./database-actions";
import { databaseBudget, databaseHistory } from "./database-context-usage";
import { syncProfileName } from "./DatabaseTask";
import { actionTitle, databaseCard, DatabaseTurn, type DatabaseCard } from "./database-turn";
import { signalOperation } from "./operation-feedback";
import { queuedSend, type QueuedSend } from "./send-queue";
import type { ModelSelection } from "./model-choice";
import type { ExtremeWorkspace } from "./workspace-history";

type Selection = Pick<ModelSelection, "providerId" | "model"> & Partial<ModelSelection>;
type Proposal = { id: string; turnId?: string; deadline: number; text: string; kind: DatabaseGrant; resolve: (ok: boolean, confirmation?: string) => void };
type Request = { text: string; selection: Selection; context: string; only: boolean; analysisOnly?: boolean };
// Context scope ("only") and permission to dispatch tools are independent.
const analysisOnly = (text: string) =>
  /(?:只|仅)(?:做|进行|作)?\s*分析|(?:不|不要|禁止|不得|勿|别|无需)\s*(?:实际|直接|自动)?\s*(?:执行|运行)|\b(?:analy[sz]e only|analysis only|only analy[sz]e|(?:do not|don't|never)\s+(?:execute|run))\b/i.test(text);
/**
 * 模型有时只预告“我会先查 X / 先从 Y 库开始 / 接下来我将…”却忘了附带 JSON 工具调用，
 * 直接结束本轮会让用户看到“说完要查却什么都没查”。命中此类预告时自动续推一次。
 */
const looksLikeDeferredDatabaseAction = (text: string) => {
  const trimmed = text.trim();
  if (!trimmed || trimmed.length > 420) return false;
  if (/[？?]\s*$/.test(trimmed)) return false;
  return /(?:我会|我将|我先|先从|接下来|下一步|下面(?:会|将|先)?|随后|马上|继续(?:查询|检查|查看|排查|定位|核对)|(?:我)?现在.{0,20}(?:查询|检查|查看|排查|定位|核对|筛选|统计|执行|确认)|逐个检查|按库查看|I(?:'ll| will) (?:now )?(?:check|inspect|query|search|look|start with|run)|Let me (?:check|inspect|query|search|look|run))/i.test(
    trimmed,
  );
};
const state = useExtremeStore.getState;
const t = (key: string) => i18n.t(key);

const monitorStops = {
  manual: "已手动停止",
  failed: "采样失败，监听已停止",
  connection: "连接变化，监听已停止",
  unknown: "采样结果未知，监听已停止",
  stopped: "已停止",
} as const;
type MonitorStop = keyof typeof monitorStops;

type ChatPreview = QueryTab & { database: string };

// A task owns its connection, in-flight approval and query tabs. Only normal chat
// messages and drafts are persisted. A restart always returns to read-only.
export class DatabaseConversation {
  target?: Target;
  error = "";
  connectionNotice = "";
  private draftTarget?: string;
  private pausedTarget?: string;
  review = "";
  private get queueTarget() { return JSON.stringify([this.draftTarget, this.database]); }

  private pauseQueue(reason: string) {
    this.pausedTarget ??= this.queueTarget;
    this.review = reason;
  }

  get canResume() {
    return !!this.target && !this.locked && (!this.queued || this.queueTarget === this.pausedTarget);
  }
  resumeQueue() {
    if (!this.canResume) return;
    if (this.error === this.review) this.error = "";
    this.review = "";
    this.pausedTarget = undefined;
    this.update();
    this.next();
  }
  grants: DatabaseGrant[] = ["read"];
  proposal?: Proposal;
  watch?: QueryWatch;
  private approvalTimeout?: ReturnType<typeof setTimeout>;
  operation?: AbortController;
  connecting = false;
  databases: string[] = [];
  redisVersion?: string | null;
  index = 0;
  pane: DatabaseTab = "query";
  readonly journal = new QueryJournal();
  private drafts = new Map<string, { queries: QueryTab[]; selected: number }>();
  queries: QueryTab[] = [{ id: 1, text: "", result: "" }];
  selected = 1;
  // One chat preview slot, separate from user-created query tabs. Each live
  // card owns its draft, so revisiting it never replays SQL or loses edits.
  preview?: ChatPreview;
  previewActive = false;
  private serial = 1;
  private nextPreview = 1;
  private closed = false;
  private queue: (Request & { id: string; editDraft?: string; createdAt: number })[] = [];
  readonly results = new Map<string, { card: DatabaseCard; result: string; sql?: string; preview?: ChatPreview; schema?: DbTableDetail; scan?: { cursor: number; pattern: string } }>();
  panelCard?: DatabaseCard;
  private trail: DatabaseCard[] = [];
  get canGoBack() { return !!this.trail.length; }
  lastCard?: DatabaseCard;
  pattern = "*";
  interval = 10;
  monitorSource = "";
  sampleCount = 0;
  lastSample?: number;
  lastSampleResult = "";
  readonly statements = new Map<string, string>();
  turn?: DatabaseTurn;

  get queueItems(): QueuedSend[] {
    return this.queue.map(item => queuedSend({
      workspaceId: this.owner, id: item.id, createdAt: item.createdAt, text: item.text, editDraft: item.editDraft,
      selection: { contextBudget: null, effort: "auto", ...item.selection },
      context: item.only ? "only" : "session", picked: [], output: "auto", attachments: [],
    }));
  }
  changeQueue(id: string, action: "remove" | "draft" | "edit" | "up" | "steer", text?: string) {
    const index = this.queue.findIndex(item => item.id === id);
    if (index < 0) return;
    const item = this.queue[index];
    if (action === "draft") item.editDraft = text;
    if (action === "edit" && text?.trim()) {
      item.text = text.trim();
      delete item.editDraft;
    }
    if (action === "remove") this.queue.splice(index, 1);
    if (action === "up" && index > 0) this.queue.splice(index - 1, 0, ...this.queue.splice(index, 1));
    if (action === "steer" && item.editDraft === undefined && this.canSteer) this.send(this.queue.splice(index, 1)[0], "steer");
    this.update();
    if (action !== "steer") this.next();
  }

  matches(card: DatabaseCard) {
    return card.owner === this.owner && card.profileId === this.profileId &&
      state().workspaceId === this.owner && this.target?.profile.updated_at === card.revision && !!this.target;
  }

  get locked() { return this.polling || this.busy || this.listening || this.connecting || !!this.watch; }

  private revealPane() {
    if (state().workspaceId === this.owner && state().paneView === "hidden") state().setPaneView("split");
  }

  openPane(tab: DatabaseTab) {
    this.pane = tab;
    this.revealPane();
    this.update();
    if (tab === "objects" && !this.panelCard && !this.redis) void this.browse();
  }

  showCard(card: DatabaseCard) {
    if (this.owner !== state().workspaceId || card.owner !== this.owner || card.profileId !== this.profileId) return;
    const live = this.results.get(card.id);
    if (card.kind === "result" && live?.sql && this.matches(card) && this.matches(live.card) &&
        (!live.card.database || live.card.database === this.database) &&
        (!live.preview || live.preview.database === this.database)) {
      const preview = live.preview ??= {
        id: -this.nextPreview++, database: this.database, text: live.sql, executed: live.sql, result: live.result,
      };
      // A manual run may have changed the displayed result. Opening the source
      // card again restores its snapshot without replacing the edited draft.
      if (!this.busy) {
        preview.executed = live.sql;
        preview.result = live.result;
      }
      this.preview = preview;
      this.previewActive = true;
      this.openPane("query");
      return;
    }
    this.trail = [];
    this.panelCard = live?.card ?? card;
    this.openPane("objects");
  }

  back() {
    this.panelCard = this.trail.pop();
    this.error = "";
    this.update();
  }

  draftQuery(card: DatabaseCard, database: string, table: string, columns: string[] = []) {
    if (!this.matches(card) || this.redis || !database || !table) return;
    this.newQuery(selectDraft(this.target!.profile.engine, database, table, columns));
  }

  // Direct metadata inspection never starts a model round or sends results off-device.
  async browse(action?: CatalogAction, parent?: DatabaseCard) {
    const target = this.target;
    if (!target || this.locked || this.closed || state().workspaceId !== this.owner) return;
    if (!action) {
      if (this.redis) return;
      action = this.database ? { tool: "tables", database: this.database } : { tool: "databases" };
    }
    if (this.redis !== ("index" in action) || ("index" in action && action.index !== this.index)) return;
    if (parent && !this.matches(parent)) return;
    if (this.pane !== "objects" || (parent && parent.id !== this.panelCard?.id)) {
      this.trail = [];
      this.panelCard = parent;
    }
    this.pane = "objects";
    this.revealPane();
    const old = this.panelCard;
    const op = this.operation = new AbortController();
    this.error = "";
    this.update();
    try {
      const result = await execute(target, action, op.signal, {
        profileId: this.profileId, expected: "read", grants: ["read"], monitoring: false,
        revision: target.profile.updated_at, database: this.redis ? String(this.index) : target.session?.current_database ?? null,
        timeoutMs: useExtremeSettingsStore.getState().databaseTimeoutSeconds * 1000,
      });
      op.signal.throwIfAborted();
      if (this.panelCard === old && this.target === target) {
        const card = databaseCard(this.owner, target, action, result);
        if (parent && parent.kind !== card.kind) this.trail.push(parent);
        if (!parent) this.trail = [];
        this.remember(card, result, action);
        this.panelCard = card;
      }
    } catch (error) {
      if (!op.signal.aborted) this.error = describeError(error);
    } finally {
      this.operation = undefined;
      this.update();
      this.next();
    }
  }

  async inspect(card: DatabaseCard, action: Extract<Action, { tool: "databases" | "tables" | "schema" }>, panel = false) {
    if (!this.matches(card) || this.locked || this.redis) return;
    if (panel) return this.browse(action, card);
    const op = this.operation = new AbortController();
    const goal = actionTitle(action);
    const turn = this.turn = new DatabaseTurn(this.owner, goal);
    this.chatting = true;
    this.error = "";
    this.update();
    try {
      const result = await this.perform(action, op.signal);
      this.lastResult = result;
      turn.finish("");
    } catch (error) {
      turn.finish(describeError(error), op.signal.aborted ? "cancelled" : "failed");
    } finally {
      this.turn = undefined;
      this.chatting = false;
      this.operation = undefined;
      this.update();
      this.next();
    }
  }
  private remember(card: DatabaseCard, result: unknown, action: Action) {
    this.results.set(card.id, { card, result: card.rows.length ? "" : JSON.stringify(result),
      sql: action.tool === "sql" ? action.sql : undefined,
      scan: action.tool === "scan" ? { pattern: action.pattern, cursor: (result as { cursor: number }).cursor } : undefined,
      schema: card.kind === "schema" ? result as DbTableDetail : undefined });
    if (this.results.size > 32) {
      const oldest = Array.from(this.results.keys()).find(id => id !== this.panelCard?.id &&
        (!this.preview || this.results.get(id)?.preview !== this.preview) &&
        !this.trail.some(parent => parent.id === id) && id !== card.id);
      if (oldest) this.results.delete(oldest);
    }
  }
  analysisDraft = false;
  private steering: string[] = [];
  private restrictSteering = false;
  private timer?: ReturnType<typeof setInterval>;
  private subscription?: string;
  private generation = 0;
  listening = false;
  monitor = "";
  channel = "";
  constructor(readonly owner: string, readonly profileId: string, readonly update: () => void) {}

  get sampling() { return this.listening || this.polling; }
  get busy() { return Boolean(this.operation); }
  get engine() {
    return this.target?.profile.engine ?? state().workspaces.find(w => w.id === this.owner)?.databaseEngine;
  }
  get redis() { return this.target?.profile.engine === "redis"; }
  get query() {
    return this.previewActive && this.preview ? this.preview : this.queries.find(q => q.id === this.selected)!;
  }
  selectQuery(id: number) {
    this.previewActive = this.preview?.id === id;
    if (!this.previewActive && this.queries.some(q => q.id === id)) this.selected = id;
    this.update();
  }
  get queued() { return this.queue.length; }
  get name() { return this.target?.profile.name ?? state().workspaces.find(w => w.id === this.owner)?.server; }
  get database() {
    return this.redis ? String(this.index) : this.target?.session?.current_database || (this.target && defaultQueryDatabase(this.target.profile)) || "";
  }
  get endpoint() {
    const p = this.target?.profile;
    return p && (p.engine_options.path || [p.host, p.port].join(":"));
  }
  get phase() { return this.review || this.proposal || this.watch?.slow ? "waiting" : this.busy || this.listening ? "running" : undefined; }

  async connect() {
    if (this.closed || this.locked || this.target) return;
    this.connecting = true;
    this.error = "";
    this.update();
    const rev = ++this.generation;
    try {
      const profile = await db.getProfile(this.profileId);
      if (rev !== this.generation) return;
      if (!profile || profile.id !== this.profileId) throw new Error(t("数据库连接已删除，仅可查看历史对话。"));
      syncProfileName(profile);
      if (profile.engine === "redis") this.redisVersion = (await db.redisConnect(profile.id))?.server_version;
      const session = profile.engine === "redis" ? null : await db.chatConnect(profile.id);
      if (rev !== this.generation || (session && (session.profile_id !== profile.id ||
          session.read_only === false || (session.state && session.state !== "ready"))) || (!session && profile.engine !== "redis")) {
        if (session) await db.disconnect(session.session_id);
        if (rev === this.generation) throw new Error("Database session mismatch");
        return;
      }
      const identity = JSON.stringify([profile.id, profile.updated_at, profile.engine, profile.host, profile.port,
        profile.username, profile.default_database, profile.ssh_server_id, profile.engine_options.path, profile.read_only]);
      if (this.draftTarget && this.draftTarget !== identity) {
        this.clearLocalData();
        this.journal.entries = [];
        this.drafts.clear();
      }
      this.draftTarget = identity;
      this.grants = ["read"];
      this.connectionNotice = "";
      this.target = { profile, session };
      this.index = Number(profile.default_database) || 0;
      if (this.preview && this.preview.database !== this.database) {
        this.preview = undefined;
        this.previewActive = false;
      }
      const saved = this.drafts.get(this.database);
      if (saved) { this.queries = saved.queries; this.selected = saved.selected; }
      else if (this.drafts.size || this.query.text || this.query.result) {
        this.selected = ++this.serial;
        this.queries = [{ id: this.selected, text: "", result: "" }];
      }
      if (session) void this.loadDatabases();
      if (this.pane === "objects") this.pane = "query";
    } catch (err) {
      if (rev === this.generation) this.error = describeError(err);
    } finally {
      if (rev === this.generation) { this.connecting = false; this.update(); }
    }
  }

  // Losing the transport invalidates authorization, not the local query workspace.
  private detach(target: Target, lost: boolean) {
    if (this.closed || this.target !== target) return;
    if (this.queue.length && !this.review) this.pauseQueue(t("连接已变化，队列已暂停。请核对目标和权限。"));
    this.drafts.set(this.database, { queries: this.queries, selected: this.selected });
    this.generation++;
    this.target = undefined;
    this.databases = [];
    this.grants = ["read"];
    this.connecting = false;
    this.connectionNotice = lost ? t("数据库连接已断开，已保留结果，请重新连接。") :
      t("无法确认数据库会话，请重新连接。已保留本轮结果，未重跑语句。");
    if (target.session) void db.disconnect(target.session.session_id).catch(() => undefined);
    this.stopListening("connection");
  }

  async refreshSession() {
    const target = this.target;
    if (!target || this.locked) return;
    this.connecting = true;
    this.error = "";
    this.update();
    try {
      if (target.session) {
        const info = await db.sessionInfo(target.session.session_id);
        if (this.target !== target) return;
        if (!info || info.read_only === false || info.state === "lost" || info.profile_id !== this.profileId ||
            info.session_id !== target.session.session_id || info.current_database !== target.session.current_database) {
          this.detach(target, info?.session_id === target.session.session_id && info.profile_id === this.profileId && info.state === "lost");
          return;
        }
        target.session = info;
      } else {
        const info = await db.profileStatus(this.profileId);
        if (this.target !== target) return;
        if (info.profile_id !== this.profileId || !info.connected) {
          this.detach(target, info.profile_id === this.profileId && !info.connected);
          return;
        }
        this.redisVersion = info.server_version;
      }
    } catch (error) {
      if (this.target === target) { this.detach(target, false); this.error = describeError(error); }
    } finally {
      if (target === this.target) this.connecting = false;
      this.update();
    }
  }

  async loadDatabases() {
    if (!this.target || this.redis) return;
    const rev = this.generation;
    try {
      const list = await db.databases(this.profileId);
      if (rev === this.generation && list) this.databases = list.map(d => d.name);
    } catch (err) {
      if (rev === this.generation) this.error = describeError(err);
    }
    if (rev === this.generation) this.update();
  }

  private clearLocalData() {
    this.panelCard = this.lastCard = undefined;
    this.results.clear();
    this.preview = undefined;
    this.previewActive = false;
    this.statements.clear();
    this.trail = [];
    this.sqlMonitor = undefined;
    this.monitor = this.monitorSource = this.channel = this.lastSampleResult = this.lastResult = "";
    this.pattern = "*";
    this.sampleCount = 0;
    this.lastSample = undefined;
    for (const q of this.queries) { q.result = ""; q.executed = undefined; }
  }

  async choose(database: string) {
    const target = this.target;
    if (this.locked || !target || !database || database === this.database) return;
    const from = this.database;
    this.connecting = true;
    this.error = "";
    this.update();
    try {
      if (this.redis) {
        if (!/^\d+$/.test(database) || !Number.isSafeInteger(Number(database))) throw new Error(t("请核对当前数据库"));
        this.index = Number(database);
      } else if (target.session) {
        const session = await db.useDatabase(target.session.session_id, database);
        if (this.target !== target) return;
        if (session.session_id !== target.session.session_id || session.profile_id !== this.profileId || session.current_database !== database || session.read_only === false || session.state === "lost") {
          this.detach(target, false);
          throw new Error(t("请核对当前数据库"));
        }
        target.session = session;
      }
      this.grants = ["read"];
      this.clearLocalData();
      this.drafts.set(from, { queries: this.queries, selected: this.selected });
      const saved = this.drafts.get(this.database);
      this.selected = saved?.selected ?? ++this.serial;
      this.queries = saved?.queries ?? [{ id: this.selected, text: "", result: "" }];
    } catch (err) { if (!this.closed) this.error = describeError(err); }
    finally { if (this.target === target) this.connecting = false; this.update(); }
    if (this.target === target && this.pane === "objects" && !this.redis && !this.error) void this.browse();
  }

  disconnect(dispose = false) {
    this.closed = dispose;
    if (dispose) this.queue = [];
    else if (this.queue.length) this.pauseQueue(t("连接已变化，队列已暂停。请核对目标和权限。"));
    this.clearLocalData();
    this.journal.entries = [];
    if (dispose) this.drafts.clear();
    else if (this.target) this.drafts.set(this.database, { queries: this.queries, selected: this.selected });
    this.connectionNotice = "";
    this.selected = ++this.serial;
    this.queries = [{ id: this.selected, text: "", result: "" }];
    this.generation++;
    this.stop();
    this.stopListening();
    const id = this.target?.session?.session_id;
    this.target = undefined;
    this.databases = [];
    this.lastResult = "";
    this.monitor = "";
    this.grants = ["read"];
    this.connecting = false;
    if (id) void db.disconnect(id).catch(() => undefined);
    if (!dispose) this.update();
  }

  setGrant(kind: DatabaseGrant, enabled: boolean) {
    if (kind === "read" || !this.target || this.busy ||
        (this.target.profile.read_only && kind !== "listen")) return;
    if (kind === "listen" && !enabled) this.stopListening();
    this.grants = enabled ? [...new Set([...this.grants, kind])] : this.grants.filter(k => k !== kind);
    this.update();
  }

  newQuery(text = "") {
    this.previewActive = false;
    this.pane = "query";
    this.revealPane();
    this.selected = ++this.serial;
    this.queries.push({ id: this.selected, text, result: "" });
    this.update();
  }
  closeQuery(id: number) {
    if (this.busy) return;
    if (id === this.preview?.id) {
      this.preview = undefined;
      this.previewActive = false;
      this.update();
      return;
    }
    this.queries = this.queries.filter(q => q.id !== id);
    if (!this.queries.length) this.newQuery();
    else if (this.selected === id) this.selected = this.queries[this.queries.length - 1].id;
    this.update();
  }
  decide(ok: boolean, confirmation?: string) {
    if (ok && this.proposal?.kind === "delete" && (!confirmation || confirmation !== this.name)) return;
    clearTimeout(this.approvalTimeout);
    this.proposal?.resolve(ok, confirmation);
    this.proposal = undefined;
    this.update();
  }
  stop() {
    this.steering = [];
    this.operation?.abort();
    if (this.proposal) this.decide(false);
  }
  private append(text: string, role: "user" | "assistant" = "assistant", local = false, model?: string) {
    if (!this.closed) state().pushMessageTo(this.owner, { id: crypto.randomUUID(), text, role, local, model });
  }

  private async perform(action: Action, signal: AbortSignal, manual = false, monitoring = false) {
    if (monitoring || (action.tool !== "sql" && action.tool !== "scan"))
      return this.performStep(action, signal, manual, monitoring);
    const entry = this.journal.start(this.database, action.tool === "sql" ? action.sql : action.pattern, manual);
    try {
      const result = await this.performStep(action, signal, manual, false, entry);
      this.journal.finish(entry, result);
      return manual ? result : bounded(JSON.parse(result));
    } catch (error) {
      entry.state = entry.state === "checking" ? "blocked" :
        error instanceof QueryUnknown ? "review" : error instanceof QueryStopped ? "cancelled" : "failed";
      entry.detail = describeError(error).slice(0, 500);
      throw error;
    } finally {
      entry.elapsed ??= Date.now() - entry.started;
    }
  }

  // A failed health check must never abort a finished turn, erase its preview
  // or replay an operation. Only renew a confirmed lost, read-only session.
  private async afterQuery(target: Target, read: boolean, signal: AbortSignal) {
    const old = target.session;
    if (!old || this.target !== target || this.closed) return;
    let info: DbSessionInfo | undefined;
    for (let attempt = 0; attempt < 2; attempt++) {
      try { info = await db.sessionInfo(old.session_id); } catch { /* retry the probe only */ }
      if (info || this.target !== target || this.closed) break;
    }
    if (this.target !== target || this.closed) return;
    const same = info && info.session_id === old.session_id && info.profile_id === this.profileId &&
      info.current_database === old.current_database;
    if (info && same && info.read_only !== false && info.state !== "lost") {
      target.session = info;
      return;
    }
    this.grants = ["read"];
    if (this.queue.length && !this.review) this.pauseQueue(t("连接已变化，队列已暂停。请核对目标和权限。"));
    const mayRenew = read && !signal.aborted && same && info?.state === "lost" &&
      old.read_only === true && old.transaction === "none" && !this.listening;
    this.stopListening("connection");
    let replacement: DbSessionInfo | undefined;
    try {
      if (mayRenew) {
        const profile = await db.getProfile(this.profileId);
        if (profile?.id === target.profile.id && profile.updated_at === target.profile.updated_at &&
            this.target === target && !this.closed && !signal.aborted) {
          replacement = await db.chatConnect(this.profileId);
          if (replacement.session_id !== old.session_id && replacement.profile_id === this.profileId &&
              replacement.read_only && replacement.state === "ready") {
            if (old.current_database && replacement.current_database !== old.current_database) {
              const switched = await db.useDatabase(replacement.session_id, old.current_database);
              if (switched.session_id !== replacement.session_id) throw new Error("Session mismatch");
              replacement = switched;
            }
            if (replacement.current_database === old.current_database && replacement.state === "ready" &&
                replacement.read_only && replacement.profile_id === this.profileId &&
                this.target === target && !this.closed && !signal.aborted) {
              target.session = replacement;
              this.connectionNotice = t("只读连接已恢复，权限已重置，未重新执行语句。");
              return;
            }
          }
        }
      }
    } catch { /* Keep the original outcome and offer explicit reconnect. */ }
    finally {
      if (replacement && target.session !== replacement && replacement.session_id !== old.session_id)
        void db.disconnect(replacement.session_id).catch(() => undefined);
      if (target.session !== old) void db.disconnect(old.session_id).catch(() => undefined);
    }
    this.detach(target, !!same && info?.state === "lost");
  }

  private async performStep(action: Action, signal: AbortSignal, manual: boolean, monitoring: boolean, entry?: HistoryEntry) {
    const target = this.target;
    if (!target || ("index" in action && action.index !== this.index)) throw new Error(t("请核对当前数据库"));
    if (entry) entry.engine = target.profile.engine;
    const turn = !manual ? this.turn : undefined;
    turn?.start(action, target);
    if (turn?.stepId && action.tool === "sql") {
      this.statements.set(turn.stepId, action.sql);
      if (this.statements.size > 32) this.statements.delete(this.statements.keys().next().value!);
    }
    const kind = await requiredGrant(action).catch(error => {
      turn?.phase("skipped", undefined, "query_only");
      throw error;
    });
    signal.throwIfAborted();
    if (entry) entry.kind = kind;
    if (!this.grants.includes(kind) || (monitoring && (kind !== "read" || !this.grants.includes("listen")))) {
      turn?.phase("skipped", kind, "read_only");
      throw new Error(t("未授权，请在输入框下方开启对应权限") + " · " + t(grantLabel[kind]));
    }
    const text = action.tool === "sql" ? action.sql : action.tool === "expire"
      ? "PEXPIRE " + JSON.stringify(action.key) + " " + action.ttlMs : JSON.stringify(action);
    const settings = useExtremeSettingsStore.getState();
    let deleteConfirmation: string | undefined;
    if (kind !== "read" || (!manual && action.tool === "sql" && settings.databaseConfirmRead)) {
      // The workspace may be hidden while approval is pending. Bind to the
      // reviewed connection, not the foreground tab or a mutable session slot.
      const session = target.session && { ...target.session };
      const revision = target.profile.updated_at;
      const approved = await new Promise<boolean>(resolve => {
        this.proposal = { kind, text, id: crypto.randomUUID(), turnId: turn?.id,
          deadline: settings.approvalTimeoutSeconds ? Date.now() + settings.approvalTimeoutSeconds * 1000 : 0,
          resolve: (ok, confirmation) => {
          deleteConfirmation = confirmation;
          resolve(ok);
        } };
        turn?.phase("waiting", kind);
        signalOperation(this.owner, "approval");
        if (settings.approvalTimeoutSeconds > 0) {
          this.approvalTimeout = setTimeout(() => this.decide(false), settings.approvalTimeoutSeconds * 1000);
        }
        this.update();
      });
      signal.throwIfAborted();
      if (!approved) {
        turn?.phase("skipped", kind, "user_denied");
        throw new Error(t("已拒绝执行"));
      }
      if (action.tool === "sql") {
        const sameSession = (info?: DbSessionInfo | null) => !!session && !!info &&
          info.session_id === session.session_id && info.generation === session.generation &&
          info.profile_id === this.profileId && info.current_database === session.current_database;
        const ready = (info?: DbSessionInfo | null) => sameSession(info) && info?.read_only !== false &&
          (info?.state == null || info.state === "ready");
        const unchanged = () => this.target === target && target.profile.id === this.profileId &&
          target.profile.updated_at === revision && ready(target.session);
        const current = session && unchanged()
          ? await db.sessionInfo(session.session_id).catch(() => undefined) : undefined;
        signal.throwIfAborted();
        if (!unchanged() || !ready(current)) {
          turn?.phase("skipped", kind);
          if (this.queue.length && !this.review) this.pauseQueue(t("连接已变化，队列已暂停。请核对目标和权限。"));
          if (unchanged() && sameSession(current) && current?.state === "lost") this.detach(target, true);
          throw new Error(t("无法确认原数据库会话，审批已失效，语句未执行。"));
        }
      }
    }
    try {
      if (entry) { entry.state = "running"; entry.started = Date.now(); }
      turn?.phase("running", kind);
      const result = await execute(target, action, signal, {
        profileId: this.profileId, expected: kind, grants: [...this.grants], monitoring, deleteConfirmation,
        revision: target.profile.updated_at, database: this.redis ? String(this.index) : target.session?.current_database ?? null,
        timeoutMs: Math.min(target.profile.query_timeout_ms || 60000, settings.databaseTimeoutSeconds * 1000),
      }, watch => {
        if (entry && watch?.slow) entry.slow = true;
        this.watch = watch;
        this.update();
      }, !manual);
      if (this.target !== target || this.closed) throw new Error(t("请核对当前数据库"));
      if (turn) {
        const card = databaseCard(this.owner, target, action, result);
        this.remember(card, result, action);
        this.lastCard = card;
        turn.complete(card);
      }
      return entry || monitoring ? JSON.stringify(result) : bounded(result);
    } catch (e) {
      const unknown = e instanceof QueryUnknown ? e :
        e && typeof e === "object" && "stage" in e && e.stage === "outcome_unknown" ? new QueryUnknown() : null;
      if (unknown) {
        this.pauseQueue(unknown.message);
        throw unknown;
      }
      throw e;
    } finally {
      if (action.tool === "sql") await this.afterQuery(target, kind === "read", signal);
    }
  }

  async runQuery(selectedText?: string) {
    if (this.review || !this.target || this.locked) return;
    const q = this.query;
    const sql = (selectedText ?? q.text).trim();
    if (!this.redis && !sql) return;
    const controller = this.operation = new AbortController();
    this.error = "";
    q.executed = sql || "*";
    q.result = t("处理中…");
    this.update();
    try {
      q.result = await this.perform(this.redis ? { tool: "scan", index: this.index, cursor: 0, pattern: sql || "*" }
        : { tool: "sql", sql }, controller.signal, true);
    } catch (e) {
      q.result = e === controller.signal.reason ? t("已停止") : describeError(e);
    } finally {
      this.operation = undefined;
      this.update();
      this.next();
    }
  }

  send(request: Request, mode?: "steer" | "queue") {
    if (this.review || !this.target || this.connecting || this.closed || this.polling || this.listening || !request.text.trim() || (this.watch && !this.busy)) return false;
    request = { ...request, analysisOnly: request.analysisOnly || analysisOnly(request.text + "\n" + request.context) };
    if (this.busy) {
      if (mode === "steer" && this.canSteer) {
        this.restrictSteering ||= !!request.analysisOnly;
        this.steering.push([request.text, request.context].filter(Boolean).join("\n"));
        this.append(request.text, "user");
        signalOperation(this.owner, "added");
      } else {
        this.queue.push({ ...request, id: crypto.randomUUID(), createdAt: Date.now() });
        signalOperation(this.owner, "queued");
      }
      this.update();
    } else void this.chat(request);
    return true;
  }

  private next() {
    if (this.review || this.locked || this.closed || !this.target) return;
    if (this.queue[0]?.editDraft !== undefined) return;
    const next = this.queue.shift();
    if (next) void this.chat(next);
  }

  get canSteer() { return !this.operation?.signal.aborted && this.acceptingInput && !this.proposal; }
  private acceptingInput = false;
  chatting = false;
  private async chat(request: Request) {
    const target = this.target!;
    const controller = this.operation = new AbortController();
    const signal = controller.signal;
    const saved = state().workspaces.find(w => w.id === this.owner)?.messages ?? [];
    let analysis = !!request.analysisOnly || analysisOnly(request.text + "\n" + request.context);
    const budget = databaseBudget(request.selection.contextBudget);
    const turns = request.only ? [] : databaseHistory(saved, budget * 2 - request.text.length - request.context.length);
    turns.push({ role: "user", content: [request.text, request.context].filter(Boolean).join("\n") });
    const turn = this.turn = new DatabaseTurn(this.owner, request.text, budget);
    const failedReads = new Set<string>();
    let invalidReplies = 0;
    let continuationNudges = 0;
    let previousAction = "";
    let identicalResults = 0;
    this.error = "";
    this.chatting = true;
    this.update();
    try {
      const { maxRounds, databaseConfirmRead } = useExtremeSettingsStore.getState();
      for (let round = 0; maxRounds === 0 || round < maxRounds; round++) {
        signal.throwIfAborted();
        this.acceptingInput = true;
        const content = await turn.request([{ role: "system", content: analysis
          ? "Analyze the supplied text only. Reply in prose without tools. Do not claim execution."
          : instructions(target, this.grants, this.index, {
              confirmRead: databaseConfirmRead,
              knownDatabases: this.databases,
            }) },
          ...turns], request.selection, signal);
        this.acceptingInput = false;
        const reply = splitDatabaseReply(content);
        // Keep the earlier verified results, but don't teach the next round
        // to reproduce a provider's serialized call (including its arguments).
        turns.push({ role: "assistant", content: reply.unsupported ? "[Invalid tool request]" : content });
        if (this.steering.length) {
          previousAction = "";
          identicalResults = 0;
          analysis ||= this.restrictSteering;
          turn.resumeAfterInput();
          turns.push({ role: "user", content: this.steering.splice(0).join("\n") });
          continue;
        }
        const action = reply.ambiguous ? null : parseAction(reply.tool || content, target.profile);
        if (analysis && (action || reply.unsupported)) {
          turn.finish(this.connectionNotice || t("仅分析，本轮未调用数据库工具。"));
          return;
        }
        if (reply.resultEcho) {
          // No retries on echoed data. A retry could repeat a completed operation.
          turn.finishResultEcho(target.profile.read_only || this.grants.every(g => g === "read" || g === "listen"));
          return;
        }
        if (action && this.target !== target) { turn.finish(this.connectionNotice || t("请先连接数据库")); return; }
        if (!action) {
          if (reply.tool || reply.unsupported) {
            if (++invalidReplies > 2) throw new Error(t("无法识别下一步数据库操作，该步骤未执行。"));
            turns.push({ role: "user", content: "DATABASE_RESULT: Only the last request was rejected for invalid format. Do not repeat completed actions. If another operation is needed, reply with exactly ONE plain JSON object from the tool list. No tags or markup. Otherwise summarize the verified results in prose." });
            continue;
          }
          if (!analysis && continuationNudges < 2 && looksLikeDeferredDatabaseAction(content)) {
            continuationNudges += 1;
            turn.explain(content);
            turns.push({
              role: "user",
              content:
                "DATABASE_RESULT: You announced a next inspection step in prose without emitting a tool call. Do NOT stop to narrate plans—reply immediately with ONE plain JSON tool call to execute it (for cross-database search in SQL, query information_schema.COLUMNS directly in one SELECT instead of listing every database/table one by one).",
            });
            continue;
          }
          turn.finish(content);
          return;
        }
        const session = target.session;
        continuationNudges = 0;
        if (reply.tool) turn.explain(reply.prose);
        if (failedReads.size && ((action.tool === "sql" && failedReads.has(action.sql.trim())) ||
            await requiredGrant(action) !== "read")) {
          throw new Error(t("查询未成功，已阻止重复执行或更改操作。请核对库表和字段。"));
        }
        signal.throwIfAborted();
        const signature = JSON.stringify(action);
        if (maxRounds === 0 && signature === previousAction && identicalResults >= 3) {
          turn.finish(t("同一数据库操作连续返回相同结果，已停止重复调用。请核对结果后继续。"), "failed");
          return;
        }
        const previousResult = this.lastResult;
        try {
          this.lastResult = await this.perform(action, signal);
          identicalResults = signature === previousAction && this.lastResult === previousResult ? identicalResults + 1 : 1;
          previousAction = signature;
        } catch (error) {
          if (!(error instanceof CatalogReadError) || action.tool !== "sql" || failedReads.size >= 2 ||
              signal.aborted || this.target !== target) throw error;
          failedReads.add(action.sql.trim());
          turn.readFailed();
          turns.push({ role: "user", content: "DATABASE_RESULT: " + JSON.stringify({
            readFailed: true, error: error.message.slice(0, 600),
            next: "Inspect real databases/tables/schema and correct this read. Do not repeat it or write.",
          }) });
          continue;
        }
        if (signal.aborted) { turn.finish(t("停止请求到达前语句已完成，请核对结果。")); return; }
        if (this.target !== target || session?.session_id !== target.session?.session_id)
          analysis = true;
        this.update();
        turns.push({ role: "user", content: "DATABASE_RESULT: " + this.lastResult });
      }
      turn.finish(t("已达到本轮操作上限，请核对结果后继续。"));
    } catch (e) {
      if (e instanceof QueryUnknown) {
        turn.unverified(e.message);
        return;
      }
      const stopped = signal.aborted && e === signal.reason;
      turn.finish(stopped ? t("已停止") : describeError(e), stopped || e instanceof QueryStopped ? "cancelled" : "failed");
    } finally {
      this.turn = undefined;
      this.operation = undefined;
      this.chatting = false;
      this.acceptingInput = false;
      this.steering = [];
      this.restrictSteering = false;
      this.update();
      this.next();
    }
  }

  lastResult = "";
  private polling = false;
  private listener?: AbortController;
  // Bind the displayed SQL samples to the session that produced them. A health
  // check may replace the session object without changing its identity.
  private sqlMonitor?: { scope: string; received: boolean; stop?: MonitorStop };
  private get monitorScope() {
    const { profile, session } = this.target ?? {};
    return JSON.stringify([this.generation, profile?.id, profile?.updated_at,
      session?.session_id, session?.generation, this.database]);
  }

  get previousMonitor() {
    return !!(this.sqlMonitor && this.target && this.sqlMonitor.scope !== this.monitorScope);
  }

  get monitorLabel() {
    const run = this.sqlMonitor;
    if (!run || this.redis) return this.listening ? "监听中" : "未启动";
    if (this.previousMonitor) return this.listening ? "连接已变化" : "未启动";
    if (run.stop) return monitorStops[run.stop];
    if (!run.received) return "等待首个样本";
    return this.lastSample == null ? "等待下次采样" : "监听中";
  }

  stopListening(reason: MonitorStop = "stopped") {
    if (this.sqlMonitor && this.listening) this.sqlMonitor.stop = reason;
    this.listener?.abort();
    this.listener = undefined;
    clearInterval(this.timer);
    this.listening = false;
    if (this.subscription) void db.redisUnsubscribe(this.subscription).catch(() => undefined);
    this.subscription = undefined;
    if (!this.closed) this.update();
  }

  async listen() {
    if (![10, 30, 60, 300].includes(this.interval) || !this.target || !this.grants.includes("listen") || this.locked || this.review) return;
    const controller = this.listener = new AbortController();
    const signal = controller.signal;
    this.listening = true;
    this.sqlMonitor = this.redis ? undefined : { scope: this.monitorScope, received: false };
    this.monitorSource = (this.redis ? this.channel : this.query.text).trim();
    const period = this.interval;
    this.sampleCount = 0;
    this.lastSample = undefined;
    this.lastSampleResult = "";
    this.monitor = "";
    this.update();
    const record = (message: string, sample = true) => {
      if (signal.aborted) return;
      if (sample) {
        this.sampleCount++;
        this.lastSample = Date.now();
      }
      this.monitor = (new Date().toLocaleTimeString() + "  " + message + "\n" + this.monitor).slice(0, 12000);
      this.update();
    };
    const fail = (e: unknown) => {
      if (signal.aborted) return;
      record(describeError(e), false);
      this.stopListening(e instanceof QueryUnknown ? "unknown" : e instanceof QueryStopped ? "stopped" : "failed");
    };
    try {
      if (this.redis) {
        if (!this.channel.trim()) throw new Error(t("请填写频道名称"));
        const id = await db.chatRedisSubscribe(this.profileId, this.index, this.channel.trim(), event => {
          if (signal.aborted) return;
          if (event.event === "message") {
            const bytes = Uint8Array.from(atob(event.messageBase64 ?? ""), c => c.charCodeAt(0));
            record(new TextDecoder().decode(bytes));
          } else record(event.message || event.event, false);
          if (["error", "closed", "unsubscribed"].includes(event.event)) this.stopListening();
        }, { profileId: this.profileId, grants: [...this.grants], expected: "listen", monitoring: false,
          database: String(this.index), revision: this.target.profile.updated_at, timeoutMs: 30000 });
        if (signal.aborted) await db.redisUnsubscribe(id);
        else this.subscription = id;
      } else {
        const sql = this.query.text.trim();
        const poll = async () => {
          if (this.busy || this.polling || signal.aborted) return;
          this.polling = true;
          try {
            const raw = await this.perform({ tool: "sql", sql }, signal, true, true);
            if (signal.aborted || !this.sqlMonitor || this.sqlMonitor.scope !== this.monitorScope) return;
            const value = JSON.parse(raw);
            const rows = value.results.filter(Array.isArray).length;
            this.lastSampleResult = raw;
            this.sqlMonitor.received = true;
            record([i18n.t("{{n}} 行", { n: rows }), value.elapsed_ms != null && value.elapsed_ms + " ms",
              value.truncated && t("结果已截断")].filter(Boolean).join(" · "));
          }
          catch (e) { fail(e); }
          finally { this.polling = false; if (!this.closed) this.update(); }
        };
        await poll();
        if (!signal.aborted) this.timer = setInterval(() => void poll(), period * 1000);
      }
    } catch (e) { fail(e); }
  }
}

export function useDatabaseConversations(entries: ExtremeWorkspace[], current: string | null, active: boolean) {
  const tasks = useRef(new Map<string, DatabaseConversation>());
  const [revision, redraw] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    for (const [id, task] of tasks.current) {
      // Leaving Work hides the view. Keep a pending reply, connection, and drafts
      // alive across mode switches. Suspend repeated sampling while hidden.
      if (!active && task.listening) task.stopListening();
      if (!entries.some(w => w.id === id && w.databaseProfileId === task.profileId)) {
        tasks.current.delete(id);
        task.disconnect(true);
      }
    }
    const entry = entries.find(w => w.id === current);
    if (!active || !entry?.databaseProfileId || tasks.current.has(entry.id)) return;
    const task = new DatabaseConversation(entry.id, entry.databaseProfileId, redraw);
    tasks.current.set(entry.id, task);
    void task.connect();
  }, [active, current, entries]);
  useEffect(() => () => {
    for (const task of tasks.current.values()) task.disconnect(true);
    tasks.current.clear();
  }, []);
  const activity: Record<string, "waiting" | "running"> = {};
  for (const [id, task] of tasks.current) if (task.phase) activity[id] = task.phase;
  const slowTask = Array.from(tasks.current.values()).find(task => task.watch?.slow);
  return { task: current ? tasks.current.get(current) : undefined, activity, revision, slowTask };
}
