import Foundation

/// Keep the same error vocabulary as React Work's reply-recovery.ts. Remote
/// responses can echo request bodies, URLs or keys and must not become prose.
enum ReplyRecovery {
  private static let messages: [(String, String)] = [
    (#"insufficient_quota|billing_hard_limit_reached"#, "API 可用额度不足，请检查项目用量和计费限额。"),
    (
      #"context_length_exceeded|maximum context length|context length exceeded"#,
      "输入超过模型上下文上限，请缩短内容或新建对话。"
    ),
    (#"model_not_found|does not exist or you do not have access"#, "模型不存在或当前项目无权使用，请切换模型。"),
    (#"unsupported_country_region_territory"#, "模型服务不支持当前请求所在的地区。"),
    (#"invalid_api_key|HTTP 401\b"#, "API Key 认证失败，请检查密钥和服务地址（401）。"),
    (#"HTTP 403\b"#, "模型服务拒绝访问，请检查项目和模型权限（403）。"),
    (#"认证失败（API Key"#, "模型认证失败，请检查 API Key 和项目权限。"),
    (#"模型服务限流|rate_limit_exceeded|HTTP 429\b"#, "模型请求达到速率限制，请稍后重试（429）。"),
    (#"请求模型超时|HTTP (408|504)\b"#, "模型请求超时，请稍后重试或调高超时时间。"),
    (#"无法连接到模型服务"#, "无法连接到模型服务，请检查网络和服务地址。"),
    (#"模型返回了空回复"#, "模型未返回正文或工具调用，请检查输出上限或切换模型。"),
    (#"HTTP 404\b"#, "模型接口未找到，请检查服务地址和模型名称（404）。"),
    (#"HTTP 402\b"#, "模型服务要求付费，请检查 API 计费状态（402）。"),
    (#"too_many_tools|tools.{0,8}array too long"#, "本次请求的工具数量超过模型上限（tools）。"),
    (#"invalid_tool_definition|invalid_function_parameters"#, "模型不接受本次工具定义（tools），请检查所选工具的参数格式。"),
    (#"invalid_param_reasoning_effort"#, "模型接口拒绝了推理配置，请检查该模型的接口兼容性。"),
    (#"response_output_limit|回复达到当前输出上限"#, "模型本次输出已被服务商截断，未执行这条回复中的操作。可从已完成的步骤继续。"),
    (#"response_content_filter"#, "模型服务因内容过滤停止了本次回复。"),
    (#"response_stream_interrupted|invalid_response|response_failed"#, "未收到模型的完整回复，本轮未派发新的工具调用。"),
    (#"invalid_tool_call"#, "模型返回的工具调用不完整，本轮未执行。"),
    (#"invalid_param_temperature"#, "模型不支持当前采样参数（temperature）。"),
    (#"invalid_param_max_(completion_)?tokens"#, "模型拒绝了输出长度参数，请检查输出上限。"),
    (#"invalid_param_messages"#, "模型不接受当前消息格式（messages），请新建对话重试。"),
    (#"invalid_param_model"#, "模型接口拒绝了当前型号（model），请切换模型。"),
    (#"HTTP (400|422)\b|unsupported_parameter|unsupported_value"#, "模型拒绝了请求参数，请检查模型、推理档位和工具支持。"),
    (#"HTTP 5\d\d\b"#, "模型服务暂时异常，请稍后重试。"),
  ]
  static func label(_ reason: String) -> String {
    let value = reason.trimmingCharacters(in: .whitespacesAndNewlines)
    func matches(_ pattern: String) -> Bool {
      value.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    if matches(
      #"余额不足|余额已用完|\binsufficient[ _-](?:balance|credits?|funds)\b|\bcredit balance is too low\b|\bnot enough credits\b"#
    ) {
      return "模型账户余额不足，请充值后重试。"
    }
    if messages.contains(where: { $0.1 == value }) { return value }
    if matches(#"模型服务返回|认证失败（API Key|模型服务限流|请求模型超时|无法连接到模型服务|^HTTP \d{3}"#) {
      return messages.first { matches($0.0) }?.1 ?? "回复中断"
    }
    if matches(
      #"error (?:sending request|decoding response)|https?://|fetch failed|sk-[\w-]{9,}|Bearer\s+\S+"#
    ) {
      return "回复中断"
    }
    return value.isEmpty ? "回复中断" : value
  }

  static func isStopMessage(_ text: String) -> Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines)
      .range(of: #"^(已停止|Stopped)[。.]?$"#, options: [.caseInsensitive, .regularExpression]) != nil
  }

  static func requestsCheckpoint(_ text: String) -> Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines).range(
      of:
        #"^(?:继续(?:执行|完成|处理)?(?:我(?:的)?|上次|刚才)?(?:未完成的?任务|剩下的任务|剩余任务)|resume (?:my |the )?unfinished task)[。.!！]*$"#,
      options: [.caseInsensitive, .regularExpression]) != nil
  }
}

extension Turn {
  var canResume: Bool {
    ["failed", "interrupted", "cancelled"].contains(status) && deployment != true
      && archived != true && filenames?.isEmpty != false && !steps.isEmpty
  }

  /// Tool boundaries move earlier prose to preceding. Strip it only from the
  /// incoming full snapshot; a delayed snapshot must not roll back live text.
  mutating func reconcileReply(_ snapshot: AgentSnapshot) {
    if !snapshot.cwd.isEmpty { workingDirectory = snapshot.cwd }
    let prefix = (preceding ?? []).map(\.text).joined()
    var body = PanelRequest.strip(snapshot.content)
    if !prefix.isEmpty && body.hasPrefix(prefix) { body = String(body.dropFirst(prefix.count)) }
    failureReason = nil
    switch snapshot.status {
    case "success":
      if !snapshot.content.isEmpty { answer = body }
    case "failed", "interrupted":
      failureReason = ReplyRecovery.label(snapshot.error ?? "回复中断")
    case "cancelled":
      if ReplyRecovery.isStopMessage(answer) { answer = "" }
      if answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        !ReplyRecovery.isStopMessage(body)
      {
        answer = body
      }
    default:
      if !body.isEmpty, !answer.hasPrefix(body), !prefix.hasPrefix(snapshot.content) {
        answer = body
      }
    }
  }

  var visibleReply: String {
    ((preceding ?? []).map(\.text) + [displayAnswer]).filter { !$0.isEmpty }.joined(
      separator: "\n\n")
  }
}
