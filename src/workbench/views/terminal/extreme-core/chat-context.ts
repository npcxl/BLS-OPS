import { i18n } from "@/i18n";
import { formatSize } from "@/lib/format";
import type { ExtremeAttachment, ExtremeMessage, MessageContextCard } from "@/stores/extreme-store";

/** 界面是不是英文：这些文案都会进模型上下文，必须跟界面语言一致。 */
function isEnglish(): boolean {
  return (i18n.resolvedLanguage ?? i18n.language)?.toLowerCase().startsWith("en") ?? false;
}

/**
 * 输入框底栏的「上下文」与「输出」偏好。
 *
 * 两者都只影响**下一次请求怎么组装**，不改服务器连接、权限与待审批任务：
 * 收窄上下文时，正在跑的任务仍然绑在原来那条连接上。
 */

/** 当前会话 = 带完整历史；仅本条 = 只带这句话；自选 = 只带勾选的材料。 */
export type ContextMode = "session" | "only" | "picked";

export type OutputStyle = "auto" | "brief" | "detailed" | "structured";

export interface DraftTextCard {
  analysisOnly?: boolean;
  id: string;
  kind: "quote" | "paste";
  text: string;
}

export function isInlineTextContext(card: MessageContextCard): boolean {
  return card.kind === "paste" || card.kind === "quote";
}

export function renderContextCardText(card: MessageContextCard, en = false): string {
  if (isInlineTextContext(card)) return card.text;
  return `${en ? `[${card.label}]` : `【${card.label}】`}\n${card.text}`;
}

/** 直接补充与队列转补充使用同一份内容，包括只有引用、没有正文的消息。 */
export function steerText(text: string, cards: MessageContextCard[] = []): string {
  return [...cards.map((card) => renderContextCardText(card, isEnglish())), text]
    .filter(Boolean).join("\n\n");
}

/** 切换对话和后台派发都从本对话最近的任务恢复目录，避免复制整段历史。 */
export function latestTaskCwd(
  messages: readonly ExtremeMessage[],
  tasks: Record<string, { cwd?: string | null }>,
): string | undefined {
  for (let i = messages.length - 1; i >= 0; i--) {
    const id = messages[i].taskId;
    const cwd = id && tasks[id]?.cwd;
    if (cwd) return cwd;
  }
}

export function messageWithInlineText(message: ExtremeMessage): string {
  return [...(message.contextCards ?? []).filter(isInlineTextContext).map((card) => card.text), message.text]
    .filter(Boolean).join("\n\n");
}

export const CONTEXT_MODES: readonly ContextMode[] = ["session", "only", "picked"];
export const OUTPUT_STYLES: readonly OutputStyle[] = ["auto", "brief", "detailed", "structured"];

/** 自选材料：附件、远程路径、上一条命令输出、计划步骤。 */
export interface PickedContext {
  kind: "attachment" | "path" | "output" | "step";
  /** 稳定 id（附件 id / 路径 / 步骤 id）。 */
  id: string;
  /** 显示在标签上的短标题。 */
  label: string;
  /** 真正放进提示词的正文。 */
  detail: string;
}

export const PICKED_KIND_LABEL: Record<PickedContext["kind"], string> = {
  attachment: "附件",
  path: "远程路径",
  output: "命令输出",
  step: "计划步骤",
};

/** 同上，英文界面用（`PICKED_KIND_LABEL` 是自然 key，界面仍走 `t()`）。 */
export const PICKED_KIND_EN: Record<PickedContext["kind"], string> = {
  attachment: "attachment",
  path: "remote path",
  output: "command output",
  step: "plan step",
};

/**
 * 带哪些历史消息。
 *
 * * `session`：**整段任务对话**（按时间正序，不按条数截断）；
 * * `only` / `picked`：**不带**历史——独立问题不该被前面的对话带偏，
 *   也不该把上一台服务器的内容混进这次提问。
 *
 * 这里**不做条数上限**：以前是"最近 6 条"，于是长任务只带着最近两三轮，
 * 界面上的"上下文"也只反映最近几轮 —— 用户看到的是一个很小的数字，还以为
 * 自己的对话很短。真正该裁的地方是 Rust 侧的 token 预算（`prune_conversation`
 * 按 L1 瘦身 → L2 折叠 → L3 丢最旧单元），那里有模型的真实窗口做依据。
 */
export function historyFor(mode: ContextMode, messages: ExtremeMessage[]): ExtremeMessage[] {
  if (mode !== "session") return [];
  return messages.filter((message) => message.text.trim());
}

/**
 * 要不要**自动**附带"真实终端最近输出"。
 *
 * 它属于"这次对话的上下文"，只在「当前会话」范围里自动带；「仅本条 / 自选」
 * 要带就由用户自己「加入本次对话」—— 隐式放大上下文会让用户误判模型收到了
 * 什么（"我只问了一句，它怎么知道我刚才跑了什么"）。
 *
 * 已经手动加过命令输出时也不再带：同一段内容不该在提示词里出现两次。
 */
