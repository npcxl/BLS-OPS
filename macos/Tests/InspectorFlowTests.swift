import Network
import SwiftUI
import WebKit
import XCTest

@testable import BLSWork

@MainActor final class InspectorFlowTests: XCTestCase {
  private func workspace() -> Workspace {
    _ = NSApplication.shared
    let store = Workspace()
    store.servers = [
      Server(
        id: "a", name: "Development", host: "127.0.0.1", username: "ops", port: 22,
        credential_id: nil)
    ]
    store.chats = [ExtremeWorkspace(title: "Service check", serverId: "a")]
    store.choose(store.chats[0].id)
    store.sessions["a"] = "session"
    return store
  }

  func testTerminalIgnoresTransientLayoutAndBoundsPTYSize() {
    let store = workspace()
    defer { store.releaseTools() }
    let terminal = store.shell(store.selected, session: "session")
    let coordinator = terminal.coordinator
    func resize(_ cols: Int, _ rows: Int, expecting width: UInt32, _ height: UInt32) {
      coordinator.sizeChanged(source: terminal.view, newCols: cols, newRows: rows)
      XCTAssertEqual(coordinator.size.cols, width)
      XCTAssertEqual(coordinator.size.rows, height)
    }
    resize(-2, 0, expecting: 80, 24)
    resize(132, 48, expecting: 132, 48)
    resize(-2, 32, expecting: 132, 48)
    resize(0, 0, expecting: 132, 48)
    resize(96, -1, expecting: 132, 48)
    resize(1, 1, expecting: 20, 5)
    resize(Int.max, Int.max, expecting: 300, 200)
    resize(96, 32, expecting: 96, 32)
  }

  func testTerminalFailureCanRetryWithoutDisconnectingServer() async throws {
    let store = workspace()
    defer { store.releaseTools() }
    // The runtime has not started. Only this terminal should see its open error.
    let first = store.shell(store.selected, session: "session")
    await first.coordinator.task?.value
    XCTAssertFalse(first.coordinator.open)
    XCTAssertNotNil(first.coordinator.failure)
    XCTAssertNil(store.error)
    XCTAssertEqual(store.session, "session")
    let retry = store.shell(store.selected, session: "session")
    XCTAssertNotEqual(first.coordinator.id, retry.coordinator.id)
    XCTAssertTrue(retry === store.shell(store.selected, session: "session"))
    XCTAssertNil(retry.coordinator.failure)
  }

  func testLogBufferBoundariesAndPausedSelection() {
    let input = Data("日志一\r\nx\nERROR 日志二\nlast".utf8)
    var buffer = WorkLogBuffer()
    for byte in input { buffer.append(Data([byte])) }
    XCTAssertEqual(buffer.lines, ["日志一", "x", "ERROR 日志二"])
    XCTAssertEqual(buffer.visible(" eRrOr "), "ERROR 日志二")
    buffer.append(Data(), finish: true)
    XCTAssertEqual(buffer.lines.last, "last")
    buffer.append(Data(String(repeating: "line\n", count: 5001).utf8))
    XCTAssertEqual(buffer.dropped, 5)
    XCTAssertEqual(buffer.lines.count, 5000)
    XCTAssertEqual(buffer.visible("").split(separator: "\n").count, 2000)
    let log = LogSession(workspace(), "session")
    log.receive(Data("first\n".utf8))
    log.togglePause()
    log.receive(Data("second\nthird\n".utf8))
    XCTAssertEqual(log.text, "first")
    XCTAssertEqual(log.unseen, 2)
    log.togglePause()
    XCTAssertEqual(log.unseen, 0)
    XCTAssertEqual(log.text, "first\nsecond\nthird")
    let view = NSTextView()
    view.string = log.text
    view.setSelectedRange(NSRange(location: 6, length: 6))
    log.document = view
    XCTAssertEqual(log.copyValue, "second")
    log.clear()
    XCTAssertEqual(log.text, "")
  }

