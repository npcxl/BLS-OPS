import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class TranscriptTests: XCTestCase {
  func testReadOnlyConclusionOpensOriginalOutputAndCollapses() async throws {
    let store = Workspace()
    store.ready = true
    seedServiceDemo(store)
    let reason = "结论来自只读命令的真实输出。"
    let turn = Turn(
      prompt: "查看容器", answer: "容器状态和端口映射已在服务卡片中展示。", status: "success",
      steps: [
        .object(["index": 3, "risk": "read", "tool": "run_shell", "state": "success",
          "command": "docker ps -a", "stdout": "\napi running\nworker running\n"]),
        .object(["index": 4, "risk": "read", "tool": "run_shell", "state": "success",
          "stale": true, "stdout": "stale data"]),
      ],
      outcome: .object(["level": "verified", "reason": .string(reason), "evidence": .array([])]))
    store.chats[0].turns = [turn]
    let w = window(store)
    defer { w.close() }
    w.orderFront(nil)
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let view = try XCTUnwrap(scroll.documentView as? TranscriptView)
    func click(_ title: String) async throws {
      let range = (view.string as NSString).range(of: title)
      guard range.location != NSNotFound else { return XCTFail("找不到 " + title) }
      let link = try XCTUnwrap(view.textStorage?.attribute(.link, at: range.location, effectiveRange: nil))
      view.clicked(onLink: link, at: range.location)
      try await settle(w)
    }
    let title = "结论已通过实测核验"
    XCTAssertFalse(view.string.contains(reason))
    try await click(title)
    XCTAssertTrue(view.string.contains(reason))
    XCTAssertTrue(view.string.contains("最近检查 · api running"))
    XCTAssertFalse(view.string.contains("worker running"))
    XCTAssertFalse(view.string.contains("stale data"))
    try save(w, "ReadOnlyEvidence")
    try await click("查看依据")
    XCTAssertTrue(store.inspector)
    XCTAssertEqual(store.selectedTab, .terminal)
    XCTAssertTrue(store.outputMode.contains(store.selected))
    XCTAssertEqual(store.outputTargets[store.selected], OutputTarget(turn: turn.id, step: turn.stepKey(0)))
    try save(w, "ReadOnlyOutput")
    let heading = (view.string as NSString).range(of: title)
    let arrow = NSMaxRange(heading)
    let storage = try XCTUnwrap(view.textStorage)
    XCTAssertEqual(storage.attribute(.workDisclosure, at: arrow, effectiveRange: nil) as? String, "chevron.down")
    let link = try XCTUnwrap(storage.attribute(.link, at: arrow, effectiveRange: nil))
    view.clicked(onLink: link, at: arrow)
    try await settle(w)
    XCTAssertFalse(view.string.contains(reason))
    XCTAssertFalse(view.string.contains("查看依据"))
  }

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
  func seedServiceDemo(_ store: Workspace, connected: Bool = false) {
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
        "sessionId": connected ? "s0" : "", "summary": "",
        "target": .object(["kind":"systemd", "unit": .string(name)]),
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
      answer: summary, status: "success",
      steps: [
        .object([
          "tool": "run_shell", "summary": "列出系统服务与监听端口",
          "command": "systemctl list-units --type=service", "state": "success", "elapsedMs": 420,
        ])
      ],
      services: items,
      serviceGroups: [
        ServiceGroup(
          id: "svc-demo", title: "托管服务", server: srv.name, count: items.count, after: 1)
      ])
    let row = ExtremeWorkspace(title: "服务巡检", serverId: srv.id, turns: [turn])
    if connected { store.sessions[srv.id] = "s0" }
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
    // A short conversation fills the clip view. Measure TextKit's laid-out
    // content, excluding unused viewport space below it.
    let text = try XCTUnwrap(document as? TranscriptView)
    let manager = try XCTUnwrap(text.layoutManager)
    let used = manager.usedRect(for: try XCTUnwrap(text.textContainer))
    XCTAssertLessThan(used.maxY + text.textContainerOrigin.y - card.frame.maxY, 85)
    XCTAssertLessThanOrEqual(card.frame.maxY, scroll.documentVisibleRect.maxY + 2)
  }
  func testServiceFilterKeepsControlsInPlace() async throws {
    let store = Workspace()
    store.sidebar = true
    store.ready = true
    seedServiceDemo(store)
    // This scenario needs a stable, connected header and enough content before
    // the card to let the shorter filter reach the actual document end.
    store.sessions["srv-1"] = "local-test-session"
    let intro = Turn(prompt: "准备巡检", answer: store.chats[0].turns[0].answer, status: "success")
    store.chats[0].turns[0].answer = "托管服务核验完成。"
    store.chats[0].turns.insert(intro, at: 0)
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
    seedServiceDemo(store, connected: true)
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
    try save(w, "NativeFiltered")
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
    for _ in 0..<30 where scroll.gap > 1 { try await Task.sleep(for: .milliseconds(20)) }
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

extension TranscriptTests {
  func seedDockerCard(_ store: Workspace) throws -> ServicePanel {
    store.ready = true
    store.sidebar = true
    seedServiceDemo(store)
    let owner = store.selected
    store.sessions["srv-1"] = "test-session"
    let services = (1...9).map { n -> JSON in
      let name = n == 1 ? "power-v2" : n == 2 ? "bls-test-web" : "web-worker-\(n)"
      return .object([
        "serviceId": .string("container-\(n)"), "name": .string(name), "serverId": "srv-1",
        "serverName": "prod-web-01", "sessionId": "test-session", "workspaceId": .string(owner),
        "kind": "compose", "status": n == 9 ? "stopped" : "running",
        "statusText": n == 9 ? "已停止" : n == 2 ? "Up 4 days (healthy)" : "Up 4 days",
        "summary": .string("镜像：" + name + ":1.0"),
        "configPaths": .array([.string("/opt/" + name + "/docker-compose.yml")]),
        "ports": .array([.string("172.18.0.1:80\(n)9→80/tcp")]),
        "evidence": .array(["docker ps -a", "docker inspect"]),
        "target": .object(["kind": "compose", "containerId": .string("container-\(n)")]),
        "actions": .array(["detail", "restart", "stop", "view_config", "view_logs"].map {
          .object(["action": .string($0), "enabled": true])
        }),
      ])
    }
    var turn = Turn(prompt: "查看所有 docker 服务", status: "success", steps: [
      .object(["tool": "run_shell", "command": "docker ps -a", "state": "success", "elapsedMs": 830])
    ])
    turn.answer = "已列出 9 个容器，其中 8 个运行中。"
    turn.services = services
    turn.serviceGroups = [
      ServiceGroup(id: "docker-list", title: "全部 Docker 容器", server: "prod-web-01", count: 9, after: 1)
    ]
    store.chats[0].turns = [turn]
    return store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
  }

  func testServiceConfigOnlyOpensForMatchingSessionAndPath() throws {
    let store = Workspace()
    let panel = try seedDockerCard(store)
    let sample = try XCTUnwrap(panel.list.items.first)
    let path = "/opt/power-v2/docker-compose.yml"
    panel.openFile("/opt/other/docker-compose.yml", original: sample, store: store)
    XCTAssertNil(store.serviceConfig)
    store.sessions["srv-1"] = "new-session"
    panel.openFile(path, original: sample, store: store)
    XCTAssertNil(store.serviceConfig)
    store.sessions["srv-1"] = "test-session"
    panel.openFile(path, original: sample, store: store)
    XCTAssertEqual(store.serviceConfig?.path, path)
    XCTAssertEqual(store.serviceConfig?.owner, store.toolScope)
    XCTAssertEqual(store.serviceConfig?.session, store.session)
    XCTAssertEqual(store.selectedTab, .files)
  }

  func testDockerCardAndInspectorRoundTrip() async throws {
    let store = Workspace()
    let panel = try seedDockerCard(store)
    let sample = try XCTUnwrap(panel.list.items.first)
    XCTAssertEqual(sample.serviceKindLabel, "Compose")
    XCTAssertTrue(sample.serviceEvidence.isEmpty)
    XCTAssertEqual(ServiceFacts(sample).sources.count, 2)
    let suite = "DockerCard." + UUID().uuidString
    let settings = try XCTUnwrap(UserDefaults(suiteName: suite))
    settings.set(370, forKey: "work.paneWidth")
    let w = window(store, settings: settings)
    defer { w.close(); settings.removePersistentDomain(forName: suite) }
    w.setContentSize(.init(width: 1310, height: 680))
    w.orderFront(nil)
    try await settle(w)
    let host = try XCTUnwrap(w.contentView)
    let scroll = try XCTUnwrap(findScroll(host))
    let card = try XCTUnwrap(scroll.documentView?.subviews.first { $0 is CardHostingView })
    func fields(_ view: NSView) -> [NSSearchField] {
      if let f = view as? NSSearchField, f.placeholderString == "搜索服务名或摘要" { return [f] }
      return view.subviews.flatMap(fields)
    }
    let search = try XCTUnwrap(fields(card).first)
    func click(_ point: NSPoint) async throws {
      let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: point,
        modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime + 0.01,
        windowNumber: w.windowNumber, context: nil, eventNumber: 2, clickCount: 1, pressure: 0))
      let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: point,
        modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
      NSApp.postEvent(up, atStart: true)
      w.sendEvent(down)
      if let event = NSApp.nextEvent(matching: .leftMouseUp, until: .now, inMode: .default, dequeue: true) {
        w.sendEvent(event)
      }
      try await settle(w)
    }
    scroll.contentView.scroll(to: .init(x: 0, y: max(0, card.frame.minY - 140)))
    try await settle(w)
    try save(w, "DockerCard")
    func clickTitle(trailing: Bool = false) async throws {
      let rect = card.convert(card.bounds, to: nil)
      try await click(NSPoint(x: trailing ? rect.maxX - 35 : rect.minX + 74, y: rect.maxY - 18))
    }
    try await clickTitle(trailing: true)
    XCTAssertTrue(store.inspector)
    XCTAssertEqual(store.selectedTab, .services)
    XCTAssertTrue(store.servicePanel === panel)
    XCTAssertNil(panel.selectedID)
    XCTAssertEqual(fields(host).count, 2)
    XCTAssertEqual(InspectorBar(store: store).label(for: store.activePane).name, "服务列表")
    try save(w, "DockerList")
    let field = try XCTUnwrap(fields(host).first(where: { $0 !== search }))
    let list = try XCTUnwrap(field.enclosingScrollView)
    XCTAssertGreaterThan(try XCTUnwrap(list.documentView).frame.height, list.contentSize.height)
    let filterAnchor = field.convert(field.bounds, to: nil)
    try await click(.init(x: filterAnchor.minX + 244, y: filterAnchor.minY - 20))
    XCTAssertEqual(panel.inspectorFilters.filter, .issue)
    try await click(.init(x: filterAnchor.minX + 144, y: filterAnchor.minY - 20))
    XCTAssertEqual(panel.inspectorFilters.filter, .running)
    XCTAssertEqual(panel.filter, .all)
    let scrollRange = try XCTUnwrap(list.documentView).frame.height - list.contentSize.height
    XCTAssertGreaterThan(scrollRange, 70)
    list.contentView.scroll(to: NSPoint(x: 0, y: 70))
    try await settle(w)
    let y = list.contentView.bounds.minY
    XCTAssertGreaterThan(y, 0)
    let frame = list.convert(list.bounds, to: nil)
    func back() async throws {
      try await click(.init(x: frame.minX + 40, y: frame.maxY + 16))
      XCTAssertNil(panel.selectedID)
    }
    // Actual mouse events on the second inspector row and the native back button.
    let rightSearch = field.convert(field.bounds, to: nil)
    try await click(.init(x: rightSearch.minX + 28, y: rightSearch.minY - 164))
    XCTAssertEqual(panel.selectedID, "container-2")
    try await back()
    XCTAssertEqual(panel.inspectorFilters.filter, .running)
    XCTAssertEqual(list.contentView.bounds.minY, y, accuracy: 1)
    // A click in chat reopens this card's own filter, even with the inspector open.
    let rect = search.convert(search.bounds, to: nil)
    try await click(.init(x: rect.minX + 24, y: rect.minY - 23))
    XCTAssertEqual(panel.selectedID, sample.serviceKey)
    // The fixture has no external endpoint, so the read failure belongs only in detail.
    XCTAssertTrue(panel.results[sample.serviceKey]?.readingDetail == true)
    XCTAssertEqual(InspectorBar(store: store).label(for: store.activePane).name, "服务详情")
    try save(w, "DockerDetails")
    try await back()
    XCTAssertEqual(panel.inspectorFilters.filter, .all)
    panel.query = "web"
    panel.filter = .running
    try await settle(w)
    try await clickTitle()
    XCTAssertEqual(panel.inspectorFilters, panel.cardFilters)
    XCTAssertEqual(fields(host).first(where: { $0 !== search })?.stringValue, "web")
    w.appearance = NSAppearance(named: .darkAqua)
    try await settle(w)
    try save(w, "DockerFilterDark")
    store.servicePanel = nil
    try await settle(w)
    try await clickTitle()
    XCTAssertTrue(store.servicePanel === panel)
    XCTAssertEqual(fields(host).count, 2)
    store.sessions["srv-1"] = nil
    try await settle(w)
    try await clickTitle()
    XCTAssertEqual(store.selectedTab, .services)
    XCTAssertEqual(fields(host).count, 2)
    XCTAssertNil(store.session)
    store.sessions["srv-1"] = "test-session"
    panel.cardFilters = ServiceFilters()
    try await settle(w)
    let source = search.convert(search.bounds, to: nil)
    try await click(.init(x: source.minX + 67, y: source.minY - 65))
    XCTAssertEqual(store.selectedTab, .files)
    XCTAssertNil(store.serviceConfig, "Do not replay the file request after SFTP fails")
    XCTAssertNil(panel.selectedID)
  }
}

