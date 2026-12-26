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
  func window(_ store: Workspace, settings: UserDefaults = .standard) -> NSWindow {
    _ = NSApplication.shared
    let host = NSHostingView(rootView: WorkWindow(store: store).defaultAppStorage(settings))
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
  func seedQuestionDemo(_ store: Workspace) {
    let srv = Server(
      id: "srv-1", name: "prod-web-01", host: "127.0.0.1", username: "ops", port: 22,
      credential_id: nil)
    let turn = Turn(
      prompt: "检查服务器磁盘与归档日志", answer: "已扫描日志目录，准备整理过期日志。", status: "waiting")
    let row = ExtremeWorkspace(title: "日志清理", serverId: srv.id, turns: [turn])
    let question: JSON = .object([
      "questionId": "q-logs",
      "question": "日志保留多少天？",
      "multiple": false,
      "options": .array([
        .object(["id": "7", "label": "7 天", "description": "仅保留近一周日志"]),
        .object(["id": "14", "label": "14 天", "description": "保留两周排查记录"]),
        .object(["id": "30", "label": "30 天", "description": "保留整月归档日志"]),
      ]),
    ])
    store.servers = [srv]
    store.chats = [row]
    store.selected = row.id
    store.running = [turn.id]
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "waiting", content: turn.answer, cwd: "/var/log", server: srv.id,
      sessionId: "", updatedAt: 1, error: nil, steps: [], pendingApproval: nil,
      pendingQuestion: question, plan: nil, context: nil, serviceLists: nil, outcome: nil,
      model: nil, runtimePhase: nil)
  }
  func seedServiceDemo(_ store: Workspace) {
    let srv = Server(
      id: "srv-1", name: "prod-web-01", host: "127.0.0.1", username: "ops", port: 22,
      credential_id: nil)
    let names = [
      ("sample-1", "orbit-worker.service", "failed", "已停止"),
      ("sample-2", "nginx.service", "running", "运行中"),
      ("sample-3", "caddy.service", "running", "运行中"),
      ("sample-4", "redis.service", "running", "运行中"),
      ("sample-5", "postgres.service", "running", "运行中"),
      ("sample-6", "node-exporter.service", "running", "运行中"),
      ("sample-7", "promtail.service", "running", "运行中"),
      ("sample-8", "worker-api.service", "running", "运行中"),
      ("sample-9", "cron.service", "running", "运行中"),
    ]
    let items: [JSON] = names.map { id, name, status, statusText in
      .object([
        "serviceId": .string(id), "name": .string(name), "serverId": .string(srv.id),
        "serverName": .string(srv.name), "kind": "systemd", "status": .string(status),
        "statusText": .string(statusText), "managedLabel": "systemd · /etc/systemd/system",
        "actions": .array([
          .object([
            "action": "restart", "enabled": .bool(id == "sample-1"),
            "disabledReason": .string(id == "sample-1" ? "" : "只读保护"),
          ])
        ]),
      ])
    }
    let summary = "巡检摘要：\n\n" + (1...12).map { "- 第 \($0) 项服务单元配置与端口监听已核对完成。" }.joined(separator: "\n")
    let turn = Turn(
      prompt: "检查服务器当前运行的所有托管服务\n统计 systemd 单元、异常服务和监听端口\n并给出下一步处理建议",
      steps: [
        .object([
          "tool": "run_shell", "summary": "列出系统服务与监听端口",
          "command": "systemctl list-units --type=service", "state": "success", "elapsedMs": 420,
        ])
      ],
      answer: summary, status: "success", services: items,
      serviceGroups: [
        ServiceGroup(
          id: "svc-demo", title: "托管服务", server: srv.name, count: items.count, after: 1)
      ])
    let row = ExtremeWorkspace(title: "服务巡检", serverId: srv.id, turns: [turn])
    store.servers = [srv]
    store.chats = [row]
    store.selected = row.id
  }
  func testInlineQuestionLeavesNoExtraCardHeight() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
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
  func testServiceFilterKeepsControlsInPlace() async throws {
    let store = Workspace()
    store.sidebar = true
    store.ready = true
    seedServiceDemo(store)
    let turn = try XCTUnwrap(store.chat?.current)
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    let name = "TranscriptTests." + UUID().uuidString
    let settings = try XCTUnwrap(UserDefaults(suiteName: name))
    // A narrow column also wraps the reply above the service card.
    settings.set(681, forKey: "work.paneWidth")
    let w = window(store, settings: settings)
    defer {
      w.close()
      settings.removePersistentDomain(forName: name)
    }
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let doc = try XCTUnwrap(scroll.documentView)
    let card = try XCTUnwrap(doc.subviews.first { $0 is CardHostingView })
    func search(_ view: NSView) -> NSSearchField? {
      if let field = view as? NSSearchField { return field }
      for child in view.subviews {
        if let field = search(child) { return field }
      }
      return nil
    }
    let field = try XCTUnwrap(search(card))
    scroll.contentView.scroll(to: NSPoint(x: 0, y: card.frame.minY + 6))
    try await settle(w)
    let offset = scroll.offset
    let top = field.convert(field.bounds, to: nil).midY
    let relativeOffset = offset - card.frame.minY
    XCTAssertGreaterThan(offset, 100)

    func verifyPosition() async throws {
      // Check the SwiftUI layout before the queued TextKit update as well as after it.
      w.contentView?.layoutSubtreeIfNeeded()
      XCTAssertEqual(field.convert(field.bounds, to: nil).midY, top, accuracy: 1)
      try await settle(w)
      XCTAssertEqual(field.convert(field.bounds, to: nil).midY, top, accuracy: 1)
      XCTAssertEqual(scroll.offset - card.frame.minY, relativeOffset, accuracy: 1)
    }

    for split in [false, true] {
      if split {
        store.inspect(.plan)
        try await verifyPosition()
        XCTAssertLessThan(card.frame.width, 555)
      }
      let fullHeight = card.frame.height
      panel.filter = .running
      try await verifyPosition()
      panel.filter = .issue
      try await verifyPosition()
      XCTAssertEqual(panel.visible.map(\.serviceKey), ["sample-1"])
      XCTAssertLessThan(card.frame.height, fullHeight / 2)
      panel.filter = .all
      try await verifyPosition()
      XCTAssertEqual(card.frame.height, fullHeight, accuracy: 1)
    }
    panel.query = "orbit"
    try await verifyPosition()
    store.inspector = false
    try await verifyPosition()
    panel.query = "no-match"
    try await verifyPosition()
    XCTAssertTrue(panel.visible.isEmpty)
    panel.query = ""
    try await verifyPosition()
    panel.filter = .issue
    try await verifyPosition()
    scroll.contentView.scroll(to: .zero)
    try await settle(w)
    scroll.returnToLatest()
    try await settle(w)
    XCTAssertLessThan(scroll.maxOffset, offset)
    XCTAssertTrue(scroll.pinned)
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
  }
  func testServiceSearchExpansionDetailsAndScroll() async throws {
    let store = Workspace()
    store.ready = true
    seedServiceDemo(store)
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
    seedQuestionDemo(store)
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
    seedServiceDemo(store)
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

extension TranscriptTests {
  func testConnectionHeaderKeepsFirstMessageClear() async throws {
    let store = Workspace()
    let server = Server(
      id: "srv", name: "staging-web-01", host: "example.invalid", username: "ops", port: 22,
      credential_id: nil)
    let row = ExtremeWorkspace(
      title: "发布验证页", serverId: server.id,
      turns: [Turn(prompt: "检查当前版本", answer: "已检查。", status: "success")])
    store.servers = [server]
    store.chats = [row]
    store.selected = row.id
    store.ready = true
    store.sidebar = true
    let w = window(store)
    defer { w.close() }
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let header =
      try XCTUnwrap(w.contentView).bounds.height - scroll.convert(scroll.bounds, to: nil).maxY
    XCTAssertGreaterThanOrEqual(header, 40)
    XCTAssertLessThan(header, 50)
    store.sessions[server.id] = "local-test-session"
    try await settle(w)
    let connected =
      try XCTUnwrap(w.contentView).bounds.height - scroll.convert(scroll.bounds, to: nil).maxY
    XCTAssertEqual(connected, header, accuracy: 1)
    store.sessions[server.id] = nil
    w.setContentSize(NSSize(width: 920, height: 600))
    store.inspect(.services)
    try await settle(w)
    let compact =
      try XCTUnwrap(w.contentView).bounds.height - scroll.convert(scroll.bounds, to: nil).maxY
    XCTAssertGreaterThan(compact, header)
    XCTAssertLessThan(compact, 96)
  }

  func testScrollerTracksPaneEdgeAndKeepsCenteredContent() async throws {
    _ = NSApplication.shared
    let store = Workspace()
    store.sidebar = false
    store.ready = true
    seedServiceDemo(store)
    let name = "TranscriptTests." + UUID().uuidString
    let settings = try XCTUnwrap(UserDefaults(suiteName: name))
    settings.set(370, forKey: "work.paneWidth")
    let host = NSHostingView(rootView: WorkPanes(store: store).defaultAppStorage(settings))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1620, height: 720),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer {
      window.close()
      settings.removePersistentDomain(forName: name)
    }
    try await settle(window)
    let scroll = try XCTUnwrap(findScroll(host))
    let document = try XCTUnwrap(scroll.documentView as? TranscriptView)
    let container = try XCTUnwrap(document.textContainer)
    let scroller = try XCTUnwrap(scroll.verticalScroller)
    func verify(paneWidth: CGFloat, column: CGFloat) throws {
      let viewport = scroll.convert(scroll.bounds, to: host)
      let bar = scroller.convert(scroller.bounds, to: host)
      XCTAssertGreaterThan(scroll.maxOffset, 50)
      XCTAssertEqual(viewport.minX, 0, accuracy: 1)
      XCTAssertEqual(viewport.maxX, paneWidth, accuracy: 1)
      XCTAssertEqual(bar.maxX, paneWidth, accuracy: 1)
      XCTAssertGreaterThan(bar.width, 0)
      let card = try XCTUnwrap(document.subviews.first { $0 is CardHostingView })
      let rect = card.convert(card.bounds, to: host)
      XCTAssertEqual(rect.midX, paneWidth / 2, accuracy: 1)
      XCTAssertEqual(rect.width, column, accuracy: 1)
      XCTAssertEqual(container.size.width - 2 * container.lineFragmentPadding, column, accuracy: 1)
      XCTAssertEqual(
        document.textContainerOrigin.x + container.lineFragmentPadding, rect.minX, accuracy: 1)
      let editor = try XCTUnwrap(store.messageEditor)
      XCTAssertEqual(editor.convert(editor.bounds, to: host).midX, rect.midX, accuracy: 1)
    }
    try verify(paneWidth: 1620, column: 864)
    scroll.contentView.scroll(to: NSPoint(x: 0, y: 90))
    try await settle(window)
    let position = try XCTUnwrap(scroll.position)
    store.inspect(.plan)
    try await settle(window)
    try verify(paneWidth: 1250, column: 864)
    XCTAssertEqual(scroll.position?.turn, position.turn)
    XCTAssertEqual(try XCTUnwrap(scroll.position).offset, position.offset, accuracy: 2)
    window.setContentSize(NSSize(width: 1120, height: 720))
    try await settle(window)
    try verify(paneWidth: 750, column: 718)
    scroll.scrollerStyle = .legacy
    try await settle(window)
    try verify(paneWidth: 750, column: 718)
    store.toggleInspector()
    try await settle(window)
    try verify(paneWidth: 1120, column: 800)
    scroll.returnToLatest()
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
  }
}