  func testLogIsolationAndSourceDiscovery() throws {
    let store = workspace()
    let sources = LogChoice.extra(
      "##files\n/var/log/app.log\n/var/log/app.log\n##k8s\napp-1\nbad pod")
    XCTAssertEqual(sources.map(\.target), ["/var/log/app.log", "app-1"])
    XCTAssertEqual(sources.last?.source["pod"], "app-1")
    let log = LogSession(store, "session")
    store.logSessions[store.selected] = log
    log.start(sources[0])
    let id = log.streamID
    XCTAssertFalse(id.isEmpty)
    log.start(sources[1])
    XCTAssertFalse(log.accept(.bytes(id, Data("stale\n".utf8)), for: id))
    XCTAssertEqual(log.text, "")
    XCTAssertTrue(log.accept(.bytes(log.streamID, Data("ok\n".utf8)), for: log.streamID))
    XCTAssertEqual(log.text, "ok")
    store.sessions["a"] = "replacement"
    XCTAssertTrue(log.streamID.isEmpty)
    XCTAssertTrue(store.logSessions.isEmpty)
  }

  func testDetailUsesLivePortsAndOnlyVerifiedHostPaths() throws {
    let store = workspace()
    let item: JSON = .object([
      "serviceId": "one", "name": "api", "kind": "compose", "serverId": "a",
      "sessionId": "session", "target": .object(["kind": "compose", "containerId": "42"]),
      "ports": .array(["old"]), "configPaths": .array(["/missing", "/etc/app.env"]),
    ])
    let turn = Turn(prompt: "检查服务", status: "success", services: [item])
    store.chats[0].turns = [turn]
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    panel.details["one"] = .object([
      "kind": "compose",
      "sections": .array([
        .object([
          "kind": "ports", "fields": .array([.object(["label": "80/tcp", "value": "8080"])]),
        ]),
        .object([
          "kind": "overview", "fields": .array([.object(["label": "项目目录", "value": "/srv/app"])]),
        ]),
        .object([
          "kind": "mounts",
          "fields": .array([
            .object(["label": "bind (rw)", "value": "/etc/host → /etc/container"]),
            .object(["label": "tmpfs", "value": "/bad -> /cache"]),
          ]),
        ]),
        .object([
          "kind": "config-files",
          "items": .array([
            .object(["path": "/missing", "state": "unavailable"]),
            .object(["path": "/srv/app/compose.yml", "label": "Compose 配置", "readable": true]),
            .object(["path": "/srv/../secret", "state": "unread"]),
          ]),
        ]),
      ]),
    ])
    let facts = panel.facts(item)
    XCTAssertEqual(facts.ports, ["8080 → 80/tcp"])
    XCTAssertEqual(facts.paths, ["/srv/app/compose.yml", "/etc/app.env"])
    XCTAssertEqual(facts.links, ["/etc/app.env", "/srv/app", "/srv/app/compose.yml", "/etc/host"])
    for path in ["/missing", "/etc/container", "/bad", "/srv/../secret"] {
      panel.openFile(path, original: item, store: store)
      XCTAssertNil(store.serviceConfig)
    }
    panel.openFile("/etc/host", original: item, store: store)
    XCTAssertEqual(store.serviceConfig?.path, "/etc/host")
    panel.openLogs(item, store: store)
    XCTAssertEqual(store.serviceLog?.target, "api")
    store.sessions["a"] = "replacement"
    XCTAssertNil(panel.logSource(item, store: store))
    XCTAssertNil(store.serviceConfig)
    var changed = item.object
    changed["serverId"] = "another"
    panel.list = ServiceList(
      id: "new", title: "服务", server: "other", items: [.object(changed)], after: 0)
    XCTAssertNil(panel.details["one"])
    XCTAssertFalse(panel.live(.object(changed), store))
  }

