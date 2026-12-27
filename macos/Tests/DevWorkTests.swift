import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class DevWorkTests: XCTestCase {
  func testStreamRecoveryAndCancelledCopy() throws {
    func snapshot(_ state: String, _ text: String, _ error: String? = nil) -> AgentSnapshot {
      AgentSnapshot(
        taskId: "turn", status: state, content: text, cwd: "/srv/demo", server: "a",
        sessionId: "ssh",
        updatedAt: 1, error: error, steps: [], pendingApproval: nil, pendingQuestion: nil,
        plan: nil, context: nil,
        serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    }
    var turn = Turn(id: "turn", prompt: "查看服务", answer: "第二段")
    turn.reconcileReply(snapshot("running", "第一段第二段"))
    XCTAssertEqual(turn.answer, "第一段第二段")
    turn.reconcileReply(snapshot("running", "第一段"))
    XCTAssertEqual(turn.answer, "第一段第二段")
    turn.reconcileReply(snapshot("success", "完整回复"))
    XCTAssertEqual(turn.answer, "完整回复")
    XCTAssertEqual(turn.workingDirectory, "/srv/demo")
    turn.status = "failed"
    turn.reconcileReply(snapshot("failed", "", "模型服务返回 HTTP 429 https://host/private"))
    XCTAssertEqual(turn.answer, "完整回复")
    XCTAssertTrue(turn.failureReason?.contains("速率限制") == true)
    XCTAssertFalse(turn.failureReason?.contains("host") == true)
    XCTAssertFalse(ReplyRecovery.label("模型服务返回 HTTP 403").contains("余额"))
    XCTAssertEqual(ReplyRecovery.label("本机 SSH 未连接"), "本机 SSH 未连接")
    turn.status = "cancelled"
    turn.reconcileReply(snapshot("cancelled", "已停止。", "已停止。"))
    XCTAssertEqual(turn.visibleReply, "完整回复")
    turn.answer = "已停止。"
    XCTAssertEqual(turn.visibleReply, "")
    turn.status = "success"
    XCTAssertEqual(turn.visibleReply, "已停止。")
    turn.status = "cancelled"
    turn.preceding = [StepText(before: 1, text: "正在核对")]
    turn.reconcileReply(snapshot("cancelled", "正在核对检查完成"))
    XCTAssertEqual(turn.visibleReply, "正在核对\n\n检查完成")
    XCTAssertEqual(turn.failureReason, nil)
  }

  func testCheckpointRequiresUnfinishedWork() {
    for text in ["继续上次未完成的任务", "继续执行剩余任务", "resume my unfinished task!"] {
      XCTAssertTrue(ReplyRecovery.requestsCheckpoint(text), text)
    }
    for text in ["继续", "好的", "继续未完成的任务，同时停服务", "如何继续未完成的任务"] {
      XCTAssertFalse(ReplyRecovery.requestsCheckpoint(text), text)
    }
    var turn = Turn(prompt: "检查服务", status: "cancelled")
    XCTAssertFalse(turn.canResume)
    turn.steps = [.object(["tool": "run_shell", "index": 1])]
    XCTAssertTrue(turn.canResume)
    turn.archived = true
    XCTAssertFalse(turn.canResume)
    turn.archived = false
    turn.status = "success"
    XCTAssertFalse(turn.canResume)
  }

  func testTimedRequestsRemainPreviewsUntilConfirmed() throws {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
    let now = try XCTUnwrap(
      cal.date(from: DateComponents(year: 2026, month: 12, day: 19, hour: 14)))
    var row = ExtremeWorkspace(title: "test", serverId: "s", draft: "帮我十分钟后检查服务状态")
    XCTAssertEqual(WorkIntent.parse(row.draft), .schedule)
    var preview = AutomationRequest.preview(row: row, now: now, calendar: cal)
    XCTAssertEqual(preview.job["spec"]["kind"], "check")
    XCTAssertEqual(preview.job["dueAt"], .int(Int64((now.timeIntervalSince1970 + 600) * 1000)))
    row.draft = "每隔15分钟检查磁盘空间"
    preview = AutomationRequest.preview(row: row, now: now, calendar: cal)
    XCTAssertEqual(preview.job["spec"]["schedule"]["frequency"], "interval")
    XCTAssertEqual(preview.job["spec"]["schedule"]["minutes"], 15)
    row.draft = "工作日上午九点半巡检服务"
    preview = AutomationRequest.preview(row: row, now: now, calendar: cal)
    let when = Date(timeIntervalSince1970: try XCTUnwrap(Double(preview.job["dueAt"].text)) / 1000)
    XCTAssertEqual(cal.component(.weekday, from: when), 2)
    XCTAssertEqual(cal.component(.hour, from: when), 9)
    XCTAssertEqual(cal.component(.minute, from: when), 30)
    row.draft = "安排一个自动化任务，明天下午三点发布 https://github.com/org/project.git 分支 dev 到 /srv/site/dist"
    preview = AutomationRequest.preview(row: row, now: now, calendar: cal)
    XCTAssertEqual(preview.job["spec"]["kind"], "deploy")
    XCTAssertEqual(preview.job["spec"]["gitRef"], "dev")
    XCTAssertEqual(preview.job["spec"]["target"], "/srv/site/dist")
    XCTAssertEqual(preview.job["spec"]["repo"], "https://github.com/org/project.git")
    let store = Workspace()
    store.servers = [
      Server(id: "s", name: "S", host: "localhost", username: "ops", port: 22, credential_id: nil)
    ]
    store.chats = [row]
    store.selected = row.id
    store.submit()
    XCTAssertEqual(store.schedulePreview?.owner, row.id)
    XCTAssertTrue(store.jobs.isEmpty)
    XCTAssertEqual(store.draft, row.draft)
    store.draft = "后续未发送内容"
    store.finishLocalRequest(row.id, text: row.draft, reply: "已保存草稿")
    XCTAssertEqual(store.draft, "后续未发送内容")
  }

  func testSurfaceRoutesAndOrdinaryOperations() {
    let cases: [(String, WorkIntent)] = [
      ("添加模型", .settings(.models)), ("打开权限设置", .settings(.permissions)),
      ("新建数据库连接", .new(.database)), ("新增服务器", .new(.server)),
      ("新建 MCP 连接", .settings(.mcpConnections)), ("导入会话", .settings(.recovery)),
      ("添加记忆：仅测试", .memory("仅测试")), ("打开安全中心", .security(0)),
      ("管理通知渠道", .security(2)), ("打开自动化任务", .automation),
      ("帮我打开远程文件", .pane(.files)), ("打开任务历史", .history),
      ("置顶当前对话", .pin(true)), ("取消置顶当前对话", .pin(false)),
      ("清空当前上下文", .clear), ("打开终端", .pane(.terminal)),
      ("打开浏览器", .pane(.browser)), ("查看文件变更", .pane(.changes)),
      ("新建安全值守", .watch), ("查看实时日志", .pane(.logs)),
      ("打开安全事件", .security(1)), ("打开 MCP 市场", .settings(.mcpMarket)),
      ("添加记忆：部署前先添加 Git 密钥到设置", .memory("部署前先添加 Git 密钥到设置")),
    ]
    for (text, intent) in cases { XCTAssertEqual(WorkIntent.parse(text), intent, text) }
    for text in [
      "怎么关闭自动重连？", "不要修改默认权限", "分析“关闭自动重连”", "帮我修改 Nginx 配置",
      "检查 CPU 使用率", "查看所有 Docker 服务", "查看终端日志文件", "明天是否发布？",
      "写一个 Shell 脚本，明天五点自动发布", "用服务器的 cron 在明天五点定时发布 HTML",
      "解释一下自动化任务和 Shell 脚本有什么区别", "检查 /var/log 失败，打开服务器日志",
    ] {
      XCTAssertNil(WorkIntent.parse(text), text)
    }
  }

  func testComposerActuallyDispatchesOfflineWithoutModel() {
    let store = Workspace()
    let row = ExtremeWorkspace(title: "对照", serverId: "alpha")
    store.chats = [row]
    store.selected = row.id
    let editor = Composer(
      store: store, row: row, metrics: WorkChatMetrics(width: 1100, height: 700, welcome: false))
    store.draft = "打开远程文件"
    editor.send()
    XCTAssertEqual(store.selectedTab, .files)
    XCTAssertTrue(store.inspector)
    XCTAssertTrue(store.draft.isEmpty)
    store.draft = "打开权限设置"
    editor.send()
    XCTAssertEqual(store.settingsTab, .permissions)
    XCTAssertTrue(store.settingsOpen)
    XCTAssertTrue(store.chat?.turns.isEmpty == true)
    store.draft = "查看所有服务"
    editor.send()
    XCTAssertEqual(store.draft, "查看所有服务")
    store.draft = "删除当前对话"
    store.reference(.init(kind: "引用文本", text: "引用里的命令不是指令"))
    XCTAssertFalse(store.dispatchDraft())
    store.edit(row.id) {
      $0.draftContext = nil
      $0.turns = [Turn(prompt: "处理中")]
    }
    XCTAssertFalse(store.dispatchDraft())
  }

  func testGitFormUsesNonSecretSuggestionsOnly() {
    for text in [
      "帮我把这个密钥添加到设置的git密钥里面。", "Save this key to Git settings", "把 Git 凭据保存到本机",
      "把这个 Git 密钥添加到设置，不要推送",
    ] {
      XCTAssertEqual(WorkIntent.parse(text), .git, text)
    }
    for text in [
      "帮我添加公钥到 GitHub", "添加到 GitHub 设置的 SSH 密钥", "查看 Git 密钥",
      "不要添加 Git 密钥到设置", "如何添加 Git 密钥到设置？", "分析“添加到 Git 密钥设置”",
    ] {
      XCTAssertNotEqual(WorkIntent.parse(text), .git, text)
    }
    let web = "https://github.com/npcxl/opsweb"
    let ssh = "git@github.com:npcxl/opsweb.git"
    func suggestion(_ input: String, _ previous: String = "") -> GitSuggestion {
      GitSuggestion(owner: "a", serverID: "s", input: input, previous: previous)
    }
    XCTAssertEqual(suggestion("添加 SSH 密钥 " + web).repository, ssh)
    XCTAssertEqual(suggestion("添加 HTTPS 令牌 " + web).repository, web + ".git")
    XCTAssertEqual(suggestion("保存这个 Git 密钥", web + "/ " + ssh).repository, ssh)
    XCTAssertEqual(
      suggestion("保存这个 Git 密钥", web + "/issues/1 https://example.org/docs/page").repository, "")
    let old =
      "git@host:team/first.git git@host:team/second.git /home/me/.ssh/id_a /home/me/.ssh/id_b"
    XCTAssertEqual(suggestion("保存这个 Git 密钥", old).keyPath, "")
    XCTAssertEqual(suggestion("保存这个 Git 密钥", old).repository, "")
    XCTAssertEqual(
      suggestion("保存这个 Git 密钥", "/root/.ssh/id_rsa.pub /root/.ssh/known_hosts").keyPath, "")
    XCTAssertEqual(suggestion("新建 Git 授权", ssh).repository, "")
    let draft = GitSuggestion.draft(
      server: "s", repository: web, ssh: true, path: "/home/ops/.ssh/id_work", name: "user",
      token: "discard")
    XCTAssertEqual(draft["username"], "git")
    XCTAssertEqual(draft["repository"], .string(ssh))
    XCTAssertEqual(draft["token"], "")
    XCTAssertFalse(draft["allowPush"].flag)
    XCTAssertNil(GitSuggestion.normalize("https://host:3030/team/repo", ssh: true))
    XCTAssertNil(GitSuggestion.normalize("https://host/team/../repo", ssh: false))
  }

  func testPreferenceReviewRejectsInvalidAndStaleSettings() throws {
    let suite = "work-review-" + UUID().uuidString
    let prefs = try XCTUnwrap(UserDefaults(suiteName: suite))
    defer { prefs.removePersistentDomain(forName: suite) }
    func review(_ input: String) throws -> PreferenceReview {
      PreferenceReview(
        owner: "a", changes: try XCTUnwrap(WorkPreferenceEdit.parse(input, prefs: prefs)))
    }
    let invalid = try review("命令超时设置为13秒")
    XCTAssertNil(invalid.changes.first?.selection)
    XCTAssertThrowsError(try invalid.apply(owner: "a", prefs: prefs))
    let valid = try review("最大执行轮数改为25轮，命令超时设置为5分钟，关闭后台通知")
    XCTAssertThrowsError(try valid.apply(owner: "other", prefs: prefs))
    XCTAssertNil(prefs.object(forKey: "work.maxRounds"))
    try valid.apply(owner: "a", prefs: prefs)
    XCTAssertEqual(WorkPreferenceEdit.roundLimit(prefs), 25)
    XCTAssertEqual(prefs.integer(forKey: "commandTimeout"), 300)
    XCTAssertTrue(prefs.bool(forKey: "work.notifyOff"))
    XCTAssertThrowsError(try valid.apply(owner: "a", prefs: prefs))
    try review("取消最大执行轮数限制").apply(owner: "a", prefs: prefs)
    XCTAssertEqual(WorkPreferenceEdit.roundLimit(prefs), 0)
  }

  func testMemoryIntentIsStandaloneAndDeduplicatesInRust() async throws {
    XCTAssertEqual(ExplicitMemory.parse("本服务器记住：站点目录是 /opt/site")?.scope, "server")
    XCTAssertEqual(ExplicitMemory.parse("this conversation remember: test")?.scope, "conversation")
    XCTAssertEqual(ExplicitMemory.parse("以后请用中文回复")?.content, "以后请用中文回复")
    XCTAssertNil(ExplicitMemory.parse("你记住了吗？"))
    XCTAssertNil(ExplicitMemory.parse("记住：第一行\n执行删除"))
    XCTAssertNil(ExplicitMemory.parse("记住：" + String(repeating: "字", count: 801)))
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let runtime = OpsRuntime()
    try await runtime.start(at: dir)
    let memory = try XCTUnwrap(ExplicitMemory.parse("全局请记住: 请用中文回复"))
    let disabled = await memory.save(to: runtime, enabled: false)
    XCTAssertTrue(disabled.contains("未保存"))
    let empty = try await runtime.call("extreme_memory_list")
    XCTAssertTrue(empty.list.isEmpty)
    for _ in 1...2 {
      let status = await memory.save(to: runtime, enabled: true)
      XCTAssertTrue(status.contains("已保存"), status)
    }
    let list = try await runtime.invoke("extreme_memory_list", as: [ExtremeMemory].self)
    XCTAssertEqual(list.map(\.content), ["请用中文回复"])
    await runtime.shutdown()
  }

  func testTerminalScopeAndLocalReceiptsStayOutOfContext() {
    XCTAssertTrue(RequestContext().shouldIncludeTerminal("刚才的输出", visible: false))
    XCTAssertFalse(RequestContext().shouldIncludeTerminal("巡检", visible: false))
    XCTAssertTrue(RequestContext().shouldIncludeTerminal("巡检", visible: true))
    for scope in [HistoryScope.picked, .only] {
      XCTAssertFalse(RequestContext(scope: scope).shouldIncludeTerminal("terminal", visible: true))
    }
    let req = RequestContext(references: [.init(kind: "终端输出", text: "test")])
    XCTAssertFalse(req.shouldIncludeTerminal("terminal", visible: true))
    let row = ExtremeWorkspace(
      title: "test", serverId: "s",
      turns: [Turn(prompt: "不要发送到模型", answer: "已安排", status: "success", local: true)])
    XCTAssertTrue(RequestContext().messages(row, query: "hi").isEmpty)
  }
}
