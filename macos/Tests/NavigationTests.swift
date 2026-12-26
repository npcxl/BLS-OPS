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
    window.contentView = view
    view.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(160))
    return window
  }
  func testQuestionAndApprovalShortcuts() async throws {
    let store = Workspace()
    let window = try await host(store)
    defer { window.close() }
    window.makeFirstResponder(nil)
    try await press("2", code: 19, in: window)
    try await press("\r", code: 36, in: window, modifiers: .command)
    guard let approval = store.snapshot?.pendingApproval else { return XCTFail("No approval") }
    XCTAssertTrue(approval["command"].text.contains("rotate 30"))
    try await press("1", code: 18, in: window)
    try await press("\r", code: 36, in: window, modifiers: .command)
    XCTAssertEqual(store.chat?.current?.status, "success")
    XCTAssertTrue(store.chat?.current?.answer.contains("未执行") == true)
  }

  func testHidingSidebarReclaimsWidthAndReturnPreservesConversation() async throws {
    let store = Workspace()
    let window = try await host(store)
    defer { window.close() }
    let current = store.selected
    let question = try XCTUnwrap(store.snapshot?.pendingQuestion)
    let visible = try XCTUnwrap(store.messageEditor?.bounds.width)
    store.sidebar = false
    try await Task.sleep(for: .milliseconds(160))
    window.contentView?.layoutSubtreeIfNeeded()
    XCTAssertGreaterThan(try XCTUnwrap(store.messageEditor?.bounds.width) - visible, 268)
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
