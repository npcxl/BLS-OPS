import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class LiveWorkTests: XCTestCase {
  func waitFor(_ store: Workspace, _ name: String, until ready: () -> Bool) async throws {
    for _ in 0..<250 {
      if ready() { return }
      if let error = store.error ?? store.cardFailures.values.first {
        throw WorkError(name + " · " + error)
      }
      try await Task.sleep(for: .milliseconds(60))
    }
    throw WorkError(
      name + " · " + (store.chat?.current?.status ?? "no task") + " · "
        + (store.chat?.current?.answer ?? ""))
  }

  func capture(_ store: Workspace, _ label: String) async throws {
    guard let output = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"] else { return }
    _ = NSApplication.shared
    let host = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1310, height: 820), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    window.appearance = NSAppearance(named: .aqua)
    host.layoutSubtreeIfNeeded()
    try await Task.sleep(for: .milliseconds(270))
    host.layoutSubtreeIfNeeded()
    let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
    host.cacheDisplay(in: host.bounds, to: rep)
    let data = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
    try data.write(to: URL(fileURLWithPath: output).appending(path: label + ".png"))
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
    let session = try await store.connect(endpoint)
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
    await store.runtime.resize("tty", cols: 100, rows: 40)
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
    store.draft = "Which environment?"
    store.submit()
    try await waitFor(store, "start") {
      store.snapshot?.status == "running" && !store.loading.contains(id)
    }
    store.draft = "Only development"
    store.steer(try XCTUnwrap(store.chat), store.draft, queued: nil)
    try await waitFor(store, "steer") { store.chat?.current?.notes?.last?.kind == "steer" }
    try Data().write(to: root.appending(path: "release"))
    try await waitFor(store, "ask") { store.snapshot?.pendingQuestion != nil }
    let question = try XCTUnwrap(store.snapshot?.pendingQuestion)
    store.submit(override: "请在测试环境创建目录 /tmp/work-approval-fixture")
    XCTAssertEqual(store.chat?.queue.count, 1)
    store.newChat(endpoint)
    XCTAssertFalse(store.pending)
    store.choose(id)
    store.decide("answer", ["questionId": question["questionId"], "selected": .array(["dev"])])
    try await waitFor(store, "queued approval") { store.snapshot?.pendingApproval != nil }
    XCTAssertEqual(store.chat?.turns.count, 2)
    XCTAssertTrue(store.chat?.turns.first?.answer.contains("development") == true)
    XCTAssertTrue(store.chat?.queue.isEmpty == true)
    try await capture(store, "LiveApproval")
    let approval = try XCTUnwrap(store.snapshot?.pendingApproval)
    store.decide("approve", ["callId": approval["callId"], "allow": false])
    try await waitFor(store, "deny") { store.chat?.current?.status == "success" }
    XCTAssertEqual(store.chat?.current?.steps.first?["blocked"], "user_denied")
    store.submit(override: "请创建目录 /tmp/work-approval-fixture")
    try await waitFor(store, "second approval") { store.snapshot?.pendingApproval != nil }
    store.decide("cancel")
    try await waitFor(store, "cancel") { store.chat?.current?.status == "cancelled" }
    store.submit(resume: true)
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
    let allowed = try XCTUnwrap(store.snapshot?.pendingApproval)
    store.decide("approve", ["callId": allowed["callId"], "allow": true])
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
    try await capture(store, "Compose")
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
    try await capture(store, "LiveDatabase")
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(session)])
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
