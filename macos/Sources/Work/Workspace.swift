import LocalAuthentication
import SwiftUI
import UserNotifications

enum Destination: String, CaseIterable, Identifiable {
  case chat = "首页"
  case memory = "记忆"
  case permissions = "权限与备份"
  case mcp = "MCP"
  case security = "安全中心"
  case automation = "自动化任务"
  var id: Self { self }
  var symbol: String {
    switch self {
    case .chat: "house"
    case .memory: "brain"
    case .permissions: "lock.shield"
    case .mcp: "puzzlepiece.extension"
    case .security: "shield.lefthalf.filled"
    case .automation: "clock.arrow.circlepath"
    }
  }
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
  var sessions = [String: String]()
  var security: JSON = .null
  var jobs = [JSON]()
  var sidebar = true
  var inspector = false
  var search = false
  var creating = false
  var error: String?
  var permission = "ask"
  var locked = false
  var ready = false
  var failedToStart = false
  var mcp = [McpServer]()
  var enabledTools = Set(UserDefaults.standard.stringArray(forKey: "enabledTools") ?? []) {
    didSet { UserDefaults.standard.set(Array(enabledTools), forKey: "enabledTools") }
  }
  var running = Set<String>()
  var loading = Set<String>()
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
  var draft: String {
    get { chat?.draft ?? "" }
    set { edit(selected) { $0.draft = newValue } }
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
    poll?.cancel()
    eventTask?.cancel()
    for save in pendingSaves.values { await save.value }
    for checkpoint in checkpoints.values { await checkpoint.value }
    await runtime.shutdown()
    ready = false
  }
  func open(at dir: URL) async {
    do {
      try await runtime.start(at: dir)
      let stream = runtime.bus.stream()
      eventTask = Task { [weak self] in for await event in stream { self?.receive(event) } }
      try await refresh()
      let list = try await runtime.call("extreme_native_workspace_list").list
      chats = try list.filter { $0["id"].text.hasPrefix("native-") }.map {
        try $0.decode(ExtremeWorkspace.self)
      }
      selected = chats.first?.id ?? ""
      ready = true
      for row in chats where row.current?.active == true {
        if let id = row.current?.id { await sync(id, recovering: true) }
      }
      poll = Task { [weak self] in
        var tick = 0
        while !Task.isCancelled {
          try? await Task.sleep(for: .seconds(2))
          guard let self else { return }
          for id in self.running { await self.sync(id) }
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
    try await counts()
    mcp = try await runtime.invoke("mcp_server_list", as: [McpServer].self)
  }
  func counts() async throws {
    security = try await runtime.call("security_snapshot")
    jobs = try await runtime.call("work_automation_list").list
  }
  func newChat(_ server: Server) {
    let row = ExtremeWorkspace(title: "新聊天", serverId: server.id)
    chats.insert(row, at: 0)
    choose(row.id)
    save(row.id)
    creating = false
  }
  func choose(_ id: String) {
    selected = id
    page = .chat
    search = false
    if let task = chat?.current?.id { Task { await sync(task) } }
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
  func remove(_ rows: [ExtremeWorkspace]) {
    guard let window = NSApp.keyWindow else { return }
    let alert = NSAlert()
    alert.messageText = rows.count == 1 ? "删除「\(rows[0].title)」？" : "清空已结束的对话？"
    alert.informativeText = "将删除本地对话和任务历史。此操作无法撤销。"
    alert.alertStyle = .warning
    alert.addButton(withTitle: "删除").hasDestructiveAction = true
    alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
    perform {
      guard await alert.beginSheetModal(for: window) == .alertFirstButtonReturn else { return }
      for row in rows {
        guard let current = self.chats.first(where: { $0.id == row.id }),
          current.current?.active != true, !self.loading.contains(row.id)
        else { continue }
        let save = self.pendingSaves.removeValue(forKey: row.id)
        save?.cancel()
        await save?.value
        for turn in current.turns {
          await self.checkpoints.removeValue(forKey: turn.id)?.value
          self.snapshots.removeValue(forKey: turn.id)
          try await self.runtime.call("extreme_task_delete", ["id": .string(turn.id)])
        }
        try await self.runtime.call("extreme_native_workspace", ["id": .string(row.id)])
        self.chats.removeAll { $0.id == row.id }
      }
      if self.chat == nil { self.selected = self.chats.first?.id ?? "" }
    }
  }
  func connect(_ server: Server) async throws -> String {
    if let id = sessions[server.id],
      try await runtime.call("ssh_status", ["sessionId": .string(id)]).flag
    {
      return id
    }
    let id = UUID().uuidString
    for _ in 0..<3 {
      let status = try await runtime.call(
        "ssh_connect_monitor", ["sessionId": .string(id), "serverId": .string(server.id)])
      if status["status"] == "connected" {
        sessions[server.id] = id
        return id
      }
      guard let window = NSApp.keyWindow,
        ["host_key_unknown", "host_key_changed"].contains(status["status"].text)
      else { break }
      let alert = NSAlert()
      alert.alertStyle = .warning
      alert.messageText = status["status"] == "host_key_changed" ? "主机密钥已更改" : "首次连接此主机"
      alert.informativeText =
        "请通过可信渠道核对 \(status["challenge_host"].text):\(status["challenge_port"].text) 的指纹。\n\n\(status["fingerprint"].text)"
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
    throw WorkError("无法确认主机身份")
  }
  func submit(resume: Bool = false, override: String? = nil) {
    guard let row = chat, let server, !loading.contains(row.id) else { return }
    let input = (override ?? row.draft).trimmingCharacters(in: .whitespacesAndNewlines)
    guard resume || !input.isEmpty else { return }
    if let current = row.current, current.active {
      guard !resume else { return }
      perform {
        let accepted = try await self.runtime.call(
          "ai_agent_steer", ["taskId": .string(current.id), "text": .string(input)])
        guard accepted.flag else { throw WorkError("当前步骤无法追加要求，请先处理审批或提问") }
        self.edit(row.id) { $0.draft = "" }
      }
      return
    }
    guard !provider.isEmpty else {
      error = "请先在设置中添加并启用模型。"
      return
    }
    let turn: Turn
    if resume {
      guard let current = row.current, !current.steps.isEmpty else { return }
      turn = current
    } else {
      turn = Turn(prompt: input)
    }
    loading.insert(row.id)
    let prefs = UserDefaults.standard
    var request: Args = [
      "taskId": .string(turn.id), "serverId": .string(server.id), "server": .string(server.name),
      "workspaceId": .string(row.id), "providerId": .string(provider), "model": .string(model),
      "permissionMode": .string(permission), "allowSudo": .bool(permission == "full"),
      "autoApproveWrites": .bool(permission == "full"), "protectedPaths": protectedPaths,
      "backupBeforeWrite": .bool(!prefs.bool(forKey: "skipWriteBackup")),
      "backupBeforeDelete": .bool(!prefs.bool(forKey: "skipDeleteBackup")),
      "backupRetentionDays": .int(Int64(prefs.integer(forKey: "retention").nonzero ?? 30)),
      "enabledMcpTools": .array(enabledTools.map(JSON.string)), "cwd": ".", "locale": "zh-CN",
    ]
    perform {
      defer {
        self.loading.remove(row.id)
        self.launching.remove(turn.id)
      }
      let session = try await self.connect(server)
      request["sessionId"] = .string(session)
      if !resume {
        let context = try await MemoryContext.load(
          self.runtime, server: server.id, workspace: row.id, prompt: input)
        var messages = row.turns.suffix(20).flatMap {
          [
            JSON.object(["role": "user", "content": .string($0.prompt)]),
            .object(["role": "assistant", "content": .string($0.answer)]),
          ]
        }
        messages.append(
          .object([
            "role": "user", "content": .string(input),
            "context": .string(context),
          ]))
        request["messages"] = .array(messages)
        self.edit(row.id) { chat in
          if chat.turns.isEmpty && chat.title == "新聊天" { chat.title = String(input.prefix(32)) }
          chat.turns.append(turn)
          chat.draft = ""
        }
      } else {
        await self.checkpoints[turn.id]?.value
        request["plan"] = turn.plan
      }
      self.launching.insert(turn.id)
      self.snapshots.removeValue(forKey: turn.id)
      self.running.insert(turn.id)
      do {
        let first = try await self.runtime.invoke(
          resume ? "ai_agent_resume" : "ai_agent_run", ["request": .object(request)],
          as: AgentSnapshot.self)
        self.apply(first)
        self.launching.remove(turn.id)
        await self.sync(turn.id)
      } catch {
        self.running.remove(turn.id)
        if !resume {
          self.edit(row.id) {
            $0.turns.removeAll { $0.id == turn.id }
            $0.draft = input
          }
        }
        throw error
      }
    }
  }
  func decide(_ method: String, _ args: Args = [:]) {
    guard let task = chat?.current?.id else { return }
    perform {
      let accepted = try await self.runtime.call(
        "ai_agent_" + method, args.merging(["taskId": .string(task)]) { _, b in b })
      await self.sync(task)
      if !accepted.flag { throw WorkError("此请求已失效，请检查最新状态") }
    }
  }
  func receive(_ event: OpsEvent) {
    switch event {
    case .agent(let a):
      guard running.contains(a.taskId),
        let i = chats.firstIndex(where: { $0.current?.id == a.taskId })
      else { return }
      if a.kind == "text_delta", let text = a.content {
        chats[i].turns[chats[i].turns.count - 1].answer += text
        return
      }
      if a.kind == "approval_required", notified.insert(a.taskId + (a.callId ?? "")).inserted,
        !NSApp.isActive || chats[i].id != selected
      {
        notify(chats[i].title)
      }
      if a.kind != "tool_output" { Task { await sync(a.taskId) } }
    case .named(let topic, let data):
      if topic == "security-changed" || topic == "work-automation-changed" {
        perform { try await self.counts() }
      }
      if topic == "pty-error" { error = data["message"].text }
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
    if let old = snapshots[s.taskId], old.updatedAt == s.updatedAt, old.status == s.status,
      old.pendingApproval == s.pendingApproval, old.pendingQuestion == s.pendingQuestion
    {
      return
    }
    snapshots[s.taskId] = s
    turn.status = s.status
    turn.steps = s.steps
    turn.plan = s.plan
    turn.services = s.serviceLists?.flatMap { $0["items"].list } ?? []
    if !turn.active {
      running.remove(turn.id)
      turn.answer = s.error ?? (s.content.isEmpty ? turn.answer : s.content)
    } else {
      running.insert(turn.id)
    }
    chats[i].turns[chats[i].turns.count - 1] = turn
    let row = chats[i]
    save(row.id)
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
          if let observation = MemoryContext.learn(s, server: row.serverId, prompt: turn.prompt) {
            try await runtime.call("extreme_memory_save", ["memory": try .encode(observation)])
          }
        }
      } catch { self.error = error.localizedDescription }
    }
  }
  func notify(_ title: String) {
    guard Bundle.main.bundleIdentifier != nil else { return }
    Task {
      let center = UNUserNotificationCenter.current()
      guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else {
        return
      }
      let content = UNMutableNotificationContent()
      content.title = "操作需要审批"
      content.body = title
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
      let session = sessions[job["spec"]["serverId"].text] ?? ""
      do {
        try await runtime.call(
          "work_automation_run",
          [
            "id": job["id"], "revision": job["revision"], "sessionId": .string(session),
            "policy": policy,
          ])
      } catch { self.error = error.localizedDescription }
    }
  }
}
extension Int { fileprivate var nonzero: Int? { self == 0 ? nil : self } }
