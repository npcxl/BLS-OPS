import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class LiveWorkTests: XCTestCase {
  func waitFor(_ store: Workspace, _ name: String, until ready: () -> Bool) async throws {
    for _ in 0..<250 {
      if ready() { return }
      if let error = store.error ?? store.cardFailures.values.first {
        print("Loopback failed while waiting for \(name)")
        throw WorkError(name + " · " + error)
      }
      try await Task.sleep(for: .milliseconds(60))
    }
    print("Loopback timeout \(name), connected=\(store.session != nil), pending=\(store.serviceBrowseID != nil), pane=\(store.selectedTab), state=\(store.chat?.current?.status ?? "")")
    throw WorkError(
      name + " · " + (store.chat?.current?.status ?? "no task") + " · "
        + (store.chat?.current?.answer ?? ""))
  }

  func submitWithReturn(_ store: Workspace, text: String) async throws {
    _ = NSApplication.shared
    let view = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1310, height: 820), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = view
    defer { window.contentView = nil; window.close() }
    view.layoutSubtreeIfNeeded()
    try await waitFor(store, "composer") { store.messageEditor?.window === window }
    let field = try XCTUnwrap(store.messageEditor)
    XCTAssertTrue(window.makeFirstResponder(field))
    field.insertText(text, replacementRange: NSRange(location: 0, length: field.string.utf16.count))
    try await waitFor(store, "typed") { store.draft == text }
    field.doCommand(by: #selector(NSResponder.insertNewline(_:)))
  }
  func testNativeSession() async throws {
    let env = ProcessInfo.processInfo.environment
    guard let home = env["BLS_WORK_TEST_HOME"], let port = Int(env["BLS_WORK_TEST_PORT"] ?? ""),
      let url = env["BLS_WORK_TEST_MODEL"], url.hasPrefix("http://127.0.0.1:")
    else {
      throw XCTSkip(
        "Use cargo test --test ssh_e2e native::swift_workspace with the loopback harness")
    }
    let root = URL(fileURLWithPath: home)
    guard env["HOME"] == home, root.lastPathComponent.hasPrefix("work-swift-"),
      FileManager.default.fileExists(atPath: root.appending(path: "fixture.marker").path)
    else { return XCTFail("missing isolation") }
    let dir = root.appending(path: "app")
    let store = Workspace()
    await store.open(at: dir)
    guard store.ready else { return XCTFail(store.error ?? "startup") }
    let entry = ServerEntry(
      name: "Local", host: "127.0.0.1", port: port, username: "opsuser", secret: "opspass")
    let server = try await entry.save(in: store)
    let raw = try await store.runtime.call("server_get", ["id": .string(server.id)])
    var saved = try ServerEntry.edit(raw)
    XCTAssertEqual(saved.method, .stored)
    saved.name = "Development"
    let endpoint = try await saved.save(in: store)
    XCTAssertEqual(endpoint.credential_id, server.credential_id)
    let challenge = try await store.runtime.call(
      "ssh_connect_monitor", ["serverId": .string(server.id), "sessionId": "test"])
    XCTAssertEqual(challenge["status"], "host_key_unknown")
    try await store.runtime.call(
      "known_host_trust",
      [
        "host": challenge["challenge_host"], "port": challenge["challenge_port"],
        "fingerprint": challenge["fingerprint"], "fingerprintType": challenge["fingerprint_type"],
        "trust": true,
      ])
    let beforeProbe = try await store.runtime.call("server_list")
    let probe = try await store.runtime.call(
      "server_test_connection", ["serverId": .null, "draft": try entry.connectionDraft()])
    XCTAssertEqual(probe["status"], "connected")
    let afterProbe = try await store.runtime.call("server_list")
    XCTAssertEqual(beforeProbe.list.count, afterProbe.list.count)
    XCTAssertTrue(store.sessions.isEmpty)
    let session = try await store.connect(endpoint)
    let credentialsBefore = try await store.runtime.call("credential_list")
    let once = try await store.runtime.call(
      "credential_read_private_key_file",
      ["path": .string(root.appending(path: "session-key").path)])
    let keyLogin = ServerEntry(
      name: "Temporary SSH", host: "127.0.0.1", port: port, username: "opsuser",
      method: .privateKey, secret: once["content"].text, remember: false)
    let keyServer = try await keyLogin.save(in: store)
    XCTAssertNil(keyServer.credential_id)
    let keySession = try await store.connect(keyServer, login: keyLogin.oneTime)
    let testPath = try await store.runtime.call("sftp_open", ["sessionId": .string(keySession)])
    XCTAssertEqual(testPath, "/home/opsuser")
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(keySession)])
    let credentialsAfter = try await store.runtime.call("credential_list")
    XCTAssertEqual(credentialsAfter.list.count, credentialsBefore.list.count)
    do {
      try await store.runtime.call(
        "ssh_connect_monitor", ["sessionId": "uncredentialed", "serverId": .string(keyServer.id)])
      XCTFail("Disconnected temporary authentication was reused")
    } catch {
      XCTAssertTrue(error.localizedDescription.contains("临时认证"))
    }
    let frames = store.runtime.bus.stream()
    var echo = Data()
    let reader = Task {
      for await event in frames {
        if case .bytes("tty", let bytes) = event { echo.append(bytes) }
      }
    }
    defer { reader.cancel() }
    try await store.runtime.call(
      "ssh_shell_open", ["sessionId": .string(session), "shellId": "tty", "cols": 80, "rows": 24])
    await store.runtime.resize("tty", to: try XCTUnwrap(PTYSize(cols: 100, rows: 40)))
    try await store.runtime.write(Data([0, 1, 2, 65]), to: "tty")
    try await waitFor(store, "pty echo") { echo.suffix(4) == Data([0, 1, 2, 65]) }
    try await store.runtime.call("ssh_shell_close", ["shellId": "tty"])
    try await store.runtime.call(
      "ai_provider_save",
      [
        "request": .object([
          "name": "Local", "base_url": .string(url), "api_key": "fixture", "model": "fixture",
          "enabled": true, "is_default": true, "timeout_seconds": 15, "max_output_tokens": 4096,
          "provider_kind": "openai_compatible",
        ])
      ])
    try await store.refresh()
    store.newChat(endpoint)
    let id = store.selected
    store.inspect(.terminal)
    let terminal = store.shell(id, session: session)
    // A collapsed inspector can report a negative width before the open task starts.
    terminal.coordinator.sizeChanged(source: terminal.view, newCols: -2, newRows: 0)
    try await waitFor(store, "terminal ready") {
      terminal.coordinator.open || terminal.coordinator.failure != nil
    }
    guard terminal.coordinator.open else {
      return XCTFail(terminal.coordinator.failure ?? "Terminal failed to open")
    }
    try await exerciseTerminal(store, terminal: terminal, session: session)
    let context = try XCTUnwrap(store.terminalContext(for: try XCTUnwrap(store.chat)))
    terminal.view.send(txt: "native-tail-check\r\n")
    try await waitFor(store, "SwiftTerm echo") {
      terminal.view.getTerminal().getBufferAsData().range(of: Data("native-tail-check".utf8)) != nil
    }
    try await exerciseWindow(store, "LiveTerminal")
    XCTAssertTrue(
      terminal.view.getTerminal().getBufferAsData().range(of: Data("native-tail-check".utf8)) != nil,
      "Remounting the inspector must preserve terminal text")
    var tail = ""
    for _ in 0..<100 {
      tail = try await store.recentTerminal(context, lines: 32)
      if tail.contains("native-tail-check") { break }
      try await Task.sleep(for: .milliseconds(30))
    }
    XCTAssertTrue(tail.contains("native-tail-check"))
    store.quoteTerminal(context)
    try await waitFor(store, "引用终端最近输出") { store.chat?.context.references.last?.kind == "终端输出" }
    let reference = try XCTUnwrap(store.chat?.context.references.last)
    XCTAssertTrue(reference.text.contains("native-tail-check"))
    store.removeReference(reference.id, owner: id)
    store.closePane(store.activePane)
    do {
      _ = try await store.recentTerminal(context, lines: 32)
      XCTFail("关闭终端后不应引用旧输出")
    } catch { XCTAssertTrue(error.localizedDescription.contains("关闭")) }
    try await submitWithReturn(store, text: "Which environment?")
    try await waitFor(store, "start") {
      store.snapshot?.status == "running" && !store.loading.contains(id)
    }
    store.draft = "Only development"
    store.steer(try XCTUnwrap(store.chat), store.draft, queued: nil)
    try await waitFor(store, "steer") { store.chat?.current?.notes?.last?.kind == "steer" }
    try Data().write(to: root.appending(path: "release"))
    try await waitFor(store, "ask") { store.snapshot?.pendingQuestion != nil }
    let question = try XCTUnwrap(store.snapshot?.pendingQuestion)
    XCTAssertEqual(question["options"].list.first?["id"], "dev")
    store.submit(override: "请在测试环境创建目录 /tmp/work-approval-fixture")
    XCTAssertEqual(store.chat?.queue.count, 1)
    store.newChat(endpoint)
    XCTAssertFalse(store.pending)
    store.choose(id)
    try await exerciseWindow(store, "LiveQuestion", choice: 1)
    try await waitFor(store, "queued approval") { store.snapshot?.pendingApproval != nil }
    XCTAssertEqual(store.chat?.turns.count, 2)
    XCTAssertTrue(store.chat?.turns.first?.answer.contains("development") == true)
    XCTAssertTrue(store.chat?.queue.isEmpty == true)
    try await exerciseWindow(store, "LiveApproval", choice: 1)
    try await waitFor(store, "deny") { store.chat?.current?.status == "success" }
    XCTAssertEqual(store.chat?.current?.steps.first?["blocked"], "user_denied")
    store.submit(override: "请创建目录 /tmp/work-approval-fixture")
    try await waitFor(store, "second approval") { store.snapshot?.pendingApproval != nil }
    store.decide("cancel")
    try await waitFor(store, "cancel") { store.chat?.current?.status == "cancelled" }
    store.draft = "继续上次未完成的任务"
    store.submit()
    try await waitFor(store, "resume") { store.chat?.current?.status == "success" }
    XCTAssertEqual(store.chat?.turns.count, 3)
    let rootPath = try await store.runtime.call("sftp_open", ["sessionId": .string(session)])
    let entries = try await store.runtime.call(
      "sftp_list_dir", ["sessionId": .string(session), "path": rootPath])
    let files = try entries["entries"].decode([RemoteFile].self)
    XCTAssertEqual(files.first?.name, "welcome.txt")
    let before = try await store.runtime.call(
      "sftp_list_dir", ["sessionId": .string(session), "path": "/tmp"])
    XCTAssertTrue(before["entries"].list.isEmpty)
    store.submit(override: "请创建测试目录 /tmp/work-approval-fixture")
    try await waitFor(store, "third approval") { store.snapshot?.pendingApproval != nil }
    try await exerciseWindow(store, "LiveAllow", choice: 2)
    try await waitFor(store, "execute") { store.chat?.current?.status == "success" }
    XCTAssertEqual(store.chat?.current?.steps.first?["exitCode"], 0)
    XCTAssertTrue(
      store.chat?.current?.steps.first?["stdout"].text.contains("created virtual folder") == true)
    let after = try await store.runtime.call(
      "sftp_list_dir", ["sessionId": .string(session), "path": "/tmp"])
    XCTAssertEqual(after["entries"].list.first?["name"], "work-approval-fixture")
    let compose = root.appending(path: "compose.yaml")
    try Data("services:\n  web:\n    image: example\n".utf8).write(to: compose)
    store.newChat(endpoint)
    let row = try XCTUnwrap(store.chat)
    let paths = try await store.upload(
      [compose], server: endpoint, row: row, destination: "BLS-fixture")
    let path = try XCTUnwrap(paths.first)
    XCTAssertTrue(store.draft.contains("/BLS-fixture"))
    store.prepareCompose(path)
    try await waitFor(store, "deploy preview") {
      store.composeReview != nil && store.loading.isEmpty
    }
    let review = try XCTUnwrap(store.composeReview)
    store.runCompose(review, pull: true, build: false)
    try await waitFor(store, "compose") { store.chat?.current?.active == false }
    XCTAssertEqual(store.chat?.current?.status, "success", store.chat?.current?.answer ?? "")
    XCTAssertEqual(store.chat?.current?.steps.count, 4)
    XCTAssertTrue(store.chat?.current?.answer.contains("核验 1 项") == true)
    try await exerciseWindow(store, "Compose")
    let file = root.appending(path: "fixture.sqlite")
    try FileManager.default.copyItem(at: dir.appending(path: "ops-workbench.sqlite3"), to: file)
    let p = WorkDatabase.profile("Fixture", "sqlite", file.path, 0, "", "", false)
    let db = try await store.runtime.call("db_profile_save", ["request": .object(["profile": p])])
    store.newDatabaseChat(db)
    store.submit(override: "Query example")
    try await waitFor(store, "SQL proposal") { store.snapshot?.pendingApproval != nil }
    let sql = try XCTUnwrap(store.snapshot?.pendingApproval)
    store.decide("approve", ["callId": sql["callId"], "allow": true, "analyze": true])
    try await waitFor(store, "SQL follow up") { store.chat?.current?.status == "success" }
    XCTAssertEqual(store.chat?.current?.answer, "SQL sample acknowledged.")
    XCTAssertEqual(store.dbReplies[store.chat?.current?.id ?? ""]?.rows, [["123"]])
    try await exerciseWindow(store, "LiveDatabase")
    store.newChat(endpoint)
    try await exerciseService(store, server: endpoint, session: session)
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(session)])
    store.sessions[endpoint.id] = nil
    for _ in 0..<3 {
      try await exerciseDisconnectedService(store, server: endpoint, previous: session)
      store.sessions[endpoint.id] = nil
    }
    await store.shutdown()
    let reopened = Workspace()
    await reopened.open(at: dir)
    XCTAssertTrue(reopened.ready)
    reopened.choose(id)
    XCTAssertEqual(reopened.chat?.turns.count, 4)
    XCTAssertEqual(reopened.chat?.current?.status, "success")
    XCTAssertEqual(reopened.chat?.turns[1].notes?.last?.kind, "approve")
    await reopened.shutdown()
  }
}

