import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class NavigationTests: XCTestCase {
  private func host(_ store: Workspace) async throws -> NSWindow {
    _ = NSApplication.shared
    store.ready = true
    store.startDemo()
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
  func testQuestionAndApprovalShortcuts() async throws {
    let store = Workspace()
    store.sidebar = true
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
    try await press("\r", code: 36, in: window, modifiers: .command)
    guard let approval = store.snapshot?.pendingApproval else { return XCTFail("No approval") }
    XCTAssertTrue(approval["command"].text.contains("rotate 30"))
    window.contentView?.addSubview(search)
    XCTAssertTrue(window.makeFirstResponder(search))
    XCTAssertFalse(window.performKeyEquivalent(with: event))
    search.removeFromSuperview()
    try focusDecision(in: window)
    try await press("1", code: 18, in: window)
    XCTAssertEqual(store.snapshot?.pendingApproval, approval)
    try await press("\r", code: 36, in: window, modifiers: .command)
    XCTAssertEqual(store.chat?.current?.status, "success")
    XCTAssertTrue(store.chat?.current?.answer.contains("未执行") == true)
  }

  func testHidingSidebarReclaimsWidthAndReturnPreservesConversation() async throws {
    let store = Workspace()
    store.sidebar = true
    let window = try await host(store)
    defer { window.close() }
    let current = store.selected
    let question = try XCTUnwrap(store.snapshot?.pendingQuestion)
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
    store.startDemo()
    try await exerciseWindow(store, "NativeQuestion", choice: 1)
    let approval = try XCTUnwrap(store.snapshot?.pendingApproval)
    try await exerciseWindow(store, "NativeApproval")
    store.inspect(.plan)
    store.inspect(.changes)
    store.choose(store.selected)
    XCTAssertEqual(store.selectedTab, .changes)
    XCTAssertEqual(store.inspectorTabs[store.selected], [.plan, .changes])
    XCTAssertEqual(store.snapshot?.pendingApproval, approval)
    try await exerciseWindow(store, "NativeDiff", choice: 2)
    let limit = ContinuousClock.now.advanced(by: .seconds(6))
    while store.chat?.current?.active == true && ContinuousClock.now < limit {
      try await Task.sleep(for: .milliseconds(80))
    }
    store.inspector = false
    try await exerciseWindow(store, "NativeDone")
    XCTAssertEqual(store.chat?.current?.status, "success")
    XCTAssertNil(store.snapshot?.pendingApproval)
    store.exitDemo()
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
