import LocalAuthentication
import SwiftUI
import UserNotifications

enum Destination: String, CaseIterable, Identifiable {
  case chat = "首页"
  case settings = "设置"
  case memory = "记忆"
  case permissions = "权限与备份"
  case mcp = "MCP"
  case security = "安全中心"
  case automation = "自动化任务"
  var id: Self { self }
  var symbol: String {
    switch self {
    case .chat: "house"
    case .settings: "gearshape"
    case .memory: "brain"
    case .permissions: "lock.shield"
    case .mcp: "puzzlepiece.extension"
    case .security: "shield.lefthalf.filled"
    case .automation: "clock.arrow.circlepath"
    }
  }
}
enum SidebarFilter: String, CaseIterable, Identifiable {
  case all = "全部"
  case running = "执行中"
  case attention = "待关注"
  case unread = "未读"
  var id: Self { self }
}

@MainActor @Observable final class Workspace {
  let runtime = OpsRuntime()
  var chats = [ExtremeWorkspace]()
  var servers = [Server]()
  var providers = [Provider]()
  var selected = ""
  var provider = ""
  var model = ""
  var page = Destination.chat
  var snapshots = [String: AgentSnapshot]()
  var sessions = [String: String]() {
    didSet {
      let active = Set(sessions.values)
      monitors = monitors.filter { active.contains($0.value.session) }
      if let pending = serviceConfig, !active.contains(pending.session) { serviceConfig = nil }
      for (key, log) in logSessions where sessions[log.server] != log.session {
        log.stop()
        logSessions[key] = nil
      }
    }
  }
  @ObservationIgnored var serviceBrowseID: UUID?
  var serviceConfig: ServiceFileRequest?
  var remoteEditor: RemoteEditor?
  var remoteFileRevision = 0
  var remoteFolder: (owner: String, session: String, path: String)?
  @ObservationIgnored var panelRequests = [String: UUID]()
  @ObservationIgnored var pendingPanels = [String: PendingPanel]()
  @ObservationIgnored var livePanelSessions = [String: String]()
  var security: JSON = .null
  var jobs = [JSON]()
  var section = 0
  var blockedDelete: String?
  var sidebar = !UserDefaults.standard.bool(forKey: "work.railCollapsed") {
    didSet { if ready { UserDefaults.standard.set(!sidebar, forKey: "work.railCollapsed") } }
  }
  var taskTools = false
  var initialDraft = ""
  @ObservationIgnored var browserTabs = [String: WorkBrowserTab]()
  var browserURLs = [String: URL]()
  var inspectorExpanded = false
  var paneOrder = [String: [InspectorInstance]]()
  var paneRecent = [String: [InspectorInstance]]()
  var inspectorTabs: [String: [InspectorTab]] { paneOrder.mapValues { $0.map(\.kind) } }
  var outputTargets = [String: OutputTarget]()
  var outputMode = Set<String>()
  var fileFolders = [String: String]()
  @ObservationIgnored var shells = [String: ShellSession]()
  @ObservationIgnored var monitors = [String: WorkMonitor]()
  @ObservationIgnored var logSessions = [String: LogSession]()
  var lastTab = [String: InspectorTab]()
  var paneVisibility = [String: Bool]()
  var inspector = false
  var search = false
  var settingsOpen = false
  var pendingSurface: WorkIntent?
  var gitSuggestion: GitSuggestion?
  var preferenceReview: PreferenceReview?
  var schedulePreview: AutomationRequest?
  var settingsTab = SettingsCategory.appearance
  var sidebarFilter = SidebarFilter.all
  var navigationBack = [String]()
  var navigationForward = [String]()
  var navigatingHistory = false
  var windowPinned = false {
    didSet {
      if let window = messageWindow, window.attachedSheet == nil, window.sheetParent == nil {
        window.level = windowPinned ? .floating : .normal
      }
    }
  }
  @ObservationIgnored weak var messageWindow: NSWindow?
  var editingServer: String?
  var creating = false
  var importingHistory = false
  var error: String?
  var defaultMode = UserDefaults.standard.string(forKey: "work.defaultMode") ?? "ask" {
    didSet { if ready { UserDefaults.standard.set(defaultMode, forKey: "work.defaultMode") } }
  }
  var serverModes =
    (UserDefaults.standard.dictionary(forKey: "work.serverModes") as? [String: String]) ?? [:]
  {
    didSet { if ready { UserDefaults.standard.set(serverModes, forKey: "work.serverModes") } }
  }
  var allowSudo = UserDefaults.standard.object(forKey: "work.allowSudo") as? Bool ?? true {
    didSet { if ready { UserDefaults.standard.set(allowSudo, forKey: "work.allowSudo") } }
  }
  var permission: String {
    get { effectiveMode(chat) }
    set {
      if let chat { edit(chat.id) { $0.permissionMode = newValue } } else { defaultMode = newValue }
    }
  }
  func effectiveMode(_ row: ExtremeWorkspace?) -> String {
    let value = row?.permissionMode ?? row.flatMap { serverModes[$0.serverId] } ?? defaultMode
    return ["readonly", "ask", "full"].contains(value) ? value : "ask"
  }
  var locked = false
  var ready = false
  var failedToStart = false
  var mcp = [McpServer]()
  let mcpDirectory = McpDirectory()
  var probing = Set<String>()
  var failedChecks = Set<String>()
  var skillChecks = [String: Set<String>]()
  var mcpError: String?
  var running = Set<String>()
  var loading = Set<String>()
  static var interfaceLocale: String {
    (UserDefaults.standard.string(forKey: "work.interfaceLanguage") ?? Locale.preferredLanguages
      .first ?? "zh").hasPrefix("en") ? "en-US" : "zh-CN"
  }
  var answered = Set<String>()
  var deciding = Set<String>()
  var copiedInChat: (owner: String, nonce: UUID)?
  var feedbackLabel: String?
  var cardFailures = [String: String]()
  var queueEditing = [String: QueuedMessage]()
  var trayStates = [String: TraySelection]()
  var pendingChange = [String: String]()
  var autoQueue = Set<String>()
  var connecting = Set<String>()
  @ObservationIgnored var readingPositions = [String: ReadingPosition]()
  @ObservationIgnored var expandedRows = [String: Set<String>]()
  @ObservationIgnored var servicePanels = [ServiceKey: ServicePanel]()
  var selectedServicePanels = [String: ServicePanel]()
  var selectedServiceLogs = [String: ServiceLog]()
  var servicePanel: ServicePanel? {
    get { selectedServicePanels[selected] }
    set { selectedServicePanels[selected] = newValue }
  }
  var serviceLog: ServiceLog? {
    get { selectedServiceLogs[selected] }
    set { selectedServiceLogs[selected] = newValue }
  }
  var focusedHistory: String?
  var queuedMedia = [String: [MediaPart]]()
  var budget: Int?

