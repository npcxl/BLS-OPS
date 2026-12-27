import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class NavigationTests: XCTestCase {
  // A choice saves its draft before the next approval appears. Exercise the
  // real save path so a closed-runtime alert cannot take over the window.
  private func startPersistence(_ store: Workspace) async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    addTeardownBlock {
      await store.shutdown()
      try? FileManager.default.removeItem(at: dir)
    }
    try await store.runtime.start(at: dir)
  }
  private func host(_ store: Workspace) async throws -> NSWindow {
    _ = NSApplication.shared
    store.ready = true
    let view = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1120, height: 750),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    view.frame = window.contentView!.bounds
    view.autoresizingMask = [.width, .height]
    window.contentView?.addSubview(view)
    view.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(160))
    return window
  }
  private func seed(_ store: Workspace) -> (turn: Turn, question: JSON, approval: JSON) {
    let question: JSON = .object([
      "questionId": "q-rotate",
      "question": "日志保留多少天？",
      "multiple": false,
      "options": .array([
        .object(["id": "7", "label": "7 天", "description": "仅保留近 7 天归档"]),
        .object(["id": "30", "label": "30 天", "description": "保留一个月归档"]),
      ]),
    ])
    let approval: JSON = .object([
      "callId": "call-rotate",
      "tool": "run_shell",
      "summary": "执行日志轮转并保留 30 天",
      "command": "logrotate -f /etc/logrotate.conf && rotate 30",
      "risk": "write",
      "impact": "将轮转 /var/log/nginx 下的历史日志",
    ])
    let turn = Turn(prompt: "检查服务日志", answer: "请先确认日志轮转策略。", status: "waiting")
    let row = ExtremeWorkspace(title: "检查服务日志", serverId: "srv-1", turns: [turn])
    store.chats = [row]
    store.selected = row.id
    store.running = [turn.id]
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "waiting", content: turn.answer, cwd: "/var/log", server: "srv-1",
      sessionId: "", updatedAt: 1, error: nil, steps: [], pendingApproval: nil,
      pendingQuestion: question, plan: nil, context: nil, serviceLists: nil, outcome: nil,
      model: nil, runtimePhase: nil)
    return (turn, question, approval)
  }
  func testQuestionAndApprovalShortcuts() async throws {
    let store = Workspace()
    try await startPersistence(store)
    store.sidebar = true
    let seeded = seed(store)
    let window = try await host(store)
    defer { window.close() }
    let search = NSSearchField(frame: NSRect(x: 0, y: 0, width: 120, height: 22))
    window.contentView?.addSubview(search)
    XCTAssertTrue(window.makeFirstResponder(search))
    let event = try XCTUnwrap(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "2",
        charactersIgnoringModifiers: "2", isARepeat: false, keyCode: 19))
    XCTAssertFalse(window.performKeyEquivalent(with: event))
    search.removeFromSuperview()
    try focusDecision(in: window)
    try await press("2", code: 19, in: window)
    XCTAssertEqual(store.chat?.current?.questionDraft?.selected, ["30"])
    store.snapshots[seeded.turn.id] = AgentSnapshot(
      taskId: seeded.turn.id, status: "waiting", content: seeded.turn.answer, cwd: "/var/log",
      server: "srv-1", sessionId: "", updatedAt: 2, error: nil, steps: [],
      pendingApproval: seeded.approval, pendingQuestion: nil, plan: nil, context: nil,
      serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    window.contentView?.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(160))
    window.contentView?.addSubview(search)
    XCTAssertTrue(window.makeFirstResponder(search))
    XCTAssertFalse(window.performKeyEquivalent(with: event))
    search.removeFromSuperview()
    try focusDecision(in: window)
    try await press("1", code: 18, in: window)
    XCTAssertEqual(store.snapshot?.pendingApproval, seeded.approval)
  }

  func testHidingSidebarReclaimsWidthAndReturnPreservesConversation() async throws {
    let store = Workspace()
    store.sidebar = true
    let seeded = seed(store)
    let window = try await host(store)
    defer { window.close() }
    let current = store.selected
    let question = seeded.question
    let editor = try XCTUnwrap(store.messageEditor)
    let visible = editor.convert(editor.bounds, to: nil).midX
    defer { store.sidebar = true }
    store.sidebar = false
    try await Task.sleep(for: .milliseconds(160))
    window.contentView?.layoutSubtreeIfNeeded()
    let wider = try XCTUnwrap(store.messageEditor)
    XCTAssertEqual(
      visible - wider.convert(wider.bounds, to: nil).midX, WorkLayout.sidebar / 2.0, accuracy: 3)
    XCTAssertLessThanOrEqual(wider.bounds.width, 800)
    store.page = .permissions
    try await Task.sleep(for: .milliseconds(120))
    try await press("[", code: 33, in: window, modifiers: .command)
    XCTAssertEqual(store.page, .chat)
    XCTAssertEqual(store.selected, current)
    XCTAssertEqual(store.snapshot?.pendingQuestion, question)
  }
}