  func testMonitorHistoryAndSessionOwnership() {
    let store = workspace()
    store.inspect(.services)
    let monitor = store.monitor(for: "session")
    let snapshot: JSON = .object([
      "session_id": "session", "supported": true,
      "cpu": .object(["usage_percent": 30]),
      "network": .array([
        .object(["receive_speed": 4, "transmit_speed": 5]),
        .object(["receive_speed": 6, "transmit_speed": 3]),
      ]),
    ])
    let start = Date()
    for i in 0...380 { monitor.accept(snapshot, at: start.addingTimeInterval(Double(i * 5))) }
    XCTAssertEqual(monitor.history.count, 360)
    XCTAssertEqual(monitor.history.last?.download, 10)
    XCTAssertEqual(monitor.history.last?.upload, 8)
    XCTAssertNil(monitor.history.last?.memory)
    monitor.tab = .process
    monitor.paused = true
    store.inspect(.plan)
    store.inspect(.services)
    XCTAssertTrue(store.monitor(for: "session") === monitor)
    XCTAssertTrue(monitor.paused)
    XCTAssertEqual(monitor.tab, .process)
    monitor.accept(.object(["session_id": "stale", "supported": false]))
    XCTAssertEqual(monitor.history.count, 360)
    monitor.accept(snapshot, at: start.addingTimeInterval(4000))
    XCTAssertEqual(monitor.history.count, 1)
    store.sessions["a"] = "next"
    let next = store.monitor(for: "next")
    XCTAssertTrue(next.history.isEmpty)
    next.accept(.object(["session_id": "next", "supported": false]))
    XCTAssertTrue(next.unsupported)
    XCTAssertTrue(next.history.isEmpty)
    store.closePane(store.activePane)
    XCTAssertEqual(store.session, "next")
    XCTAssertTrue(store.monitors.isEmpty)
  }
}

extension InspectorFlowTests {
  func testBrowserAddressRulesAndSelection() {
    for (input, expected) in [
      (" example.org ", "https://example.org/"),
      ("example.org/a?q=1#top", "https://example.org/a?q=1#top"),
      ("localhost:8443", "https://localhost:8443/"), ("[::1]:8000", "https://[::1]:8000/"),
      ("http://127.0.0.1:3000", "http://127.0.0.1:3000/"),
    ] {
      XCTAssertEqual(WorkAddress.normalize(input)?.absoluteString, expected, input)
    }
    for raw in [
      "", "/folder/file", "not a hostname", "https://", "http:example.com", "javascript:alert(1)",
      "data:text/html,test", "file:///etc/hosts", "ftp://example.com",
      "https://user:pass@example.com",
      "user@example.com", "http://a:99999",
    ] {
      XCTAssertNil(WorkAddress.normalize(raw), raw)
    }
    XCTAssertNil(WorkAddress.normalize("ordinary", selection: true))
    XCTAssertEqual(WorkAddress.normalize("example.org。）", selection: true)?.host, "example.org")
  }

  func testWebKitNavigationAndUnsentDraftSurviveTabSwitch() async throws {
    let store = workspace()
    let parameters = NWParameters.tcp
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
    let listener = try NWListener(using: parameters)
    listener.newConnectionHandler = { connection in
      connection.start(queue: .main)
      connection.receive(minimumIncompleteLength: 1, maximumLength: 8192) { data, _, _, _ in
        guard let data else {
          connection.cancel()
          return
        }
        let page =
          String(decoding: data, as: UTF8.self).hasPrefix("GET /second ") ? "Second" : "First"
        let body = "<html><head><title>\(page)</title></head><body>Local Work test</body></html>"
        let response =
          "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n"
          + body
        connection.send(
          content: Data(response.utf8), completion: .contentProcessed { _ in connection.cancel() })
      }
    }
    listener.start(queue: .main)
    defer {
      listener.cancel()
      store.releaseTools()
    }
    func wait(_ ready: () -> Bool) async throws {
      for _ in 0..<150 {
        if ready() { return }
        try await Task.sleep(for: .milliseconds(40))
      }
      throw WorkError("本机浏览器测试超时")
    }
    try await wait { (listener.port?.rawValue ?? 0) > 0 }
    let base = "http://127.0.0.1:\(try XCTUnwrap(listener.port).rawValue)"
    let a = InspectorInstance(.browser, instance: UUID())
    let b = InspectorInstance(.browser, instance: UUID())
    store.selectPane(a)
    let scope = store.toolScope
    let tab = store.browserTab(scope)
    XCTAssertFalse(tab.view.configuration.websiteDataStore.isPersistent)
    tab.open(try XCTUnwrap(URL(string: base + "/first")))
    try await wait { !tab.loading }
    XCTAssertEqual(tab.error, "")
    XCTAssertEqual(tab.displayed?.path, "/first")
    tab.open(try XCTUnwrap(URL(string: base + "/second")))
    try await wait { !tab.loading }
    XCTAssertTrue(tab.back)
    tab.address = "example.org/unsent"
    tab.editing = true
    store.selectPane(b)
    let other = store.browserTab(store.toolScope)
    XCTAssertFalse(other.view === tab.view)
    XCTAssertEqual(other.address, "")
    store.selectPane(a)
    XCTAssertTrue(store.browserTab(store.toolScope) === tab)
    XCTAssertEqual(tab.address, "example.org/unsent")
    XCTAssertEqual(tab.displayed?.path, "/second")
    tab.move(backwards: true)
    try await wait { !tab.loading && tab.forward }
    XCTAssertEqual(tab.displayed?.path, "/first")
    tab.move(backwards: false)
    try await wait { !tab.loading && tab.back }
    XCTAssertEqual(tab.address, base + "/second")
    store.closePane(a)
    XCTAssertNil(store.browserTabs[scope])
    XCTAssertNil(tab.view.navigationDelegate)
  }
}