  var unread = Set<String>()
  var effort = "auto"
  var history = false
  var filter = ""
  var turnFocus: String?
  var review: Turn?
  var media = [String: [MediaPart]]()
  var uploading = Set<String>()
  var uploads = [String: UploadReceipt]()
  var uploadProgress = [String: (String, Int)]()
  var composeReview: ComposeReview?
  var composeProjects = [String: [String: String]]()
  var composeRuns = [String: Task<Void, Never>]()
  var displayServer: String { chat?.database?.name ?? server?.name ?? "服务器已删除" }
  var pending: Bool { snapshot?.pendingApproval != nil || snapshot?.pendingQuestion != nil }

  var selectedTab = InspectorTab.terminal
  @ObservationIgnored private var reading = Set<String>()
  @ObservationIgnored private var launching = Set<String>()
  @ObservationIgnored private var notified = Set<String>()
  @ObservationIgnored private var eventTask: Task<Void, Never>?
  @ObservationIgnored private var poll: Task<Void, Never>?
  @ObservationIgnored private var pendingSaves = [String: Task<Void, Never>]()
  @ObservationIgnored private var checkpoints = [String: Task<Void, Never>]()
  var chat: ExtremeWorkspace? { chats.first { $0.id == selected } }
  var server: Server? { servers.first { $0.id == chat?.serverId } }
  var session: String? { sessions[chat?.serverId ?? ""] }
  var snapshot: AgentSnapshot? { snapshots[chat?.current?.id ?? ""] }
  @ObservationIgnored weak var messageEditor: NSTextView?
  var inputFocused = false
  var dbReplies = [String: QueryResult]()
  var sideThreads = [String: SideThread]()
  var dbStreams = [String: String]()
  var dbGrants = [String: Set<String>]()
  var dbDialogs = [String: DatabaseDialog]()
  var dbPending = [String: DatabaseProposal]()
  var dbTasks = [String: Task<Void, Never>]()
  var databaseList = [JSON]()
  var dbLastQuery = [String: (String, QueryResult)]()
  var dbSQL = [String: String]()
  var pastedWelcome = false
  var draft: String {
    get { chat?.draft ?? initialDraft }
    set {
      if chat == nil {
        initialDraft = newValue
        if newValue.isEmpty { pastedWelcome = false }
      } else { edit(selected) { $0.draft = newValue } }
    }
  }
  var policy: JSON { .object(["mode": .string(permission), "protectedPaths": protectedPaths]) }
  var protectedPaths: JSON {
    .array(
      (UserDefaults.standard.string(forKey: "protected") ?? "").split(separator: "\n").map {
        .string(String($0))
      })
  }
  func perform(_ work: @escaping @MainActor () async throws -> Void) {
    Task {
      do { try await work() } catch is CancellationError {} catch {
        self.error = error.localizedDescription
      }
    }
  }
  func boot() async {
    let env = ProcessInfo.processInfo.environment
    guard !ready, env["XCTestConfigurationFilePath"] == nil, env["XCTestBundlePath"] == nil else {
      return
    }
    failedToStart = false
    if UserDefaults.standard.bool(forKey: "touchID") {
      locked = true
      guard await authenticate() else { return }
    }
    await open(at: URL.applicationSupportDirectory.appending(path: "ops-workbench"))
  }
  func shutdown() async {
    releaseTools()
    autoQueue.removeAll()
    for task in dbTasks.values { task.cancel() }
    for task in composeRuns.values { task.cancel() }
    poll?.cancel()
    eventTask?.cancel()
    for save in pendingSaves.values { await save.value }
    for checkpoint in checkpoints.values { await checkpoint.value }
    await runtime.shutdown()
    ready = false
  }
  var dataDirectory: URL?
  func open(at dir: URL) async {
    do {
      try await runtime.start(at: dir)
      dataDirectory = dir
      let stream = runtime.bus.stream()
      eventTask = Task { [weak self] in for await event in stream { self?.receive(event) } }
      try await refresh()
      let list = try await runtime.call("extreme_native_workspace_list").list
      chats = try list.filter { $0["id"].text.hasPrefix("native-") }.map {
        try $0.decode(ExtremeWorkspace.self)
      }
      choose(chats.first?.id ?? "")
      ready = true
      for row in chats where row.current?.active == true {
        if row.database != nil || row.current?.deployment == true {
          edit(row.id) { $0.turns[$0.turns.count - 1].status = "interrupted" }
          continue
        }
        if let id = row.current?.id { await sync(id, recovering: true) }
      }
      poll = Task { [weak self] in
        var tick = 0
        while !Task.isCancelled {
          try? await Task.sleep(for: .seconds(2))
          guard let self else { return }
          for id in self.running { await self.sync(id) }
          if tick % 5 == 0 {
            for (server, id) in self.sessions {
              if (try? await self.runtime.call("ssh_status", ["sessionId": .string(id)]).flag)
                == false, self.sessions[server] == id
              {
                self.sessions.removeValue(forKey: server)
              }
            }
          }
          if tick % 5 == 0 { await self.automations() }
          tick += 1
        }
      }
    } catch {
      eventTask?.cancel()
      failedToStart = true
      self.error = error.localizedDescription
    }
  }
  func authenticate() async -> Bool {
    do {
      locked =
        !(try await LAContext().evaluatePolicy(
          .deviceOwnerAuthenticationWithBiometrics, localizedReason: "解锁 BLS Work"))
      return !locked
    } catch {
      self.error = error.localizedDescription
      return false
    }
  }
  func refresh() async throws {
    async let endpoints = runtime.invoke("server_list", as: [Server].self)
    async let models = runtime.invoke("ai_provider_list", as: [Provider].self)
    (servers, providers) = try await (endpoints, models)
    if !providers.contains(where: { $0.id == provider && $0.enabled }) {
      let p = providers.first { $0.enabled && $0.is_default } ?? providers.first { $0.enabled }
      provider = p?.id ?? ""
      model = p?.model ?? ""
    }
    databaseList = try await runtime.call("db_profile_list").list
    try await counts()
    await reloadMcp()
  }
  func counts() async throws {
    security = try await runtime.call("security_snapshot")
    jobs = try await runtime.call("work_automation_list").list
  }
  func newChat(_ server: Server) {
    var row = ExtremeWorkspace(title: "新任务", serverId: server.id)
    if !provider.isEmpty {
      row.modelChoice = ChatModel(provider: provider, model: model, effort: effort, budget: budget)
    }
    chats.insert(row, at: 0)
    choose(row.id)
    save(row.id)
    creating = false
  }
  func sideThread(_ id: String) -> SideThread {
    if let thread = sideThreads[id] { return thread }
    let thread = SideThread()
    sideThreads[id] = thread
    return thread
  }
  func choose(_ id: String) {
    serviceBrowseID = nil
    if selected != id { sideThreads[selected]?.stop(self) }
    if !selected.isEmpty && selected != id {
      paneVisibility[selected] = inspector
      if !navigatingHistory && chats.contains(where: { $0.id == selected }) && !id.isEmpty {
        if navigationBack.last != selected { navigationBack.append(selected) }
        if navigationBack.count > 40 { navigationBack.removeFirst(navigationBack.count - 40) }
        navigationForward.removeAll()
      }
    }
    let changed = selected != id
    selected = id
    if changed {
      inspector = paneVisibility[id] ?? UserDefaults.standard.bool(forKey: "work.openPane")
    }
    focusedHistory = nil
    if let chosen = chat?.modelChoice,
      providers.contains(where: { $0.id == chosen.provider && $0.enabled })
    {
      provider = chosen.provider
      model = chosen.model
      effort = "auto"
      budget = chosen.budget
    }
    inspectorExpanded = false
    selectedTab = lastTab[id] ?? (chat?.database != nil ? .database : .files)
    if selectedTab == .services, let panel = servicePanel, selectedChatMatches(panel.key) {
      focusedHistory = panel.key.turn
    }
    if chat == nil { inspector = false }
    unread.remove(id)
    turnFocus = nil
    filter = ""
    page = .chat
    search = false
    consumePanel()
    if ready, chat?.database == nil, chat?.current?.archived != true,
      let task = chat?.current?.id
    {
      Task { await sync(task) }
    }
  }
  var canGoBack: Bool {
    navigationBack.contains { id in id != selected && chats.contains(where: { $0.id == id }) }
  }
  var canGoForward: Bool {
    navigationForward.contains { id in id != selected && chats.contains(where: { $0.id == id }) }
  }
  func goBack() {
    while let target = navigationBack.popLast() {
      if target != selected, chats.contains(where: { $0.id == target }) {
        if !selected.isEmpty { navigationForward.append(selected) }
        navigatingHistory = true
        defer { navigatingHistory = false }
        choose(target)
        return
      }
    }
  }
  func goForward() {
    while let target = navigationForward.popLast() {
      if target != selected, chats.contains(where: { $0.id == target }) {
        if !selected.isEmpty { navigationBack.append(selected) }
        navigatingHistory = true
        defer { navigatingHistory = false }
        choose(target)
        return
      }
    }
  }
  func openSettings(_ tab: SettingsCategory? = nil) {
    if let tab { settingsTab = tab }
    settingsOpen = true
  }
  func edit(_ id: String, _ change: (inout ExtremeWorkspace) -> Void) {
    guard let i = chats.firstIndex(where: { $0.id == id }) else { return }
    change(&chats[i])
    save(id)
  }
  func save(_ id: String) {
    guard let i = chats.firstIndex(where: { $0.id == id }) else { return }
    chats[i].updatedAt = max(chats[i].updatedAt + 1, Int64(Date.now.timeIntervalSince1970 * 1000))
    let chat = chats[i]
    let previous = pendingSaves[id]
    previous?.cancel()
    pendingSaves[id] = Task {
      await previous?.value
      do {
        try await Task.sleep(for: .milliseconds(160))
        try await runtime.call(
          "extreme_native_workspace", ["id": .string(id), "payload": try .encode(chat)])
      } catch is CancellationError {} catch { self.error = error.localizedDescription }
    }
  }
  func remove(_ rows: [ExtremeWorkspace], clearOnly: Bool = false) {
    if let row = rows.first(where: { deletionBlocked($0) }) {
      blockedDelete = row.id
      return
    }
    guard !rows.isEmpty, let window = NSApp.keyWindow else { return }
    let alert = NSAlert()
    alert.messageText =
      clearOnly ? "清空对话与附件？" : rows.count == 1 ? "删除「\(rows[0].title)」？" : "清空已结束的对话？"
    alert.informativeText =
      clearOnly ? "将清空当前对话和附件。保留未发送的草稿、队列、任务记录和服务器文件。" : "将删除本地对话和任务历史。此操作无法撤销。"
    alert.alertStyle = .warning
    alert.addButton(withTitle: clearOnly ? "清空" : "删除").hasDestructiveAction = true
    alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
    perform {
      guard await alert.beginSheetModal(for: window) == .alertFirstButtonReturn else { return }
      for row in rows {
        guard let current = self.chats.first(where: { $0.id == row.id }),
          current.current?.active != true, !self.loading.contains(row.id),
          !self.uploading.contains(row.id)
        else { continue }
        if clearOnly {
          self.clearConversation(current.id)
          continue
        }
        self.autoQueue.remove(row.id)
        self.sideThreads.removeValue(forKey: row.id)?.stop(self)
        self.media[row.id] = nil
        self.queueEditing[row.id] = nil
        self.trayStates[row.id] = nil
        self.pendingChange[row.id] = nil
        self.dbGrants[row.id] = nil
        self.dbLastQuery[row.id] = nil
        self.dbSQL[row.id] = nil
        self.browserURLs[row.id] = nil
        self.servicePanels = self.servicePanels.filter { $0.key.owner != row.id }
        self.readingPositions[row.id] = nil
        self.expandedRows[row.id] = nil
        self.paneVisibility[row.id] = nil
        self.lastTab[row.id] = nil
        self.releaseTools(row.id)
        self.composeProjects[row.id] = nil
        self.uploads[row.id] = nil
        for entry in row.queue { self.queuedMedia[entry.id] = nil }
        self.loading.insert(row.id)
        defer { self.loading.remove(row.id) }
        let save = self.pendingSaves.removeValue(forKey: row.id)
        save?.cancel()
        await save?.value
        for turn in current.turns {
          await self.checkpoints.removeValue(forKey: turn.id)?.value
          self.snapshots.removeValue(forKey: turn.id)
          self.dbReplies[turn.id] = nil
          if current.database != nil || turn.deployment == true || turn.archived == true {
            continue
          }
          try await self.runtime.call("extreme_task_delete", ["id": .string(turn.id)])
        }
        try await self.runtime.call("extreme_native_workspace", ["id": .string(row.id)])
        self.chats.removeAll { $0.id == row.id }
      }
      if self.chat == nil { self.choose(self.chats.first?.id ?? "") }
    }
  }
  @ObservationIgnored private var connectingTasks = [String: Task<String, Error>]()
  func connect(_ server: Server, login: SSHLogin? = nil) async throws -> String {
    if let pending = connectingTasks[server.id] { return try await pending.value }
    let connection = Task { try await openSSH(server, login: login) }
    connectingTasks[server.id] = connection
    connecting.insert(server.id)
    defer {
      connectingTasks[server.id] = nil
      connecting.remove(server.id)
    }
    return try await connection.value
  }
  private func openSSH(_ server: Server, login: SSHLogin?) async throws -> String {
    if let id = sessions[server.id],
      try await runtime.call("ssh_status", ["sessionId": .string(id)]).flag
    {
      return id
    }
    sessions[server.id] = nil
    let id = UUID().uuidString
    var args: Args = ["sessionId": .string(id), "serverId": .string(server.id)]
    if let login {
      try login.apply(to: &args)
    } else if server.credential_id == nil {
      let prompted = try await SSHLogin.ask(server: server, runtime: runtime)
      try prompted.apply(to: &args)
    }
    for _ in 0..<3 {
      let status = try await runtime.call("ssh_connect_monitor", args)
      guard status["host"].text == server.host, status["port"].text == String(server.port),
        status["session_id"].text == id
      else {
        if status["status"] == "connected" {
          _ = try? await runtime.call("ssh_disconnect", ["sessionId": .string(id)])
        }
        throw WorkError("连接目标与所选服务器不一致，已中止连接。")
      }
      if status["status"] == "connected" {
        sessions[server.id] = id
        if skillChecks[id] == nil {
          Task { await self.probeSkills(for: id, host: server.id) }
        }
        return id
      }
      try await verifyHostIdentity(status)
    }
    throw WorkError("无法确认主机身份")
  }
  func verifyHostIdentity(_ status: JSON) async throws {
    guard let window = NSApp.keyWindow,
      ["host_key_unknown", "host_key_changed"].contains(status["status"].text)
    else { throw WorkError("无法确认主机身份") }
    let alert = NSAlert()
    alert.alertStyle = .warning
    alert.messageText = status["status"] == "host_key_changed" ? "主机密钥已更改" : "首次连接此主机"
    alert.informativeText =
      "请通过可信渠道核对 \(status["challenge_host"].text):\(status["challenge_port"].text) 的指纹。\n\n\(status["fingerprint"].text)"
    if !status["known_fingerprint"].text.isEmpty {
      alert.informativeText += "\n\n原指纹\n" + status["known_fingerprint"].text
    }
    alert.addButton(withTitle: "取消")
    alert.addButton(withTitle: "已核对，信任")
    guard await alert.beginSheetModal(for: window) == .alertSecondButtonReturn else {
      throw CancellationError()
    }
    try await runtime.call(
      "known_host_trust",
      [
        "host": status["challenge_host"], "port": status["challenge_port"],
        "fingerprint": status["fingerprint"], "fingerprintType": status["fingerprint_type"],
        "trust": true,
      ])
  }
  func startTurn(
    _ row: ExtremeWorkspace, input: String, resume: Bool, queued: String?, fromDraft: Bool
  ) {
    if let target = row.database {
      startDatabase(row, target: target, input: input, queued: queued, fromDraft: fromDraft)
      return
    }
    let choice = choiceFor(row)
    guard let server = servers.first(where: { $0.id == row.serverId }),
      providers.contains(where: { $0.id == choice.provider && $0.enabled })
    else {
      deliveryFailure(row.id, queued, "请先选择服务器并启用模型。")
      return
    }
    let parts = queued.flatMap { queuedMedia[$0] } ?? (fromDraft ? (media[row.id] ?? []) : [])
    if let queued, let files = row.queue.first(where: { $0.id == queued })?.filenames,
      !files.isEmpty, parts.isEmpty
    {
      deliveryFailure(row.id, queued, "附件已失效，请恢复到输入框并重新选择。")
      return
    }
    if selected == row.id { focusedHistory = nil }
    let style = row.preference ?? "自动"
    let turn: Turn
    if resume {
      guard let current = row.current, current.canResume else { return }
      turn = current
    } else {
      turn = Turn(
        prompt: input, model: choice.model, started: Int64(Date.now.timeIntervalSince1970 * 1000),
        filenames: parts.map(\.name))
    }
    loading.insert(row.id)
    let prefs = UserDefaults.standard
    let permission = effectiveMode(row)
    var request: Args = [
      "reasoningEffort": .string(choice.effort), "planRequired": .bool(resume && turn.needsPlan),
      "taskId": .string(turn.id), "serverId": .string(server.id), "server": .string(server.name),
      "workspaceId": .string(row.id), "providerId": .string(choice.provider),
      "model": .string(choice.model),
      "permissionMode": .string(permission),
      "allowSudo": .bool(allowSudo && permission != "readonly"),
      "autoApproveWrites": .bool(permission == "full"), "protectedPaths": protectedPaths,
      "backupBeforeWrite": .bool(!prefs.bool(forKey: "skipWriteBackup")),
      "backupBeforeDelete": .bool(!prefs.bool(forKey: "skipDeleteBackup")),
      "backupRetentionDays": .int(Int64(prefs.integer(forKey: "retention").nonzero ?? 30)),
      "cwd": .string(row.turns.reversed().first { $0.workingDirectory != nil && $0.archived != true }?.workingDirectory ?? "."),
      "locale": .string(Self.interfaceLocale),
    ]
    request["approvalTimeoutSeconds"] = .int(
      Int64(prefs.object(forKey: "approvalTimeout") as? Int ?? 300))
    request["commandTimeoutSeconds"] = .int(
      Int64(prefs.object(forKey: "commandTimeout") as? Int ?? 600))
    request["maxRounds"] = .int(Int64(WorkPreferenceEdit.roundLimit(prefs)))
    if let locale = prefs.string(forKey: "replyLanguage"), locale != "auto" {
      request["replyLanguage"] = .string(locale)
    }
    if let budget = choice.budget { request["contextBudget"] = .int(Int64(budget)) }
    let scope = row.requestContext(queued, fromDraft: fromDraft)
    let visible = selected == row.id && inspector && selectedTab == .terminal && !outputMode.contains(toolScope)
    let terminal = !resume && scope.shouldIncludeTerminal(input, visible: visible)
      ? terminalContext(for: row) : nil
    perform {
      defer {
        self.loading.remove(row.id)
        self.launching.remove(turn.id)
        self.advance(row.id)
      }
      do {
        let selection = try await self.selectedMcp(for: row)
        request["enabledMcpTools"] = .array(selection.map(JSON.string))
        let session = try await self.connect(server)
        request["sessionId"] = .string(session)
        request["enabledBuiltins"] = .array(
          row.builtins(self.skillChecks[session], input: input).map(JSON.string))
        if !resume {
          let context = await self.contextForAgent(
            row: row, input: input, context: scope, terminal: terminal,
            explicit: fromDraft && parts.isEmpty)
          var messages = scope.messages(row, query: input)
          let instruction = style == "自动" ? "" : "\n用户希望本次回复采用" + style + "风格。"
          var user: Args = [
            "role": "user", "content": .string(input), "context": .string(context + instruction),
          ]
          if !parts.isEmpty {
            user["parts"] = .array(
              [.object(["type": "text", "text": .string(input)])] + parts.map(\.value))
          }
          messages.append(.object(user))
          request["messages"] = .array(messages)
          self.edit(row.id) { chat in
            if chat.turns.isEmpty && chat.customTitle != true
              && ["新任务", "新聊天"].contains(chat.title)
            {
              chat.title = ExtremeWorkspace.automaticTitle(input)
            }
            chat.turns.append(turn)

          }
        } else {
          await self.checkpoints[turn.id]?.value
          request["plan"] = turn.plan
          request["carryUsage"] = turn.usage?["cumulative"]
          if turn.planSteps.isEmpty { request["plan"] = nil }
        }
        self.panelRequests[row.id] = nil
        self.pendingPanels[row.id] = nil
        self.livePanelSessions[turn.id] = session
        self.launching.insert(turn.id)
        self.snapshots.removeValue(forKey: turn.id)
        self.running.insert(turn.id)
        do {
          let first = try await self.runtime.invoke(
            resume ? "ai_agent_resume" : "ai_agent_run", ["request": .object(request)],
            as: AgentSnapshot.self)
          self.accepted(row.id, queued)
          if fromDraft {
            self.consumeDraft(row)
            if !parts.isEmpty {
              self.media[row.id]?.removeAll { part in parts.contains { $0.id == part.id } }
            }
          }
          self.apply(first)
          self.launching.remove(turn.id)
          await self.sync(turn.id)
        } catch {
          self.livePanelSessions[turn.id] = nil
          self.running.remove(turn.id)
          if !resume {
            self.edit(row.id) {
              $0.turns.removeAll { $0.id == turn.id }

            }
          }
          throw error
        }
      } catch {
        self.deliveryFailure(
          row.id, queued, error is CancellationError ? "已取消连接" : ReplyRecovery.label(error.localizedDescription))
      }
    }
  }
  func receive(_ event: OpsEvent) {
    switch event {
    case .agent(let a):
      guard running.contains(a.taskId),
        let i = chats.firstIndex(where: { $0.current?.id == a.taskId })
      else { return }
      let currentIndex = chats[i].turns.count - 1
      if let plan = a.plan { chats[i].turns[currentIndex].plan = plan }
      if a.kind == "tool_batch_started" { chats[i].turns[currentIndex].batchOpen = true }
      if a.kind == "tool_batch_finished" { chats[i].turns[currentIndex].batchOpen = false }
      if a.kind == "text_delta" && ["analysis", "reasoning"].contains(a.phase ?? "") {
        if let text = a.content {
          let now = Int64(Date.now.timeIntervalSince1970 * 1000)
          if chats[i].turns[currentIndex].thinkingStarted == nil {
            chats[i].turns[currentIndex].thinkingStarted = now
          }
          chats[i].turns[currentIndex].reasoning =
            (chats[i].turns[currentIndex].reasoning ?? "") + text
          chats[i].turns[currentIndex].thinkingMs =
            max(0, now - (chats[i].turns[currentIndex].thinkingStarted ?? now))
        }
        return
      }
      if a.kind == "text_delta" {
        if let started = chats[i].turns[currentIndex].thinkingStarted,
          chats[i].turns[currentIndex].thinkingMs == nil
        {
          chats[i].turns[currentIndex].thinkingMs = max(
            0, Int64(Date.now.timeIntervalSince1970 * 1000) - started)
        }
        chats[i].turns[currentIndex].streamingText = true
      } else if a.runtimePhase != nil
        || ["tool_batch_started", "tool_started", "approval_required", "question_required"]
          .contains(a.kind)
      {
        chats[i].turns[currentIndex].streamingText = false
      }
      if ["tool_started", "approval_required", "question_required"].contains(a.kind),
        let index = a.stepIndex
      {
        let t = chats[i].turns.count - 1
        let prose = chats[i].turns[t].answer
        if !prose.isEmpty
          && chats[i].turns[t].preceding?.contains(where: { $0.before == index }) != true
        {
          chats[i].turns[t].preceding =
            (chats[i].turns[t].preceding ?? []) + [StepText(before: index, text: prose)]
          chats[i].turns[t].answer = ""
        }
      }
      if a.kind == "steer_applied" {
        chats[i].turns[currentIndex].streamingText = false
        chats[i].turns[currentIndex].phase = "executing"
      }
      if a.kind == "service_list", let list = a.serviceList {
        let index = chats[i].turns.count - 1
        chats[i].turns[index].upsertServiceList(list)
      }
      if let phase = a.runtimePhase ?? a.phase {
        chats[i].turns[chats[i].turns.count - 1].phase = phase
      }
      if let context = a.context { chats[i].turns[chats[i].turns.count - 1].usage = context }
      if ["tool_started", "tool_output", "tool_finished"].contains(a.kind) {
        streamStep(a, row: i)
      }
      if a.kind == "text_delta", let text = a.content {
        chats[i].turns[chats[i].turns.count - 1].answer += text
        return
      }
      if a.kind == "approval_required", notified.insert(a.taskId + (a.callId ?? "")).inserted,
        NSApp?.isActive != true || chats[i].id != selected || page != .chat
      {
        notify(chats[i].title, workspace: chats[i].id)
      }
      if a.kind != "tool_output" { Task { await sync(a.taskId) } }
    case .named(let topic, let data):
      if topic.hasPrefix("sftp-upload-"),
        let (id, count) = uploadProgress[String(topic.dropFirst("sftp-upload-".count))]
      {
        uploadProgress[String(topic.dropFirst("sftp-upload-".count))] = (id, count + 1)
        uploads[id]?.completed = count + 1
        uploads[id]?.latest = data.text
      }
      if topic == "ai-chat-delta" {
        let id = data["taskId"].text
        if let thread = sideThreads.values.first(where: { $0.pending == id }) {
          thread.delta(id, data["delta"].text)
        } else {
          receiveDatabase(data)
        }
      }
      if topic == "security-changed" || topic == "work-automation-changed" {
        perform { try await self.counts() }
      }
    default: break
    }
  }
  func sync(_ id: String, recovering: Bool = false) async {
    guard !launching.contains(id), reading.insert(id).inserted else { return }
    defer { reading.remove(id) }
    do {
      if let s = try await runtime.invoke(
        "agent_snapshot", ["taskId": .string(id)], as: AgentSnapshot?.self)
      {
        apply(s)
      } else if recovering, let row = chats.first(where: { $0.current?.id == id }) {
        edit(row.id) { $0.turns[$0.turns.count - 1].status = "interrupted" }
      }
    } catch { self.error = error.localizedDescription }
  }
  func apply(_ s: AgentSnapshot) {
    guard let i = chats.firstIndex(where: { $0.current?.id == s.taskId }),
      var turn = chats[i].current,
      (snapshots[s.taskId]?.updatedAt ?? -1) <= s.updatedAt
    else { return }
    if let old = snapshots[s.taskId], !["running", "waiting"].contains(old.status),
      ["running", "waiting"].contains(s.status)
    {
      return
    }
    for value in [s.pendingApproval?["callId"], s.pendingQuestion?["questionId"]].compactMap({ $0 })
    where answered.contains(s.taskId + "/" + value.text) { return }
    if let old = snapshots[s.taskId], old.updatedAt == s.updatedAt, old.status == s.status,
      old.error == s.error, old.outcome == s.outcome, old.content == s.content, old.cwd == s.cwd,
      old.pendingApproval == s.pendingApproval, old.pendingQuestion == s.pendingQuestion,
      old.steps == s.steps, old.context == s.context, old.serviceLists == s.serviceLists,
      old.runtimePhase == s.runtimePhase, old.plan == s.plan
    {
      return
    }
    let changedCard =
      s.pendingApproval?["callId"] != snapshots[s.taskId]?.pendingApproval?["callId"]
      || s.pendingQuestion?["questionId"] != snapshots[s.taskId]?.pendingQuestion?["questionId"]
    if changedCard { cardFailures[s.taskId] = nil }
    if changedCard && (s.pendingApproval != nil || s.pendingQuestion != nil)
      && selected == chats[i].id
      && chats[i].draft.isEmpty,
      let field = messageEditor, !field.hasMarkedText(), field.window?.firstResponder === field
    {
      field.window?.makeFirstResponder(nil)
    }
    if turn.questionDraft?.questionID != s.pendingQuestion?["questionId"].text
      || s.status != "waiting"
    {
      turn.questionDraft = nil
    }
    snapshots[s.taskId] = s
    let wasActive = turn.active
    turn.status = s.status
    turn.model = s.model ?? turn.model
    turn.usage = s.context ?? turn.usage
    turn.outcome = s.outcome
    turn.phase = s.runtimePhase
    turn.steps = reconciledSteps(s, previous: turn.steps)
    turn.plan = s.plan
    if let lists = s.serviceLists, !lists.isEmpty {
      for list in lists { turn.upsertServiceList(list) }
    }
    turn.reconcileReply(s)
    if !turn.active {
      turn.finished = s.updatedAt
      running.remove(turn.id)
      if let session = livePanelSessions.removeValue(forKey: turn.id), session == s.sessionId,
        s.status == "success", s.error == nil, let action = PanelRequest.parse(s.content) {
        resolvePanel(action, for: chats[i], task: turn.id, session: session)
      }
    } else {
      running.insert(turn.id)
    }
    chats[i].turns[chats[i].turns.count - 1] = turn
    let row = chats[i]
    save(row.id)
    if wasActive && !turn.active {
      if ready, ["success", "failed"].contains(turn.status),
        NSApp?.isActive != true || selected != row.id || page != .chat,
        notified.insert(turn.id + "/finished").inserted
      {
        notify(row.title, workspace: row.id, kind: turn.status)
      }
      if selected != row.id || page != .chat { unread.insert(row.id) }
      if turn.status == "success" { advance(row.id) } else { autoQueue.remove(row.id) }
    }
    let steps = s.steps.map { step in
      var fields = step.object
      fields["kind"] = "tool"
      fields["sourceTool"] = step["tool"]
      fields["remotePath"] = step["path"]
      fields["title"] = step["summary"]
      return JSON.object(fields)
    }
    let record: Args = [
      "id": .string(s.taskId), "server": .string(s.server), "serverId": .string(row.serverId),
      "workspaceId": .string(row.id), "sessionId": .string(s.sessionId),
      "status": .string(s.status), "goal": .string(turn.prompt),
      "summary": .string(String(turn.answer.prefix(500))),
      "planJson": .string(JSON.array(steps).serialized), "cwd": .string(s.cwd), "createdAt": .now,
    ]
    let previous = checkpoints[s.taskId]
    checkpoints[s.taskId] = Task {
      await previous?.value
      do {
        try await runtime.call("extreme_task_save", ["task": .object(record)])
        if !turn.active {
          try await runtime.call("agent_task_changes_save", ["taskId": .string(s.taskId)])
          if !UserDefaults.standard.bool(forKey: "work.memoryOff"),
            !UserDefaults.standard.bool(forKey: "work.recoveryOff"),
            let observation = MemoryContext.learn(s, server: row.serverId, prompt: turn.prompt)
          {
            try await runtime.call("extreme_memory_save", ["memory": try .encode(observation)])
          }
        }
      } catch { self.error = error.localizedDescription }
    }
  }
  var canNotify: Bool {
    let env = ProcessInfo.processInfo.environment
    return Bundle.main.bundleURL.pathExtension == "app"
      && Bundle.main.bundleIdentifier == "com.npcxl.blswork"
      && env["XCTestConfigurationFilePath"] == nil && env["XCTestBundlePath"] == nil
      && NSClassFromString("XCTestCase") == nil
  }
  func notify(_ title: String, workspace: String, kind: String = "approval") {
    let prefs = UserDefaults.standard
    guard canNotify, !prefs.bool(forKey: "work.notifyOff"),
      !prefs.bool(forKey: "work.notifyOff." + kind)
    else { return }
    Task {
      let center = UNUserNotificationCenter.current()
      guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else {
        return
      }
      let content = UNMutableNotificationContent()
      content.title = kind == "approval" ? "操作需要审批" : kind == "success" ? "任务已完成" : "任务失败"
      content.body = title
      content.userInfo = ["workspace": workspace]
      if !prefs.bool(forKey: "work.mute") { content.sound = .default }
      try? await center.add(
        UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }
  }
  func automations() async {
    guard ready, !locked else { return }
    for job in jobs
    where job["status"] == "scheduled"
      && (Int64(job["dueAt"].text) ?? .max) <= Int64(Date.now.timeIntervalSince1970 * 1000)
    {
      guard
        let row = chats.first(where: {
          $0.id == job["spec"]["workspaceId"].text && $0.serverId == job["spec"]["serverId"].text
        })
      else { continue }
      let session = sessions[job["spec"]["serverId"].text] ?? ""
      do {
        try await runtime.call(
          "work_automation_run",
          [
            "id": job["id"], "revision": job["revision"], "sessionId": .string(session),
            "policy": automationPolicy(row),
          ])
      } catch { self.error = error.localizedDescription }
    }
  }
}
extension Int { fileprivate var nonzero: Int? { self == 0 ? nil : self } }