@MainActor func press(
  _ key: String, code: UInt16, in window: NSWindow,
  modifiers: NSEvent.ModifierFlags = []
) async throws {
  let event = try XCTUnwrap(
    NSEvent.keyEvent(
      with: .keyDown, location: .zero,
      modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
      windowNumber: window.windowNumber, context: nil, characters: key,
      charactersIgnoringModifiers: key,
      isARepeat: false, keyCode: code))
  guard window.performKeyEquivalent(with: event) else {
    throw WorkError("Unclaimed shortcut with key code \(code)")
  }
  try await Task.sleep(for: .milliseconds(130))
}

extension NavigationTests {
  func testUnfamiliarServiceSearchAndLiveIdentity() {
    var row: Args = [
      "name": "Birch", "kind": "unknown", "managedLabel": "进程 · 待确认", "serverName": "开发机",
      "serverId": "a", "sessionId": "s", "workspaceId": "w", "serviceId": "birch",
      "statusText": "检测到进程",
      "target": .object(["kind": "unknown"]),
      "evidence": .array(["进程启动参数", "ss -tlnp", "ss -tlnp"]),
      "ports": .array(["21801/tcp"]),
      "configPaths": .array(["../invalid", "/opt/birch/conf", "/a/../b"]),
      "actions": .array([
        .object(["action": "restart", "enabled": false, "disabledReason": "管理方式待确认"])
      ]),
    ]
    let facts = ServiceFacts(.object(row))
    XCTAssertEqual(facts.sources, ["进程启动参数", "ss -tlnp"])
    XCTAssertEqual(facts.paths, ["/opt/birch/conf"])
    XCTAssertEqual(facts.reasons, ["管理方式待确认"])
    XCTAssertTrue(facts.targets.isEmpty)
    for term in ["birch", "21801", "ss -tl", "/opt/birch", "待确认"] {
      XCTAssertTrue(facts.matches(term))
    }
    XCTAssertFalse(facts.matches("unrelated"))
    XCTAssertTrue(facts.bound(to: "s", server: "a", workspace: "w"))
    XCTAssertFalse(facts.bound(to: "s2", server: "a", workspace: "w"))
    XCTAssertFalse(facts.bound(to: "s", server: "b", workspace: "w"))
    XCTAssertFalse(facts.bound(to: "s", server: "a", workspace: "w2"))
    row["fromHistory"] = true
    XCTAssertFalse(ServiceFacts(.object(row)).bound(to: "s", server: "a", workspace: "w"))
  }
}

extension NavigationTests {
  func testNativeTaskAndInspectorNavigation() async throws {
    let store = Workspace()
    try await startPersistence(store)
    store.ready = true
    try await exerciseWindow(store, "NativeHome")
    store.creating = true
    store.servers = [
      Server(
        id: "local", name: "staging-web-01", host: "staging.example.test", username: "deploy",
        port: 22, credential_id: nil)
    ]
    try await exerciseWindow(store, "NativeNew")
    store.creating = false
    store.servers = []
    let seeded = seed(store)
    try await exerciseWindow(store, "NativeQuestion", choice: 1)
    store.snapshots[seeded.turn.id] = AgentSnapshot(
      taskId: seeded.turn.id, status: "waiting", content: seeded.turn.answer, cwd: "/var/log",
      server: "srv-1", sessionId: "", updatedAt: 2, error: nil, steps: [],
      pendingApproval: seeded.approval, pendingQuestion: nil, plan: nil, context: nil,
      serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    let approval = try XCTUnwrap(store.snapshot?.pendingApproval)
    try await exerciseWindow(store, "NativeApproval")
    store.inspect(.plan)
    store.inspect(.changes)
    store.choose(store.selected)
    XCTAssertEqual(store.selectedTab, .changes)
    XCTAssertEqual(store.inspectorTabs[store.selected], [.plan, .changes])
    XCTAssertEqual(store.snapshot?.pendingApproval, approval)
    try await exerciseWindow(store, "NativeDiff", choice: 2)
    store.edit(store.selected) { row in
      row.turns[0].status = "success"
      row.turns[0].answer = "已取消执行"
    }
    store.running = []
    store.snapshots[seeded.turn.id] = nil
    store.inspector = false
    try await exerciseWindow(store, "NativeDone")
    XCTAssertEqual(store.chat?.current?.status, "success")
    XCTAssertNil(store.snapshot?.pendingApproval)
    store.chats = []
    store.selected = ""
    XCTAssertTrue(store.chats.isEmpty)
  }
}

extension NavigationTests {
  func testReportExcludesPayloadAndHandlesFilters() {
    let turn = Turn(
      prompt: "检查服务",
      steps: [
        .object(["category": "internal", "state": "success", "elapsedMs": 7]),
        .object([
          "tool": "run_shell", "state": "success", "elapsedMs": 88, "command": "private argument",
          "stdout": "sample output",
        ]),
        .object(["tool": "mcp__test", "state": "failed", "elapsedMs": 12]),
      ])
    let report = CallSummary(turns: [turn], target: "", filter: "", mcp: false)
    XCTAssertEqual(report.entries.count, 2)
    XCTAssertEqual(report.rate, "50.0%")
    XCTAssertEqual(report.mean, "50 ms")
    XCTAssertFalse(report.markdown.contains("private argument"))
    XCTAssertFalse(report.markdown.contains("sample output"))
    XCTAssertEqual(
      CallSummary(turns: [turn], target: turn.id, filter: "test", mcp: true).entries.count, 1)
    XCTAssertTrue(
      CallSummary(turns: [turn], target: "unknown", filter: "", mcp: false).entries.isEmpty)
  }