extension TranscriptTests {
  func testReturnToLatestButtonOwnsCursorAboveText() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
    let line = String(repeating: "正文应当可以选择复制", count: 7)
    store.chats[0].turns = [Turn(prompt: "返回最新", answer: String(repeating: line + "\n", count: 90), status: "success")]
    let w = window(store)
    defer { w.close() }
    w.orderFront(nil)
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let view = try XCTUnwrap(scroll.documentView as? TranscriptView)
    let nav = try XCTUnwrap(scroll.navigation)
    for running in [false, true] {
      store.chats[0].turns[0].status = running ? "running" : "success"
      try await settle(w)
      scroll.contentView.scroll(to: NSPoint(x: 0, y: 132))
      try await settle(w)
      XCTAssertTrue(nav.away)
      let button = try XCTUnwrap(nav.latestButton)
      let area = view.convert(button.bounds, from: button)
      XCTAssertTrue(view.visibleRect.contains(area))
      XCTAssertEqual(area.width > 55, running)
      var hand = false
      var textPoint: NSPoint?
      view.forEachCursorRect { rect, cursor in
        if cursor == .iBeam {
          XCTAssertFalse(rect.intersects(area))
          if rect.maxX <= area.minX && rect.maxY > area.minY && rect.minY < area.maxY {
            textPoint = NSPoint(x: rect.midX, y: rect.midY)
          }
        } else if rect.contains(NSPoint(x: area.midX, y: area.midY)) {
          hand = cursor == .pointingHand
        }
      }
      XCTAssertTrue(hand)
      let neighbor = try XCTUnwrap(textPoint)
      let center = NSPoint(x: area.midX, y: area.midY)
      func event(_ type: NSEvent.EventType, _ point: NSPoint) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(
          with: type, location: view.convert(point, to: nil), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
          context: nil, eventNumber: 1, clickCount: type == .mouseMoved ? 0 : 1,
          pressure: type == .leftMouseDown ? 1 : 0))
      }
      for point in [center, neighbor, center] { w.sendEvent(try event(.mouseMoved, point)) }
      NSApp.postEvent(try event(.leftMouseUp, center), atStart: true)
      w.sendEvent(try event(.leftMouseDown, center))
      if let up = NSApp.nextEvent(matching: .leftMouseUp, until: .now, inMode: .default, dequeue: true) {
        w.sendEvent(up)
      }
      try await Task.sleep(for: .milliseconds(650))
      XCTAssertEqual(scroll.gap, 0, accuracy: 1)
      XCTAssertTrue(scroll.pinned)
      XCTAssertFalse(nav.away)
      XCTAssertNil(nav.latestButton)
    }
  }
}