extension InspectorFlowTests {
  func testOnlyExplicitValidPanelTargetsAreAccepted() {
    XCTAssertEqual(PanelRequest.parse("显示 [[panel:files:/var/log]]"), .directory("/var/log"))
    XCTAssertEqual(
      PanelRequest.parse("[[panel:logs:journal:nginx]]"),
      .logs(LogChoice(kind: "journal", target: "nginx")))
    XCTAssertEqual(
      PanelRequest.parse("[[panel:logs:k8s:prod/api-1]]"),
      .logs(LogChoice(kind: "k8s", target: "api-1", namespace: "prod")))
    XCTAssertEqual(
      PanelRequest.parse(#"[[panel:logs:{"kind":"docker","name":"api"}]]"#),
      .logs(LogChoice(kind: "docker", target: "api")))
    XCTAssertEqual(
      PanelRequest.parse("[[panel:logs:/var/log/access.log]]"),
      .logs(LogChoice(kind: "file", target: "/var/log/access.log")))
    for value in [
      "files:/a/../b", "files:tmp", "logs:journal:nginx;echo", "logs:docker:-f",
      "logs:k8s:ns/$(id)", "terminal:run", "logs:file:/a\0b",
    ] {
      XCTAssertNil(PanelRequest.parse("[[panel:\(value)]]"), value)
    }
    XCTAssertEqual(PanelRequest.strip("已检查 [[panel:output]]\n[[panel:files:/var]]"), "已检查")
  }

  func testLivePanelBelongsToOriginalChatAndCannotReplay() async throws {
    let store = workspace()
    let owner = store.selected
    let first = Turn(prompt: "检查日志")
    store.chats[0].turns = [first]
    store.livePanelSessions[first.id] = "session"
    let other = ExtremeWorkspace(title: "Another task", serverId: "a")
    store.chats.append(other)
    store.choose(other.id)
    func finish(_ time: Int64) {
      store.apply(
        AgentSnapshot(
          taskId: first.id, status: "success", content: "已检查 [[panel:output]]",
          cwd: "/", server: "Development", sessionId: "session", updatedAt: time,
          error: nil, steps: [.object(["tool": "run_shell", "state": "success", "stdout": "ok"])],
          pendingApproval: nil, pendingQuestion: nil, plan: nil, context: nil, serviceLists: nil,
          outcome: nil, model: nil, runtimePhase: nil))
    }
    finish(1)
    for _ in 0..<100 where store.pendingPanels[owner] == nil {
      try await Task.sleep(for: .milliseconds(5))
    }
    XCTAssertNotNil(store.pendingPanels[owner])
    XCTAssertFalse(store.outputMode.contains(other.id))
    store.choose(owner)
    XCTAssertEqual(store.chat?.current?.answer, "已检查")
    XCTAssertEqual(store.selectedTab, .terminal)
    let turn = try XCTUnwrap(store.chat?.current)
    XCTAssertEqual(store.outputTargets[owner]?.step, turn.stepKey(0))
    XCTAssertNil(store.pendingPanels[owner])
    store.inspect(.files)
    finish(2)
    XCTAssertNil(store.panelRequests[owner])
    XCTAssertEqual(store.selectedTab, .files)
    store.resolvePanel(.output, for: store.chats[0], task: first.id, session: "session")
    store.sessions["a"] = "other-connection"
    try await Task.sleep(for: .milliseconds(20))
    XCTAssertEqual(store.selectedTab, .files)
    XCTAssertNil(store.pendingPanels[owner])
  }
}

extension InspectorFlowTests {
  func testCursorOnlyCoversRealTextAndActions() throws {
    _ = NSApplication.shared
    let view = TranscriptView(frame: NSRect(x: 0, y: 0, width: 560, height: 300))
    view.isEditable = false
    view.isSelectable = true
    let document = NSMutableAttributedString(
      string: "正文 Copy\n执行了命令\n \n", attributes: [.font: NSFont.systemFont(ofSize: 14)])
    let action = (document.string as NSString).range(of: "执行了命令")
    document.addAttribute(.link, value: "work:step-1", range: action)
    let placeholder = NSMutableParagraphStyle()
    placeholder.minimumLineHeight = 110
    document.addAttribute(.paragraphStyle, value: placeholder,
                          range: NSRange(location: document.length - 2, length: 2))
    view.textStorage?.setAttributedString(document)
    let manager = try XCTUnwrap(view.layoutManager)
    let container = try XCTUnwrap(view.textContainer)
    manager.ensureLayout(for: container)
    func point(_ index: Int) -> NSPoint {
      let glyph = manager.glyphIndexForCharacter(at: index)
      let rect = manager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container)
      return NSPoint(x: rect.midX + view.textContainerOrigin.x, y: rect.midY + view.textContainerOrigin.y)
    }
    var areas = [(NSRect, NSCursor)]()
    view.forEachCursorRect { areas.append(($0, $1)) }
    func cursor(at p: NSPoint) -> NSCursor {
      areas.first(where: { $0.0.contains(p) })?.1 ?? .arrow
    }
    XCTAssertEqual(cursor(at: point(0)), .iBeam)
    XCTAssertEqual(cursor(at: point(action.location)), .pointingHand)
    XCTAssertEqual(cursor(at: NSPoint(x: 440, y: point(0).y)), .arrow)
    XCTAssertEqual(cursor(at: point(document.length - 2)), .arrow)
    view.setSelectedRange(NSRange(location: 0, length: document.length))
    XCTAssertEqual(view.selectedRange().length, document.length)
  }

