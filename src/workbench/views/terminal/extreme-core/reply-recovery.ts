import type { ExtremeMessage } from "@/stores/extreme-store";
import { canResumeFromCheckpoint, type TaskCardModel } from "./task-view";

// Never infer a billing problem from a generic 403, 429, or quota limit.
export function hasInsufficientBalance(reason?: string | null): boolean {
  return /余额不足|余额已用完|\binsufficient[ _-](?:balance|credits?|funds)\b|\bcredit balance is too low\b|\bnot enough credits\b/i.test(reason ?? "");
}

// Only display fixed labels. Provider responses may echo keys, URLs or request content.
const modelFailures = [
  [/insufficient_quota|billing_hard_limit_reached/i, "API 可用额度不足，请检查项目用量和计费限额。"],
  [/context_length_exceeded|maximum context length|context length exceeded/i, "输入超过模型上下文上限，请缩短内容或新建对话。"],
  [/model_not_found|does not exist or you do not have access/i, "模型不存在或当前项目无权使用，请切换模型。"],
  [/unsupported_country_region_territory/i, "模型服务不支持当前请求所在的地区。"],
  [/invalid_api_key|HTTP 401\b/i, "API Key 认证失败，请检查密钥和服务地址（401）。"],
  [/HTTP 403\b/i, "模型服务拒绝访问，请检查项目和模型权限（403）。"],
  [/认证失败（API Key/, "模型认证失败，请检查 API Key 和项目权限。"],
  [/模型服务限流|rate_limit_exceeded|HTTP 429\b/i, "模型请求达到速率限制，请稍后重试（429）。"],
  [/请求模型超时|HTTP (408|504)\b/, "模型请求超时，请稍后重试或调高超时时间。"],
  [/无法连接到模型服务/, "无法连接到模型服务，请检查网络和服务地址。"],
  [/模型返回了空回复/, "模型未返回正文或工具调用，请检查输出上限或切换模型。"],
  [/HTTP 404\b/, "模型接口未找到，请检查服务地址和模型名称（404）。"],
  [/HTTP 402\b/, "模型服务要求付费，请检查 API 计费状态（402）。"],
  [/too_many_tools|tools.{0,8}array too long/i, "本次请求的工具数量超过模型上限（tools）。"],
  [/invalid_tool_definition|invalid_function_parameters/i, "模型不接受本次工具定义（tools），请检查所选工具的参数格式。"],
  [/invalid_param_reasoning_effort/, "模型接口拒绝了推理配置，请检查该模型的接口兼容性。"],
  [/response_output_limit|回复达到当前输出上限/, "模型本次输出已被服务商截断，未执行这条回复中的操作。可从已完成的步骤继续。"],
  [/response_content_filter/, "模型服务因内容过滤停止了本次回复。"],
  [/response_stream_interrupted|invalid_response|response_failed/, "未收到模型的完整回复，本轮未派发新的工具调用。"],
  [/invalid_tool_call/, "模型返回的工具调用不完整，本轮未执行。"],
  [/invalid_param_temperature/, "模型不支持当前采样参数（temperature）。"],
  [/invalid_param_max_(completion_)?tokens/, "模型拒绝了输出长度参数，请检查输出上限。"],
  [/invalid_param_messages/, "模型不接受当前消息格式（messages），请新建对话重试。"],
  [/invalid_param_model/, "模型接口拒绝了当前型号（model），请切换模型。"],
  [/HTTP (400|422)\b|unsupported_parameter|unsupported_value/i, "模型拒绝了请求参数，请检查模型、推理档位和工具支持。"],
  [/HTTP 5\d\d\b/, "模型服务暂时异常，请稍后重试。"],
] as const;

export function modelFailureHint(reason: string | null | undefined, t: (key: string) => string): string | undefined {
  if (!reason) return;
  const balance = "模型账户余额不足，请充值后重试。";
  if (hasInsufficientBalance(reason) || reason === t(balance)) return t(balance);
  const providerError = /模型服务返回|认证失败（API Key|模型服务限流|请求模型超时|无法连接到模型服务/.test(reason);
  for (const [pattern, label] of modelFailures) {
    // A restored interruption may already contain the translated label.
    if (reason === label || (providerError ? pattern.test(reason) : reason === t(label))) return t(label);
  }
}

export function modelErrorLabel(reason: string, t: (key: string) => string): string {
  const hint = modelFailureHint(reason, t);
  if (hint) return hint;
  if (/无法连接到模型服务|模型服务返回|模型服务限流|请求模型超时|认证失败（API Key|error (?:sending request|decoding response)|https?:\/\/|^HTTP \d{3}|fetch failed/i.test(reason)) {
    return t("回复中断");
  }
  // Keep actionable local checks (SSH, permissions, missing configuration).
  return reason;
}

export function latestCheckpoint(
  text: string,
  state: {
    messages: ExtremeMessage[];
    tasks: Record<string, TaskCardModel>;
    workspaceId: string | null;
    serverId: string | null;
  },
): TaskCardModel | undefined {
  // Only a complete request to resume unfinished work may bind to a checkpoint.
  if (!/^(?:继续(?:执行|完成|处理)?(?:我(?:的)?|上次|刚才)?(?:未完成的?任务|剩下的任务|剩余任务)|resume (?:my |the )?unfinished task)[。.!！]*$/i.test(text.trim())) return;
  for (let i = state.messages.length - 1; i >= 0; i--) {
    const message = state.messages[i];
    if (message.local) continue;
    if (message.role !== "assistant") return;
    const task = message.taskId ? state.tasks[message.taskId] : undefined;
    if (!task || task.workspaceId !== state.workspaceId ||
        (task.serverId && task.serverId !== state.serverId)) return;
    return canResumeFromCheckpoint(task) ? task : undefined;
  }
}
