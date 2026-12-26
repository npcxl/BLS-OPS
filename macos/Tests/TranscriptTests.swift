import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class TranscriptTests: XCTestCase {
  func findScroll(_ view: NSView) -> TranscriptScrollView? {
    if let scroll = view as? TranscriptScrollView { return scroll }
    for child in view.subviews {
      if let match = findScroll(child) { return match }
    }
    return nil
  }
  func window(_ store: Workspace) -> NSWindow {
    _ = NSApplication.shared
    let host = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1310, height: 820), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.appearance = NSAppearance(named: .aqua)
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    return window
  }
  func settle(_ window: NSWindow) async throws {
    try await Task.sleep(for: .milliseconds(245))
    window.contentView?.layoutSubtreeIfNeeded()
  }
  func save(_ window: NSWindow, _ name: String) throws {
    guard let dir = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"],
      let host = window.contentView
    else { return }
    let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: rep)
    try XCTUnwrap(rep.representation(using: .png, properties: [:])).write(
      to: URL(fileURLWithPath: dir).appending(path: name + ".png"))
  }
  func testInlineQuestionLeavesNoExtraCardHeight() async throws {
    let store = Workspace()
    store.ready = true
    store.startDemo()
    let w = window(store)
    defer { w.close() }
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let document = try XCTUnwrap(scroll.documentView)
    let card = try XCTUnwrap(document.subviews.first(where: { $0 is NSHostingView<AnyView> }))
    XCTAssertGreaterThan(card.bounds.height, 130)
    XCTAssertLessThan(document.frame.maxY - card.frame.maxY, 85)
    XCTAssertLessThanOrEqual(card.frame.maxY, scroll.documentVisibleRect.maxY + 2)
  }
  func testServiceSearchExpansionDetailsAndScroll() async throws {
    let store = Workspace()
    store.ready = true
    store.startServiceDemo()
    let turn = try XCTUnwrap(store.chat?.current)
    let list = try XCTUnwrap(turn.serviceCards.first)
    let panel = store.panel(for: list, turn: turn)
    let w = window(store)
    defer { w.close() }
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    XCTAssertTrue(scroll.pinned)
    XCTAssertEqual(scroll.gap, 0, accuracy: 2)
    XCTAssertGreaterThan(scroll.maxOffset, 90)
    try save(w, "NativeServices")
    scroll.contentView.scroll(to: .zero)
    try await settle(w)
    XCTAssertTrue(scroll.navigation?.away == true)
    XCTAssertFalse(scroll.pinned)
    try save(w, "NativeScroll")
    let before = scroll.maxOffset
    panel.expanded = true
    try await settle(w)
    XCTAssertGreaterThan(scroll.maxOffset, before + 60)
    XCTAssertEqual(scroll.offset, 0, accuracy: 2)
    panel.query = "orbit"
    try await settle(w)
    XCTAssertEqual(panel.visible.map { $0["name"].text }, ["orbit-worker.service"])
    XCTAssertLessThan(scroll.maxOffset, before)
    panel.filter = .running
    XCTAssertTrue(panel.visible.isEmpty)
    panel.query = ""
    panel.filter = .issue
    XCTAssertEqual(panel.visible.count, 1)
    store.inspectServices(panel, selected: panel.visible.first?.serviceKey)
    try await settle(w)
    try save(w, "NativeServiceDetail")
    XCTAssertEqual(store.servicePanel?.selectedID, "sample-1")
    XCTAssertEqual(store.selectedTab, .services)
    XCTAssertFalse(panel.enabled("restart", list.items[1], store))
    panel.selectedID = nil
    panel.filter = .all
    w.appearance = NSAppearance(named: .darkAqua)
    try await settle(w)
    scroll.returnToLatest()
    try await settle(w)
    XCTAssertEqual(scroll.gap, 0, accuracy: 2)
    try save(w, "NativeServiceDark")
  }
  func testPreservePositionWhenStreamingResizingAndSwitching() async throws {
    let store = Workspace()
    store.ready = true
    store.startDemo()
    store.chats[0].turns = (0..<45).map { n in
      Turn(
        prompt: "第 \(n) 轮", answer: "这是第 \(n) 轮的结果。\n\n- 第一个步骤\n- 第二个步骤",
        status: n == 44 ? "running" : "success")
    }
    store.chats.append(ExtremeWorkspace(title: "第二条对话", serverId: "other"))
    let id = store.selected
    let w = window(store)
    defer { w.close() }
    try await settle(w)
    var scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
    scroll.contentView.scroll(to: NSPoint(x: 0, y: 132))
    try await settle(w)
    let old = scroll.offset
    XCTAssertFalse(scroll.pinned)
    store.chats[0].turns[44].answer += String(repeating: "最新回复\n", count: 12)
    try await settle(w)
    XCTAssertEqual(scroll.offset, old, accuracy: 2)
    try save(w, "NativeFollowing")
    w.setContentSize(NSSize(width: 1120, height: 700))
    try await settle(w)
    XCTAssertFalse(scroll.pinned)
    let anchor = try XCTUnwrap(scroll.position)
    store.choose(store.chats[1].id)
    try await settle(w)
    store.choose(id)
    try await settle(w)
    scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    XCTAssertFalse(scroll.pinned)
    XCTAssertEqual(scroll.position?.turn, anchor.turn)
    scroll.navigation?.latest()
    try await settle(w)
    XCTAssertTrue(scroll.pinned)
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
    store.chats[0].turns[44].answer += "\n继续跟随\n最后一行。"
    try await settle(w)
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
    store.turnFocus = store.chats[0].turns[0].id
    try await settle(w)
    XCTAssertLessThan(scroll.offset, 30)
    scroll.returnToLatest()
    try await settle(w)
    XCTAssertFalse(try XCTUnwrap(scroll.navigation).away)
  }

  func testComposerHeightAndServiceTablePreservation() {
    XCTAssertEqual(MessageInput.height("", at: 500, welcome: false), 44)
    XCTAssertEqual(MessageInput.height("", at: 500, welcome: true), 22)
    XCTAssertGreaterThan(MessageInput.height("第一行\n第二行\n第三行", at: 500, welcome: false), 50)
    XCTAssertEqual(
      MessageInput.height(String(repeating: "长输入\n", count: 20), at: 500, welcome: false), 176)
    let row: JSON = .object(["name": "orbit", "status": "running", "statusText": "运行中"])
    var reply = Turn(
      prompt: "服务状态", answer: "结果\n| 服务 | 状态 |\n|---|---|\n| orbit | 运行中 |", services: [row])
    XCTAssertEqual(reply.displayAnswer, "结果")
    reply.answer = reply.answer.replacingOccurrences(of: "运行中", with: "已停止")
    XCTAssertEqual(reply.displayAnswer, reply.answer)
    reply.answer = "| 服务 | CPU |\n| --- | --- |\n| orbit | 10% |"
    XCTAssertEqual(reply.displayAnswer, reply.answer)
  }
  func testServiceEventSnapshotAndHistory() {
    let store = Workspace()
    store.startServiceDemo()
    let id = store.chat!.current!.id
    store.running = [id]
    let list: JSON = .object([
      "taskId": .string(id), "listId": "another", "title": "自定义进程",
      "items": .array([
        .object(["serviceId": "worker", "name": "odd-agent", "status": "failed"])
      ]),
    ])
    let event = AgentEvent(
      taskId: id, kind: "service_list", content: nil, message: nil, callId: nil, context: nil,
      serviceList: list)
    store.receive(.agent(event))
    store.receive(.agent(event))
    XCTAssertEqual(store.chat?.current?.serviceCards.count, 2)
    XCTAssertEqual(store.chat?.current?.services.count, 10)
    let reply = ReplyText(size: 14).render("普通段落\n\n- 子项\n- 第二项")
    let style = reply.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
    XCTAssertEqual(style?.minimumLineHeight, 28)
    XCTAssertTrue(reply.string.contains("•"))
  }
}