// Exercise AppKit's keyboard-equivalent path on a real window without
// synthesizing global events or requiring access to another application's UI.
@MainActor func exerciseWindow(_ store: Workspace, _ label: String, choice: Int? = nil) async throws
{
  let output = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"]
  guard choice != nil || output != nil else { return }
  _ = NSApplication.shared
  let host = NSHostingView(rootView: WorkWindow(store: store))
  let window = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 1310, height: 820), styleMask: [.titled, .resizable],
    backing: .buffered, defer: false)
  window.isReleasedWhenClosed = false
  window.contentView = host
  defer { window.contentView = nil; window.close() }
  window.appearance = NSAppearance(named: .aqua)
  host.layoutSubtreeIfNeeded()
  try await Task.sleep(for: .milliseconds(270))
  if let choice {
    try focusDecision(in: window)
    let codes: [UInt16] = [18, 19, 20, 21, 23, 22, 26, 28, 25]
    guard (1...9).contains(choice) else { throw WorkError("Invalid option") }
    try await press(String(choice), code: codes[choice - 1], in: window)
  }
  try captureWorkWindow(host, label: label)
  if choice != nil { try await press("\r", code: 36, in: window, modifiers: .command) }
}

@MainActor private func captureWorkWindow(_ host: NSView, label: String) throws {
  host.layoutSubtreeIfNeeded()
  if let output = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"] {
    let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: rep)
    let data = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
    try data.write(to: URL(fileURLWithPath: output).appending(path: label + ".png"))
  }
}