export function shouldAttachTerminalTail(mode: ContextMode, picked: PickedContext[]): boolean {
  if (mode !== "session") return false;
  return !picked.some((item) => item.kind === "output");
}

/** 终端最近输出 → 提示词里的一段；`""` = 不带（没有输出）。 */
export function terminalTailBlock(tail: string, en = isEnglish()): string {
  const text = tail.trim();
  if (!text) return "";
  if (en) {
    return (
      "Recent output of the user's real terminal on the right (possibly commands they just ran — for reference; " +
      `do not repeat commands that already ran):\n\`\`\`\n${text}\n\`\`\``
    );
  }
  return (
    "用户右侧「真实终端」的最近输出（可能是他刚执行过的命令与返回，供参考；" +
    `不要重复已经完成的命令）：\n\`\`\`\n${text}\n\`\`\``
  );
}

/** 输出偏好 → 系统提示里的一句（`auto` 不加，保持现有行为）。 */
export function outputInstruction(style: OutputStyle, en = isEnglish()): string | null {
  switch (style) {
    case "brief":
      return en
        ? "**Output style**: favor a concise conclusion and next step, preferably within three sentences. Include material failures, changes, risks and unresolved issues even when more detail is needed; avoid repeating raw logs."
        : "**输出要求**：优先简洁地说明结论与下一步，尽量最多三句话；重要失败、实际变更、风险和未完成事项必须如实说明，必要时可展开，不重复原始日志。";
    case "detailed":
      return en
        ? "**Output style**: after the conclusion, give the reasoning and what you actually did (why, and what you saw), still without filler."
        : "**输出要求**：结论之后补齐判断依据与执行过程（为什么这么做、看到了什么），仍然避免空话。";
    case "structured":
      return en
        ? "**Output style**: use a fixed structure — conclusion / evidence / next step; one line each, with the command or file path in the evidence."
        : "**输出要求**：用固定结构回答——结论 / 证据 / 下一步；每一项一行，证据里写清命令或文件路径。";
    default:
      return null;
  }
}

/** 自选材料 → 提示词里的段落（空数组 = 没有段落）。 */
export function pickedLines(items: PickedContext[], en = isEnglish()): string[] {
  if (items.length === 0) return [];
  const lines = [en ? "**Answer using only these materials** (context picked by the user):" : "**本次只依据这些材料**（用户勾选的上下文）："];
  for (const item of items) {
    const title = en ? PICKED_KIND_EN[item.kind] : PICKED_KIND_LABEL[item.kind];
    lines.push(`- [${title}] ${item.label}`);
    const body = item.detail.trim();
    if (body) lines.push(`  ${body.replace(/\n+/g, "\n  ")}`);
  }
  return lines;
}

/**
 * 附件清单（给模型看的一行一份）。
 *
 * 只写**文件本身**的信息：路径、大小、文本/二进制、读取失败。不塞正文——
 * 正文在后面的段落里单独给，清单只负责"有哪些"。
 */
export function renderManifest(attachments: ExtremeAttachment[], en = isEnglish()): string {
  return attachments
    .map((item) => {
      const name = item.path ?? item.name;
      const traits = [formatSize(item.size)];
      if (item.mediaKind === "image") {
        traits.push(en ? "image" : "图片");
        if (item.mediaWidth && item.mediaHeight) {
          traits.push(`${item.mediaWidth}x${item.mediaHeight}`);
        }
      } else if (item.mediaKind === "video") {
        traits.push(en ? "video" : "视频");
        if (item.mediaWidth && item.mediaHeight) {
          traits.push(`${item.mediaWidth}x${item.mediaHeight}`);
        }
        if (typeof item.durationSec === "number" && item.durationSec > 0) {
          traits.push(`${Math.round(item.durationSec)}s`);
        }
      } else if (item.binary) {
        traits.push(en ? "binary" : "二进制");
      }
      if (item.localOnly) {
        traits.push(en ? "local AI context only (not uploaded)" : "仅本机供 AI 读取（未上传）");
      } else {
        if (item.state === "failed") traits.push(en ? "read failed" : "读取失败");
        // 服务器上的文件读不到正文：**路径仍然有效**，说清楚让模型自己按路径读。
        else if (item.error) traits.push(en ? "no content read; read it by path" : "未读到正文，按路径读取");
        if (item.uploadState === "uploaded") traits.push(en ? "uploaded" : "已上传");
      }
      return en ? `- ${name} (${traits.join(", ")})` : `- ${name}（${traits.join("，")}）`;
    })
    .join("\n");
}

/** 自选模式没有任何材料时，明确告诉模型"别猜"，而不是静默退回全量历史。 */
export function missingPickedHint(en = isEnglish()): string {
  return en
    ? "(the user chose the \"picked\" context but selected no material: answer only this sentence, and do not assume anything about the server's state.)"
    : "（用户选择了「自选」上下文，但没有勾选任何材料：只回答这句话本身，不要假设服务器上的状态。）";
}
