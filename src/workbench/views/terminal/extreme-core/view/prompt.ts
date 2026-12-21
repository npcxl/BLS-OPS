import { BUILTIN_MCP_SKILLS } from "../mcp-capabilities";
import { recoveryHint, RECOVERY_SOURCE } from "../recovery-memory";
/**
 * 发给模型的完整输入：平台说明 + 预检事实 + 附件清单/正文 + 历史。
 *
 * 纯函数：所有"这次发送用了什么"都来自 `scope` 快照，不读 store、不读渲染闭包。
 * 这样重试、后台续跑与队列派发都能拿到与发起时一致的一份输入。
 */
import type { ExtremeAttachment, ExtremeMessage } from "@/stores/extreme-store";
import { attachmentContext } from "../prompt/attachment-context";
import { scenarioContext } from "../prompt/scenario-context";
import { deriveFacts, suggestNextProbe } from "../capabilities";
import { renderChecks } from "../checks";
import {
  historyFor,
  missingPickedHint,
  outputInstruction,
  pickedLines,
  renderContextCardText,
} from "../chat-context";
import { MAX_ATTACH_CHARS } from "../attachments";

/** 本条消息自带的会话内文本（粘贴 / 引用 / 终端输出）整体字数上限；更长时明确标注截断，由 Rust 侧再按 token 预算裁剪。 */
const MAX_INLINE_CHARS = 60_000;

function renderContextCards(message: ExtremeMessage, en: boolean): string {
  return (message.contextCards ?? []).map((card) => renderContextCardText(card, en)).join("\n\n");
}

/** 解析某条消息自带的会话内文本片段：优先会话里的附件，其次回落到消息快照里保存的正文。 */
function inlineFilesOf(
  turn: ExtremeMessage,
  attachments: ExtremeAttachment[],
): ExtremeAttachment[] {
  const out: ExtremeAttachment[] = [];
  for (const id of turn.attachmentIds ?? []) {
    const live = attachments.find((item) => item.id === id);
    if (live?.inlineText && typeof live.text === "string") {
      out.push(live);
      continue;
    }
    const snap = turn.attachmentSnapshot?.find((item) => item.id === id);
    if (snap?.inlineText && typeof snap.text === "string") {
      out.push({
        id: snap.id,
        name: snap.name,
        size: snap.size,
        text: snap.text,
        inlineText: true,
        binary: false,
        state: "ready",
      });
    }
  }
  return out;
}

/**
 * 会话内文本片段 → 提示词段落。
 *
 * 正文**完整**贴在这里（不是服务器文件，无法也无需按路径读取）；
 * 超出上限时逐个标注“已截断”，不静默丢字。
 */
function inlineTextBlock(files: ExtremeAttachment[], limit: number, en: boolean): string {
  if (files.length === 0) return "";
  let budget = limit;
  const blocks: string[] = [];
  for (const file of files) {
    const body = file.text ?? "";
    const slice = budget > 0 ? body.slice(0, budget) : "";
    budget -= slice.length;
    const truncated = slice.length < body.length;
    blocks.push(
      `--- ${file.name} ---\n${slice}${truncated ? (en ? "\n… (truncated)" : "\n…（已截断）") : ""}`,
    );
  }
  return en
    ? `[Text provided with this message — pasted / quoted / terminal output, included in full below; these are NOT server files, do not try to read them by path]\n${blocks.join("\n\n")}`
    : `【本条消息附带的文本——用户粘贴 / 引用 / 终端输出，内容已完整附在下方；它们不是服务器上的文件，无需也无法按路径读取】\n${blocks.join("\n\n")}`;
}
import type { ActionScope } from "../action-scope";
import type { TaskCardModel } from "../task-view";
import { sessionFacts } from "../session-facts";
import type { ExtremeMemory } from "@/api/types/extreme";
import { CAPABILITY_EN } from "./helpers";
import { securityAuditEnabled, securityAuditGuidance } from "../security-audit";

export type PromptTurn = { role: "system" | "user" | "assistant"; content: string; context?: string };