extension LiveWorkTests {
  private func fileTable(_ view: NSView?) -> NSTableView? {
    guard let view else { return nil }
    if let table = view as? NSTableView, table.tableColumns.first?.identifier.rawValue == "name" {
      return table
    }
    for subview in view.subviews {
      if let table = fileTable(subview) { return table }
    }
    return nil
  }
  private func selectedName(in window: NSWindow) -> String? {
    guard let table = fileTable(window.contentView), table.selectedRow >= 0 else { return nil }
    let cell = table.view(atColumn: 0, row: table.selectedRow, makeIfNecessary: true)
    return (cell as? NSTableCellView)?.textField?.stringValue
  }
  private func exerciseTerminal(_ store: Workspace, terminal: ShellSession, session: String) async throws {
    let original = store.activePane
    let host = NSHostingView(rootView: Inspector(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 590, height: 520), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.contentView = nil; window.close() }
    host.layoutSubtreeIfNeeded()
    try await waitFor(store, "terminal mounted") { terminal.view.window === window }
    let initial = terminal.coordinator.size
    window.setContentSize(NSSize(width: 740, height: 610))
    host.layoutSubtreeIfNeeded()
    try await waitFor(store, "resize") { terminal.coordinator.size != initial }
    let resized = terminal.coordinator.size
    terminal.coordinator.sizeChanged(source: terminal.view, newCols: -2, newRows: 0)
    XCTAssertEqual(terminal.coordinator.size, resized)

    let second = InspectorInstance(.terminal, instance: UUID())
    store.selectPane(second)
    try await waitFor(store, "second terminal") { store.shells[store.toolScope]?.coordinator.open == true }
    let sibling = try XCTUnwrap(store.shells[store.toolScope])
    XCTAssertFalse(sibling === terminal)
    store.closePane(second)
    try await waitFor(store, "return to terminal") { terminal.view.window === window }
    XCTAssertEqual(store.activePane, original)
    XCTAssertTrue(store.shells[store.toolScope] === terminal)
    XCTAssertEqual(store.session, session)
    XCTAssertTrue(terminal.coordinator.open)
    XCTAssertNil(terminal.coordinator.failure)
  }

