import Foundation

extension String {
  func workMatches(_ pattern: String) -> Bool {
    range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
  }
  func workCapture(_ pattern: String) -> [String]? {
    guard let regex = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive),
      let match = regex.firstMatch(in: self, range: NSRange(startIndex..., in: self))
    else { return nil }
    return (0..<match.numberOfRanges).map { i in
      Range(match.range(at: i), in: self).map { String(self[$0]) } ?? ""
    }
  }
}

enum WorkIntent: Equatable {
  enum NewForm { case chat, server, database, databases }
  case settings(SettingsCategory)
  case pane(InspectorTab)
  case new(NewForm)
  case security(Int)
  case watch
  case memory(String)
  case git, automation, search, history, clear, delete
  case pin(Bool)
  case preferences([WorkPreferenceEdit])
  case schedule, retryCoverage

  static let panes: [(String, InspectorTab)] = [
    ("远程文件|文件管理|remote files", .files), ("服务监控|服务器监控|monitor|服务详情|服务列表|services|docker", .services),
    ("命令输出|终端|terminal", .terminal), ("浏览器|browser", .browser),
    ("文件变更|变更文件|changes", .changes), ("实时日志|logs", .logs),
    ("计划面板|plan panel", .plan), ("子对话|side chat", .sidechat), ("sql 面板|sql panel", .database),
  ]