export function buildMessages(
  message: ExtremeMessage,
  scope: ActionScope,
  history: ExtremeMessage[],
  ctx: {
    locale: string;
    terminalTail?: string;
    historicalTasks?: Record<string, TaskCardModel>;
    memories?: ExtremeMemory[];
    recovery?: ExtremeMemory;
    memoryStatus?: string;
    historyWarning?: string;
    /** 本轮实际启用的内置技能 id。 */
    builtins?: string[];
  },
): PromptTurn[] {
  const { locale } = ctx;
  // 快照别名：函数体读的都是发起时的值，不是"现在前台是谁"。
  const preflight = scope.preflight;
  const attachments = scope.attachments;
  const chatPrefs = scope.prefs;
  const selectedAttachmentIds = scope.selectedAttachmentIds;
  const candidates = scope.candidates;
  const en = locale.toLowerCase().startsWith("en");
  const system = scenarioContext(message.text, en);
  const lines: string[] = [];
  if (preflight) {
    const facts = en
      ? [
          preflight.os.value ? `OS: ${preflight.os.value}` : null,
          preflight.arch.value ? `arch: ${preflight.arch.value}` : null,
          preflight.user.value ? `user: ${preflight.user.value}` : null,
          preflight.disk.value ? `root free space: ${preflight.disk.value}` : null,
          `Docker: ${preflight.docker.state === "checked" ? "available" : preflight.docker.state === "missing" ? "not installed" : "unknown"}`,
          `Compose: ${preflight.compose.state === "checked" ? preflight.compose.value : preflight.compose.state === "missing" ? "not installed" : "unknown"}`,
        ].filter(Boolean)
      : [
          preflight.os.value ? `系统：${preflight.os.value}` : null,
          preflight.arch.value ? `架构：${preflight.arch.value}` : null,
          preflight.user.value ? `用户：${preflight.user.value}` : null,
          preflight.disk.value ? `根分区可用：${preflight.disk.value}` : null,
          `Docker：${preflight.docker.state === "checked" ? "可用" : preflight.docker.state === "missing" ? "未安装" : "未知"}`,
          `Compose：${preflight.compose.state === "checked" ? preflight.compose.value : preflight.compose.state === "missing" ? "未安装" : "未知"}`,
        ].filter(Boolean);
    lines.push(
      en
        ? `\nServer preflight:\n${facts.join("; ")}`
        : `\n当前服务器预检结果：\n${facts.join("；")}`,
    );
  }
  /*
   * **部署方式判定**：只看技术栈约定（Dockerfile / Chart.yaml / index.html…），
   * 不看项目名。判定结果作为**提示**给模型 —— 它可以被后续探测推翻，
   * 但至少不会对一份从没见过的仓库凭空猜一种做法。
   */
  const { lines: files, scoped } = attachmentContext(message, scope, en);
  const envFacts = deriveFacts({
    files: scoped.map((item) => item.path ?? item.name),
    docker: preflight?.docker,
    compose: preflight?.compose,
    containersProbed: candidates !== null,
  });
  /*
   * 重试：告诉模型上次停在哪，并要求**先核对远端状态**再继续。
   * 上一次可能已经写下去了、只是后面某步失败，盲目重放会把同一件事做两遍。
   */
  if (message.retryNote) {
    lines.push(
      en
        ? `\n**This is a retry of a previous failure**: ${message.retryNote}`
        : `\n**这是对上一次失败的重试**：${message.retryNote}`,
    );
  }

  // 前置条件的实测结论：有阻塞就写出来，模型据此决定要不要先问用户。
  const checkReport = renderChecks(scope.envChecks, en);
  if (checkReport) lines.push(`\n${checkReport}`);
  const hint = suggestNextProbe(envFacts);
  /*
   * 这里给的是**线索**，不是流程。
   *
   * 早先写的是"建议先查（只读）：<三条命令>"——那等于替模型排好了步骤，
   * 遇到没预设过的环境（比如既有 K8s 又有遗留 systemd）反而束手束脚。
   * 现在只说明"看到了什么迹象"，怎么查、按什么顺序查由模型自己决定。
   */
  if (hint.capability) lines.push(
    en
      ? `\n**Project signals**: ${
          hint.capability
            ? (CAPABILITY_EN[hint.capability.id] ?? hint.capability.label)
            : "no clear stack convention"
        }`
      : `\n**项目迹象**：${hint.capability?.label ?? "没有明显的技术栈约定"}`,
  );
  // 可用技能按需参考，专项提示仅在本次请求涉及该任务时加载。
  const enabledSkills = BUILTIN_MCP_SKILLS.filter((skill) => ctx.builtins?.includes(skill.id));
  if (enabledSkills.length) {
    const ids = enabledSkills.map(({ id, name }) => en ? id : id + "=" + name).join(", ");
    system.push(en
      ? "For built-in tool calls supporting skillId, identify the single skill actually used. Omit when unrelated. Available IDs: " + ids
      : "调用支持 skillId 的内置工具时，标注本次实际使用的一项技能 ID，无关时省略。可选项：" + ids);
  }
  if (securityAuditEnabled(ctx.builtins, message.text)) {
    system.push(securityAuditGuidance(en));
  }
  lines.push(...files);
  /*
   * 输出形态与自选材料只影响**这一次请求**：不改服务器连接、权限与待审批。
   */
  const style = outputInstruction(chatPrefs.output, en);
  if (style) system.push(`\n${style}`);
  /*
   * **显式材料在任何范围下都生效**：用户自己「加入本次对话」的东西（远程
   * 路径、命令输出、计划步骤）不该因为切到「仅本条 / 自选 / 当前会话」而
   * 被悄悄丢掉 —— 那是他自己选的。
   *
   * 「自选」另外把右栏勾选的附件折算成材料，并在一份都没有时明确说明
   * "别猜"，而不是静默退回全量历史。
   */
  if (chatPrefs.context === "picked" || chatPrefs.picked.length > 0) {
    const chosen = new Map(chatPrefs.picked.map((item) => [item.id, item]));
    if (chatPrefs.context === "picked") {
      for (const item of attachments) {
        if (!selectedAttachmentIds.includes(item.id) || chosen.has(item.id)) continue;
        chosen.set(item.id, {
          kind: "attachment",
          id: item.id,
          label: item.name,
          detail: item.remotePath ?? item.path ?? item.name,
        });
      }
    }
    const materials = pickedLines([...chosen.values()], en);
    lines.push(`\n${materials.length > 0 ? materials.join("\n") : missingPickedHint(en)}`);
  }
  /*
   * **整段任务对话**都带上：按条数截断（原来是 6 条）会让长任务只剩最近
   * 两三轮，模型看不到前面的结论，界面上的"上下文"也失真。超出模型窗口
   * 的部分由 Rust 侧按 token 预算裁剪，那里才有真实的窗口大小。
   */
  const priorTurns = history.filter((turn) => turn.id !== message.id);
  const previous = chatPrefs.context === "session"
    ? priorTurns.flatMap((turn) => {
        const base = turn.parts?.length
          ? [turn.parts.some((part) => part.kind === "text") ? "" : turn.text, ...turn.parts.map((part) => part.kind === "text"
            ? part.text
            : sessionFacts([{ ...turn, parts: [part] }], ctx.historicalTasks ?? {}, scope.workspaceId, scope.serverId, en))].filter(Boolean).join("\n\n")
          : turn.text;
        // 历史里的粘贴 / 引用 / 终端文本片段：此前直接在正文里，转成 .txt 后也要留在上下文中。
        const earlierInline = inlineTextBlock(
          inlineFilesOf(turn, attachments),
          MAX_ATTACH_CHARS,
          en,
        );
        const content = [renderContextCards(turn, en), base, earlierInline].filter(Boolean).join("\n\n");
        return content.trim() ? [{ role: turn.role, content }] : [];
      })
    : historyFor(chatPrefs.context, priorTurns).map((turn) => ({ role: turn.role, content: turn.text }));
  const query = message.text.toLowerCase();
  const terms: string[] = query.match(/[a-z0-9_./-]{2,}/g) ?? [];
  for (const run of query.match(/[\u3400-\u9fff]+/g) ?? []) {
    for (let index = 0; index + 1 < run.length; index += 1) terms.push(run.slice(index, index + 2));
  }
  const memories = (ctx.memories ?? [])
    .filter((memory) => memory.scope === "global" && memory.source !== RECOVERY_SOURCE)
    .map((memory) => ({ memory, score: terms.filter((term) => `${memory.title ?? ""} ${memory.content}`.toLowerCase().includes(term)).length }))
    .sort((a, b) => b.score - a.score || b.memory.updatedAt - a.memory.updatedAt)
    .slice(0, 12).map(({ memory }) => `- [${memory.scope}; ${memory.source}; ${new Date(memory.updatedAt).toISOString()}] ${memory.title ? `${memory.title}：` : ""}${memory.content}`).join("\n");
  if (ctx.historyWarning) lines.push((en ? "Incomplete history: " : "历史记录不完整：") + ctx.historyWarning);
  if (ctx.memoryStatus) lines.push((en ? "Memory save result: " : "长期记忆保存结果：") + ctx.memoryStatus);
  if (memories) lines.push((en ? "Saved preferences (may be outdated):" : "已保存的长期记忆，仅供参考：") + "\n" + memories);
  if (ctx.recovery && ctx.recovery.serverId === scope.serverId) lines.push(recoveryHint(ctx.recovery, en));
  if (ctx.terminalTail) lines.push(ctx.terminalTail);
  if (message.toolReport) lines.push((en ? "Execution result: " : "执行结果：") + message.toolReport);
  const contextCards = renderContextCards(message, en);
  const inline = inlineTextBlock(inlineFilesOf(message, attachments), MAX_INLINE_CHARS, en);
  if (inline) lines.push(inline);
  if (contextCards) lines.push(contextCards);
  const content = message.text.trim() ? message.text : en ? "Use the supplied material." : "请结合本条消息附带的内容处理。";
  const context = lines.filter(Boolean).join("\n\n");
  return [
    { role: "system", content: system.join("\n") },
    ...previous,
    { role: "user", content, ...(context ? { context } : {}) },
  ];
}