  func exerciseService(_ store: Workspace, server: Server, session: String) async throws {
    let item: JSON = .object([
      "serviceId": "old-systemd", "serverId": .string(server.id),
      "workspaceId": .string(store.selected),
      "sessionId": "old", "serverName": .string(server.name), "kind": "systemd",
      "name": "orbit-worker.service",
      "target": .object(["kind": "systemd", "unit": "orbit-worker.service"]), "status": "unknown",
      "statusText": "历史记录", "actions": .array([]), "summary": "需要重新核验", "verifiedAt": 1,
      "fromHistory": true,
    ])
    let turn = Turn(prompt: "查看所有服务", answer: "", status: "success", services: [item])
    store.edit(store.selected) { $0.turns = [turn] }
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    XCTAssertFalse(panel.live(item, store))
    panel.run(item, action: "verify", store: store)
    try await waitFor(store, "服务重新核验") { panel.results[item.serviceKey]?.busy == false }
    XCTAssertTrue(
      panel.live(item, store), panel.results[item.serviceKey]?.error ?? "no verification")
    XCTAssertEqual(panel.value(item)["status"], "running")
    store.permission = "readonly"
    XCTAssertFalse(panel.enabled("restart", item, store))
    store.permission = "ask"
    XCTAssertTrue(panel.enabled("restart", item, store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 900, height: 630), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: WorkWindow(store: store))
    defer { window.contentView = nil; window.close() }
    for allow in [false, true] {
      panel.run(item, action: "restart", store: store, presenting: window)
      try await waitFor(store, "审批提示") {
        window.attachedSheet != nil || panel.results[item.serviceKey]?.busy == false
      }
      guard let sheet = window.attachedSheet else {
        return XCTFail(panel.results[item.serviceKey]?.error ?? "missing sheet")
      }
      window.endSheet(sheet, returnCode: allow ? .alertSecondButtonReturn : .alertFirstButtonReturn)
      try await waitFor(store, "执行和核验") { panel.results[item.serviceKey]?.busy == false }
      let report = try XCTUnwrap(panel.results[item.serviceKey])
      XCTAssertTrue(report.error.isEmpty, report.error)
      XCTAssertTrue(report.execution.hasPrefix(allow ? "已执行" : "已拒绝"), report.execution)
      XCTAssertEqual(!report.verification.isEmpty, allow)
      let files = try await store.runtime.call(
        "sftp_list_dir", ["sessionId": .string(session), "path": "/tmp"])
      XCTAssertEqual(
        files["entries"].list.contains { $0["name"] == "work-service-restarted" }, allow)
    }
    try await exerciseWindow(store, "LiveService")
    panel.run(item, action: "detail", store: store)
    try await waitFor(store, "获取系统服务详情") { panel.results[item.serviceKey]?.busy == false }
    let detail = try XCTUnwrap(
      panel.details[item.serviceKey], panel.results[item.serviceKey]?.error ?? "")
    XCTAssertEqual(detail["name"], "orbit-worker.service")
    XCTAssertEqual(detail["sessionId"].text, session)
    XCTAssertTrue(panel.results[item.serviceKey]?.execution.hasPrefix("已执行") == true)
    XCTAssertTrue(panel.results[item.serviceKey]?.verification.contains("active") == true)
    XCTAssertEqual(store.selectedTab, .services)
    try await exerciseWindow(store, "LiveDetail")
    let units = try await store.runtime.call("service_list", ["sessionId": .string(session)])
    XCTAssertEqual(LogChoice.units(units).map(\.target), ["orbit-worker.service"])
    panel.openLogs(item, store: store)
    XCTAssertEqual(store.selectedTab, .logs)
    XCTAssertEqual(store.serviceLog?.session, session)
    XCTAssertEqual(store.serviceLog?.target, "orbit-worker.service")
    try await waitFor(store, "订阅服务日志") { store.logSessions[store.selected]?.chosen != nil }
    let log = try XCTUnwrap(store.logSessions[store.selected])
    try await waitFor(store, "等待测试日志流结束") { log.streamID.isEmpty }
    XCTAssertEqual(log.buffer.lines, ["worker ready", "ERROR 测试日志"])
    guard case .error = log.phase else { return XCTFail("Unexpected EOF must report a disconnect") }
    log.query = "error"
    XCTAssertEqual(log.text, "ERROR 测试日志")
    try await exerciseWindow(store, "LiveJournal")
    store.closePane(store.activePane)
    XCTAssertNil(store.logSessions[store.selected])
    let journal = try await PanelRequest.logs(LogChoice(kind: "journal", target: "orbit-worker"))
      .exists(runtime: store.runtime, session: session)
    XCTAssertTrue(journal)
    store.resolvePanel(.directory("/tmp"), for: try XCTUnwrap(store.chat), task: turn.id, session: session)
    try await waitFor(store, "定位远程目录") {
      store.selectedTab == .files && store.fileFolders[store.selected] == "/tmp"
    }
    try await exerciseWindow(store, "LiveDirectory")
    // Follow the actual systemd FragmentPath from the detail response. The
    // fixture links current.service to worker.service on the SFTP server.
    let path = "/tmp/current.service"
    XCTAssertTrue(panel.facts(item).links.isSuperset(of: [path, "/tmp"]))
    store.inspect(.services)
    try await waitFor(store, "切回服务详情") { fileTable(window.contentView) == nil }
    panel.openFile(path, original: item, store: store, action: .reveal)
    try await waitFor(store, "在远程文件中定位链接") { selectedName(in: window) == "current.service" }
    XCTAssertNil(window.attachedSheet)
    XCTAssertEqual(store.fileFolders[store.selected], "/tmp")
    XCTAssertEqual(panel.selectedID, item.serviceKey)
    store.inspect(.services)
    try await waitFor(store, "保留服务详情") { fileTable(window.contentView) == nil }
    panel.openFile("/tmp", original: item, store: store)
    try await waitFor(store, "浏览服务目录") {
      (fileTable(window.contentView)?.numberOfRows ?? 0) >= 2
    }
    XCTAssertNil(selectedName(in: window))
    XCTAssertNil(window.attachedSheet)
    panel.openFile(path, original: item, store: store)
    try await waitFor(store, "跟随符号链接并打开文件预览") {
      selectedName(in: window) == "worker.service" && window.attachedSheet != nil
    }
    let sheet = try XCTUnwrap(window.attachedSheet)
    try await exerciseRemoteEditor(store, session: session, sheet: sheet)
    store.remoteEditor = nil
    try await waitFor(store, "关闭远程编辑器") { window.attachedSheet == nil }
    let table = try XCTUnwrap(fileTable(window.contentView))
    let fileRow = try XCTUnwrap((0..<table.numberOfRows).first {
      (table.view(atColumn: 0, row: $0, makeIfNecessary: true) as? NSTableCellView)?.textField?.stringValue
        == "worker.service"
    })
    try doubleClickRemoteFile(table, row: fileRow, in: window)
    try await waitFor(store, "双击服务文件直接进入编辑器") {
      store.remoteEditor?.loaded == true && window.attachedSheet != nil
    }
    XCTAssertNil(store.remoteEditor?.preview)
    XCTAssertEqual(store.remoteEditor?.text, "latest\n")
    store.remoteEditor = nil
    try await waitFor(store, "关闭文件编辑器") { window.attachedSheet == nil }
    try await exerciseRemoteEditorEdges(store, session: session)
    let connected = try await store.runtime.call("ssh_status", ["sessionId": .string(session)])
    XCTAssertTrue(connected.flag)
  }
}