  func testBranchPreservesOriginalAndDoesNotInheritQueueOrGrants() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let first = Turn(prompt: "status", answer: "ok", status: "success")
    var original = ExtremeWorkspace(
      title: "task", serverId: "source", turns: [first, Turn(prompt: "running")])
    original.outbox = [QueuedMessage(text: "later", policyKey: "source")]
    store.chats = [original]
    store.selected = original.id
    store.dbGrants[original.id] = ["delete"]
    store.branch(at: first)
    let copy = try XCTUnwrap(store.chat)
    XCTAssertNotEqual(copy.id, original.id)
    XCTAssertEqual(copy.turns.count, 1)
    XCTAssertEqual(copy.current?.archived, true)
    XCTAssertNotEqual(copy.current?.id, first.id)
    XCTAssertTrue(copy.queue.isEmpty)
    XCTAssertNil(store.dbGrants[copy.id])
    XCTAssertEqual(store.chats.last?.queue.count, 1)
    await store.shutdown()
  }
}

@MainActor func focusDecision(in window: NSWindow) throws {
  func card(_ view: NSView?) -> CardHostingView? {
    if let host = view as? CardHostingView, host.decision { return host }
    for child in view?.subviews ?? [] { if let hit = card(child) { return hit } }
    return nil
  }
  let host = try XCTUnwrap(card(window.contentView))
  XCTAssertTrue(window.makeFirstResponder(host))
}

extension TranscriptTests {
  func testHeaderTruncatesLongTitles() async throws {
    _ = NSApplication.shared
    let store = Workspace()
    store.sidebar = true
    store.servers = [
      Server(id: "srv", name: "ali", host: "127.0.0.1", username: "ops", port: 22, credential_id: nil)
    ]
    let prompt = "调用名称中包含 work_qa_ping 的 MCP 工具一次，参数为空对象。"
      + "只报告这一次实际返回的文本；工具不可用就说不可用，不使用终端替代。"
    let row = ExtremeWorkspace(title: prompt, serverId: "srv", turns: [Turn(prompt: prompt)])
    store.chats = [row]
    store.selected = row.id
    store.sessions[row.serverId] = "session"
    func check(_ title: String, width: CGFloat, name: String) async throws -> CGFloat {
      var item = row
      item.title = title
      let header = ConversationHeader(store: store, row: item)
      let host = NSHostingView(
        rootView: header.frame(width: width).background(Color(nsColor: .textBackgroundColor)))
      let window = NSWindow(
        contentRect: NSRect(origin: .zero, size: host.fittingSize),
        styleMask: [.titled], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = host
      defer { window.close() }
      try await settle(window)
      try save(window, name)
      return host.fittingSize.height
    }
    let short = try await check("检查服务", width: 980, name: "HeaderShort")
    let wide = try await check(prompt, width: 980, name: "HeaderWide")
    let narrow = try await check(prompt, width: 390, name: "HeaderNarrow")
    store.inspector = true
    store.servers = [
      Server(id: "srv", name: "production-service-cluster-01", host: "127.0.0.1",
        username: "ops", port: 22, credential_id: nil)
    ]
    let compact = try await check(prompt, width: 320, name: "HeaderCompact")
    store.sessions.removeAll()
    let offline = try await check(prompt, width: 620, name: "HeaderOffline")
    XCTAssertEqual(wide, short)
    XCTAssertEqual(narrow, short)
    XCTAssertEqual(compact, short)
    XCTAssertEqual(offline, short)
    XCTAssertEqual(store.chat?.title, prompt)
  }
}
