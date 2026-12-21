import type { ContextUsage, TokenUsage } from "@/api/types/agent";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { splitDatabaseReply } from "./database-actions";

type Turn = { role: "user" | "assistant" | "system"; content: string };

export function databaseBudget(selected?: number | null) {
  return selected && selected > 0 ? selected : 16000;
}

// Keep summaries in the same data channel as live results. An assistant
// message should never teach the model to answer with the wire format.
export function databaseHistory(saved: readonly ExtremeMessage[], remaining: number) {
  const turns: Turn[] = [];
  for (let i = saved.length - 1; i >= 0; i--) {
    const m = saved[i];
    if (m.local) continue;
    const summaries = m.parts?.flatMap(part => part.kind === "database-card"
      ? [{ kind: part.card.kind, database: part.card.database, table: part.card.table,
        returned: part.card.count, affected: part.card.affected, truncated: part.card.truncated,
        names: part.card.rows.slice(0, 30).map(row => row.name) }] : []);
    const narrative = m.role === "assistant" ? splitDatabaseReply(m.text).prose : m.text;
    const result = summaries?.length ? "DATABASE_RESULT: " + JSON.stringify({ historical: true, summaries }) : "";
    remaining -= narrative.length + result.length;
    if (remaining < 0) break;
    if (narrative) turns.push({ role: m.role, content: narrative });
    if (result) turns.push({ role: "user", content: result });
  }
  return turns.reverse();
}

// Match agent/runner.rs estimate_text_tokens, counting Unicode code points.
function estimate(text: string) {
  let ascii = 0, other = 0;
  for (const char of text) {
    if (char.charCodeAt(0) < 128) ascii++;
    else other++;
  }
  return Math.floor(ascii / 4) + other;
}

export function databaseUsage(messages: readonly Turn[], budget: number, toolCalls: number,
  cumulative: TokenUsage = { requests: 0, inputTokens: 0, outputTokens: 0 }): ContextUsage {
  const breakdown = { system: 0, history: 0, tools: 0 };
  for (const { role, content } of messages) {
    const tool = role === "user" ? content.startsWith("DATABASE_RESULT:") :
      role === "assistant" && !!splitDatabaseReply(content).tool;
    const category = role === "system" ? "system" : tool ? "tools" : "history";
    breakdown[category] += estimate("role") + estimate(role) + estimate("content") + estimate(content);
  }
  const used = breakdown.system + breakdown.history + breakdown.tools;
  // The usage cache must never store prompts, SQL, keys or returned rows.
  return {
    source: "database", budget, used, breakdown, cumulative, toolCalls, goal: "",
    report: { beforeTokens: used, afterTokens: used, slimmed: 0, folded: 0, droppedUnits: 0 },
  };
}

// The stream API returns text and model only. Count completed responses
// once, independently of how many deltas the provider sent.
export function completedDatabaseUsage(usage: ContextUsage, reply: { model: string; content: string }): ContextUsage {
  const previous = usage.cumulative;
  const input = usage.used;
  const output = estimate(reply.content);
  const model = reply.model;
  const row = previous.byModel?.find(item => item.model === model);
  const byModel = previous.byModel?.filter(item => item.model !== model) ?? [];
  byModel.push({ model, estimated: true, requests: (row?.requests ?? 0) + 1,
    inputTokens: (row?.inputTokens ?? 0) + input, outputTokens: (row?.outputTokens ?? 0) + output });
  return { ...usage, cumulative: { requests: previous.requests + 1, byModel,
    inputTokens: previous.inputTokens + input, outputTokens: previous.outputTokens + output } };
}

export function databaseHistoryPreview(messages: readonly ExtremeMessage[], selected?: number | null) {
  if (!messages.some(m => !m.local && m.role === "assistant" && (m.model || m.text))) return;
  const budget = databaseBudget(selected);
  const history = databaseHistory(messages, budget * 2);
  if (history.length) return { ...databaseUsage(history, budget, 0), source: "database-history" as const };
}