  func testServiceTargetsAndRevealOnlyFollowHostPaths() throws {
    let store = workspace()
    let service: JSON = .object([
      "serviceId": "compose", "name": "api", "serverId": "a", "sessionId": "session",
      "kind": "compose", "target": .object([
        "kind": "compose", "workingDir": "/opt/worker app",
        "configFiles": .array(["/opt/worker app/compose.yml", "/opt/../escape"]),
      ]),
    ])
    let turn = Turn(prompt: "检查服务", status: "success", services: [service])
    store.chats[0].turns = [turn]
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    XCTAssertEqual(panel.facts(service).links, ["/opt/worker app", "/opt/worker app/compose.yml"])
    panel.openFile("/opt/worker app", original: service, store: store, action: .reveal)
    let reveal = try XCTUnwrap(store.serviceConfig)
    XCTAssertEqual(reveal.action, .reveal)
    XCTAssertEqual(reveal.owner, store.selected)
    panel.openFile(reveal.path, original: service, store: store)
    XCTAssertNotEqual(reveal.id, store.serviceConfig?.id)
    XCTAssertEqual(store.serviceConfig?.action, .open)
    XCTAssertNil(ServiceDetailFacts.targetPath(
      .object(["kind": "nginx_instance", "managedBy": "docker", "configPath": "/etc/nginx.conf"]),
      field: "configPath"))
    XCTAssertNil(ServiceDetailFacts.source(.object(["label": "工作目录", "value": "/app"]),
                                           section: "overview", kind: "docker"))
    XCTAssertFalse(ServiceDetailFacts.valid("/tmp/name\nunexpected"))
  }
}
