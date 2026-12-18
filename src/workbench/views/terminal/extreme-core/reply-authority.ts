import type { ExtremeMessage } from "@/stores/extreme-store";
import { partsText, replaceTrailingText } from "./message-parts";

/**
 * 回复正文的**权威覆盖**判定（纯函数）。
 *
 * 背景：流式中途收起面板 / 刷新再重进时，气泡里只有重进后收到的增量，
 * 缺重进前流出的前半段。后端终态 `content` 与快照才是权威全文 ——
 * "只在气泡为空时兜底"会把开头永久丢掉。
 *
 * 原则与 `tool_finished` 一致：**完整值覆盖增量**。
 */

/**
 * 终态时气泡该写什么。返回 `null` = 不动现有正文。
 *
 * * `finished` —— 权威全文非空且与现状不同就覆盖（修复重进丢开头）；
 * * `cancelled` —— 只补回尚未上屏的正文，停止状态独立保存；
 * * `failed` —— 不动正文（失败原因在任务卡与错误条上）。
 *
 * `authoritative` 必须是**已过滤内部标记**的全文（调用方先跑
 * `stripPanelAction(parseActions(...))`），这里不做二次解析。
 */
export function terminalReplyText(
  kind: "finished" | "failed" | "cancelled",
  authoritative: string,
  current: string,
): string | null {
  if (kind === "finished") {
    return authoritative && authoritative !== current ? authoritative : null;
  }
  if (kind === "cancelled" && !current.trim() && authoritative.trim() && !isStopPlaceholder(authoritative)) {
    return authoritative;
  }
  return null;
}

/** 仅在已确认停止或旧版本地提示中识别占位文案，普通回复里的服务状态不受影响。 */
export function isStopPlaceholder(text: string): boolean {
  return /^(?:已停止[。.]?|Stopped\.?)$/i.test(text.trim());
}

/** 流事件、终态快照和重进会话复用同一规则，重复通知不能覆盖已经显示的内容。 */
export function stoppedReplyPatch(reply: ExtremeMessage, content = ""): Partial<ExtremeMessage> {
  let parts = reply.parts;
  const existing = parts?.length ? partsText(parts) : reply.text;
  if (parts?.length && isStopPlaceholder(existing)) {
    parts = parts.filter((part) => part.kind !== "text");
  }
  const current = isStopPlaceholder(existing) ? "" : existing;
  const text = terminalReplyText("cancelled", content, current) ?? current;
  if (parts?.length && !current.trim() && text.trim()) parts = replaceTrailingText(parts, text);
  return {
    text,
    ...(parts ? { parts } : {}),
    local: false,
    awaitingReply: false,
    interrupted: "cancelled",
    interruptReason: null,
  };
}

/**
 * 重进接回**还在跑**的任务时，要不要用快照前缀回填气泡。
 *
 * 不回填的两种情况：前缀为空 / 与现状一致（无事可做）；气泡已经比快照
 * **更新**（快照查询与增量到达的竞态）—— 回滚会把新到的尾巴冲掉。
 * 其余情况（气泡为空、只有半截后缀、是前缀的旧前缀）都回填：快照包含
 * 到查询时刻为止的全部正文，覆盖不会丢内容。
 */
export function shouldBackfillPrefix(prefix: string, current: string): boolean {
  if (!prefix || current === prefix) return false;
  return !(current.length > prefix.length && current.startsWith(prefix));
}