extension LiveWorkTests {
  func exerciseDisconnectedService(_ store: Workspace, server: Server, previous: String) async throws {
    store.newChat(server)
    let item: JSON = .object([
      "serviceId": "archived", "serverId": .string(server.id), "workspaceId": .string(store.selected),
      "sessionId": .string(previous), "name": "worker", "kind": "compose", "fromHistory": true,
      "target": .object([
        "kind": "compose", "workingDir": "/tmp",
        "configFiles": .array(["/tmp/current.service", "/tmp/worker.service"]),
      ]),
    ])
    let turn = Turn(prompt: "服务配置", status: "success", services: [item], archived: true)
    store.edit(store.selected) { $0.turns = [turn] }
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    store.inspectServices(panel, selected: item.serviceKey)
    let facts = ServiceFacts(item)
    XCTAssertFalse(facts.targets.contains("configFiles"))
    XCTAssertEqual(facts.paths, ["/tmp/current.service", "/tmp/worker.service"])
    XCTAssertTrue(panel.canBrowse("/tmp", original: item, store: store))
    XCTAssertFalse(panel.canBrowse("/tmp/other", original: item, store: store))
    XCTAssertNil(store.session)
    // Capture and operate the same window. A second hosting view could consume
    // the reveal request and race this inspector's initial SFTP home listing.
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1310, height: 820),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    let host = NSHostingView(rootView: WorkWindow(store: store))
    window.contentView = host
    defer { window.contentView = nil; window.close() }
    window.appearance = NSAppearance(named: .aqua)
    host.layoutSubtreeIfNeeded()
    try await waitFor(store,"服务详情窗口") { store.messageEditor?.window === window }
    try captureWorkWindow(host, label: "DisconnectedDetail")
    panel.openFile("/tmp/current.service", original: item, store: store, action: .reveal)
    try await waitFor(store, "从断线的服务详情重新连接并定位") {
      store.selectedTab == .files && store.fileFolders[store.selected] == "/tmp"
        && selectedName(in: window) == "current.service"
    }
    let connected = try XCTUnwrap(store.session)
    XCTAssertNotEqual(connected, previous)
    XCTAssertFalse(panel.live(item, store))
    XCTAssertFalse(panel.enabled("restart", item, store))
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(connected)])
  }
}