  /// Only the current user's own instruction is routed here. A quoted
  /// example, a pending decision and model output must not change the UI.
  static func parse(_ input: String) -> Self? {
    let raw = input.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !raw.isEmpty, raw.utf16.count <= 4096 else { return nil }
    if let m = raw.workCapture(
      #"^(?:(?:请你?|帮我|给我|麻烦你?|please)\s*)*(?:添加|新增|创建|新建|add|create)\s*(?:一条|一个|个|a )?\s*(?:(?:Work|全局|长期|本地|global)\s*)?(?:记忆|memory)\s*(?:[：:，]\s*([\s\S]*))?$"#
    ) {
      return .memory(m[1])
    }
    let text = raw.replacingOccurrences(
      of: #"^(?:(?:请你?|帮我|麻烦你?|给我|我想|我要|在\s*Work\s*(?:模式)?[里中]?|please\s+)\s*)+"#, with: "",
      options: [.regularExpression, .caseInsensitive])
    guard
      !text.workMatches(
        #"^(?:先|请|你|帮我|\s)*(?:不要|不用|别|取消修改|怎么|如何|为什么|能否解释|解释|分析|举例|how|why|explain|don't|do not)|\x60{3}|“[^”]*”|「[^」]*」"#
      )
    else { return nil }
    if GitSuggestion.requested(text) { return .git }
    if text.workMatches(
      #"^(?:重试|重新采集|补采)(?:当前服务器的?)?(?:安全中心的?|安全值守的?|值守)?(?:覆盖不足|采集失败)的?(?:项|任务|值守任务)?[。！! ]*$|^retry (?:security )?(?:coverage gaps|failed collections)(?: on (?:this|the current) server)?[.!]?$"#
    ) {
      return .retryCoverage
    }
    guard !text.contains("\n") else { return nil }
    if text.workMatches(#"^(?:清空|清除|重置)(?:当前|本)?(?:会话|对话|聊天)?上下文[。！! ]*$|^clear context$"#) {
      return .clear
    }
    if text.workMatches(#"^(?:删除|移除)(?:这个|当前|本)(?:会话|对话|聊天)[。！! ]*$|^delete this chat$"#) {
      return .delete
    }
    if text.workMatches(#"^(?:取消置顶|置顶)(?:这个|当前|本)?(?:会话|对话|聊天|任务)[。！! ]*$"#) {
      return .pin(!text.hasPrefix("取消"))
    }
    if text.workMatches(#"^(?:导出|备份|导入|恢复|export\b|import\b).{0,8}(?:聊天|会话|对话|chat)"#) {
      return .settings(.recovery)
    }
    if text.workMatches(#"^(?:(?:开启|启用|新建|启动)(?:服务器)?安全值守|(?:start|enable) security watch)[。！!]?$"#)
    {
      return .watch
    }
    if text.workMatches(#"^/(work|settings|设置)$"#) { return .settings(.appearance) }
    if AutomationRequest.recognizes(text) { return .schedule }
    if let edits = WorkPreferenceEdit.parse(text) { return .preferences(edits) }
    let create = text.workMatches(#"^(?:新建|添加|新增|接入|创建|导入|add\b|create\b|new\b|import\b)"#)
    guard
      create
        || text.workMatches(
          #"^(?:进入|打开|查看|管理|展开|显示|配置|设置|修改|编辑|更新|测试|切换|更换|列出|open\b|show\b|manage\b|configure\b|edit\b|Work|应用|本机|客户端|settings\b)"#
        )
    else { return nil }
    if text.workMatches(#"^(?:打开|查看|进入|显示|open\b|show\b)"#), text.utf16.count < 26,
      !text.workMatches(#"设置|配置|内容|日志文件|权限|状态|[/\\:]|所有|全部|哪些|运行|分析|检查|详情页以外"#),
      text.workMatches(
        #"(?:面板|工作区|标签页|远程文件|服务监控|终端|浏览器|文件变更|附件|实时日志|terminal|browser|remote files|monitor)$"#),
      let pane = panes.first(where: { text.workMatches($0.0) })
    {
      return .pane(pane.1)
    }
    if text.workMatches("任务历史|对话历史列表|task history") { return .history }
    if text.workMatches("对话搜索|搜索对话|chat search") { return .search }
    if text.workMatches(
      #"^(?:新建|新增|添加|创建|打开|管理|new |add |open )(?:一个|一台|个|新的)?\s*(?:ssh\s*)?(?:服务器(?:连接)?|任务|对话|会话|server|chat|task)[。！! ]*$"#
    ) {
      return .new(create && text.workMatches("服务器|server") ? .server : .chat)
    }
    if text.workMatches(#"(?:数据库|redis|mysql|postgresql|database)\s*(?:连接|数据源|connection)"#),
      !text.workMatches("失败|异常|报错|是否|数量")
    {
      return .new(create ? .database : .databases)
    }
    if text.workMatches(#"mcp\b|MCP连接|MCP市场"#) {
      return .settings(text.workMatches("市场|market") ? .mcpMarket : .mcpConnections)
    }
    if text.workMatches(#"记忆(?:管理|设置|列表|内容|项|条目)?(?:$|[：:， ])|memor(?:y|ies)\b"#) {
      return .settings(text.contains("记忆设置") ? .memoryOptions : .memories)
    }
    if text.workMatches(
      "安全中心|安全值守|安全事件|通知渠道|通知通道|邮件通知|钉钉通知|企业微信通知|短信通知|安全审计|security center|notification channel")
    {
      return .security(
        text.workMatches("通知|邮件|channel")
          ? 2 : text.contains("审计") ? 3 : text.contains("事件") ? 1 : 0)
    }
    if text.workMatches(#"^(?:打开|进入|管理|open |manage )(?:Work\s*)?(?:自动化任务|automations)[。！! ]*$"#) {
      return .automation
    }
    if text.workMatches("权限设置|权限与备份|保护路径|受保护路径|备份策略|恢复备份|备份记录|^打开权限|permissions|protected path") {
      return .settings(
        text.contains("备份") ? .recovery : text.contains("路径") ? .scope : .permissions)
    }
    if text.workMatches(#"git\s*(?:密钥|秘钥|授权|凭据|keys?|credentials?)|git.{0,5}令牌"#) {
      return .settings(.git)
    }
    if text.workMatches(#"模型|供应商|AI 服务商|API\s*Key|provider|model\b"#),
      !text.workMatches("部署|下载|训练|运行环境|文件")
    {
      return .settings(.models)
    }
    let settings: [(String, SettingsCategory)] = [
      ("通知设置|提示音设置|notifications", .notifications), ("恢复与备份|对话备份|backup settings", .recovery),
      ("执行与计划|执行设置|execution settings", .execution),
      ("对话与上下文|对话设置|上下文设置|chat settings", .conversation),
      ("快捷键|shortcuts", .shortcuts), ("关于与更新|关于 Work|about work", .about),
      ("界面与动效|界面设置|外观设置|appearance|^打开(?:Work)?设置$|^open settings$", .appearance),
    ]
    return settings.first { text.workMatches($0.0) }.map { .settings($0.1) }
  }
}

extension Workspace {
  var draftIntent: WorkIntent? {
    guard chat?.current?.active != true, chat?.context.references.isEmpty != false,
      media[selected]?.isEmpty != false, !loading.contains(selected), !uploading.contains(selected)
    else { return nil }
    let intent = WorkIntent.parse(draft)
    if chat?.pasted == true || (chat == nil && pastedWelcome) {
      switch intent {
      case .watch, .retryCoverage, .pin, .clear, .delete, .preferences: return nil
      default: break
      }
    }
    return intent
  }

  @discardableResult func dispatchDraft() -> Bool {
    guard let action = draftIntent else { return false }
    let row = chat
    func needChat() { error = "请先选择对话。" }
    switch action {
    case .pane(let tab):
      guard let row else {
        needChat()
        return true
      }
      if tab == .database && row.database == nil {
        creating = true
        pendingSurface = .new(.databases)
      } else if row.database != nil && ![.database, .plan, .browser, .sidechat].contains(tab) {
        error = "请切换到服务器对话。"
        return true
      } else {
        inspect(tab)
        if tab == .terminal { outputMode.remove(toolScope) }
      }
    case .new:
      pendingSurface = action
      creating = true
    case .settings(let tab): openSettings(tab)
    case .memory:
      pendingSurface = action
      openSettings(.memories)
    case .git:
      guard let row, server != nil, row.database == nil else {
        error = "请选择服务器对话"
        return true
      }
      gitSuggestion = GitSuggestion(
        owner: row.id, serverID: row.serverId, input: draft,
        previous: row.current?.visibleReply ?? "")
    case .preferences(let changes):
      preferenceReview = PreferenceReview(owner: selected, changes: changes)
    case .automation: page = .automation
    case .security:
      pendingSurface = action
      page = .security
    case .retryCoverage:
      guard let row, row.database == nil, server != nil else {
        error = "请选择服务器对话"
        return true
      }
      retryCoverage(row)
      return true
    case .watch:
      guard let row, row.database == nil, server != nil else {
        error = "请选择服务器对话"
        return true
      }
      pendingSurface = .watch
      page = .security
      return true
    case .schedule:
      guard let row, row.database == nil, server != nil else {
        error = "请切换到目标服务器对话，在自动化任务中安排发布。"
        return true
      }
      schedulePreview = AutomationRequest.preview(row: row)
      return true
    case .history: if row?.turns.isEmpty == false { history = true } else { taskTools = true }
    case .search: search = true
    case .pin(let pinned):
      guard let row else {
        needChat()
        return true
      }
      edit(row.id) { $0.pinned = pinned }
    case .clear, .delete:
      guard let row else {
        needChat()
        return true
      }
      remove([row], clearOnly: action == .clear)
    }
    draft = ""
    return true
  }
}
