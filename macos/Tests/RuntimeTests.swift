import SwiftUI
import XCTest

@testable import BLSWork

final class RuntimeTests: XCTestCase {
  @MainActor func testInitializeAndRoundTrip() async throws {
    let runtime = OpsRuntime()
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    try await runtime.start(at: dir)
    async let servers = runtime.invoke("server_list", as: [Server].self)
    async let providers = runtime.invoke("ai_provider_list", as: [Provider].self)
    let results = try await (servers, providers)
    XCTAssertTrue(results.0.isEmpty)
    XCTAssertTrue(
      FileManager.default.fileExists(
        atPath: dir.appendingPathComponent("ops-workbench.sqlite3").path))
    let snapshot = try await runtime.invoke(
      "aiAgentSnapshot", ["taskId": "missing"], as: AgentSnapshot?.self)
    XCTAssertNil(snapshot)
    do {
      try await runtime.call("unregistered")
      XCTFail("Unknown method should fail")
    } catch { XCTAssertTrue(error.localizedDescription.contains("Unknown")) }
    await runtime.shutdown()
  }
  @MainActor func testFanoutAndBinaryData() async {
    let bus = OpsEventBus()
    var first = bus.stream().makeAsyncIterator()
    var second = bus.stream().makeAsyncIterator()
    let data = Data([0, 1, 255])
    bus.publish(.bytes("pty", data))
    bus.finish()
    guard case .bytes("pty", let a) = await first.next(),
      case .bytes("pty", let b) = await second.next()
    else { return XCTFail() }
    XCTAssertEqual(a, data)
    XCTAssertEqual(b, data)
  }
}

extension RuntimeTests {
  @MainActor func testReadOnlySQLiteConversation() async throws {
    let runtime = OpsRuntime()
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    try await runtime.start(at: dir)
    let file = dir.appendingPathComponent("fixture.sqlite")
    try FileManager.default.copyItem(
      at: dir.appendingPathComponent("ops-workbench.sqlite3"), to: file)
    let profile = WorkDatabase.profile("Fixture", "sqlite", file.path, 0, "", "", false)
    let saved = try await runtime.call(
      "db_profile_save", ["request": .object(["profile": profile])])
    let result = try await WorkDatabase.read(runtime, saved, "SELECT 42 AS answer")
    XCTAssertEqual(result.columns, ["answer"])
    XCTAssertEqual(result.rows, [["42"]])
    do {
      _ = try await WorkDatabase.read(runtime, saved, "DELETE FROM servers")
      XCTFail("Write unexpectedly accepted")
    } catch {
      XCTAssertTrue(error.localizedDescription.contains("WHERE"), error.localizedDescription)
    }
    do {
      _ = try await WorkDatabase.read(runtime, saved, "DELETE FROM servers WHERE id = 7")
      XCTFail("Filtered write unexpectedly accepted")
    } catch { XCTAssertTrue(error.localizedDescription.contains("只读"), error.localizedDescription) }
    let history = try await runtime.call("db_history_list", ["profileId": saved["id"]])
    XCTAssertEqual(history.list.count, 1)
    await runtime.shutdown()
  }
  @MainActor func testPersistenceAndMemoryBoundaries() async throws {
    let runtime = OpsRuntime()
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    try await runtime.start(at: dir)
    try await runtime.call(
      "extreme_workspace_sync", ["workspaces": .array([.object(["id": "old", "title": "keep"])])])
    var row = ExtremeWorkspace(title: "会话", serverId: "s")
    row.turns = [Turn(prompt: "检查磁盘空间")]
    try await runtime.call(
      "extreme_native_workspace", ["id": .string(row.id), "payload": try .encode(row)])
    try await runtime.call(
      "extreme_workspace_sync",
      ["workspaces": .array([.object(["id": "old", "title": "updated"])])])
    let list = try await runtime.call("extreme_native_workspace_list").list
    XCTAssertEqual(list.count, 1)
    XCTAssertEqual(try list[0].decode(ExtremeWorkspace.self).current?.prompt, "检查磁盘空间")
    try await runtime.call("extreme_native_workspace", ["id": .string(row.id)])
    let remaining = try await runtime.call("extremeWorkspaceList")
    XCTAssertEqual(remaining.list.first?["title"], "updated")
    var memory = ExtremeMemory()
    memory.content = "password: example"
    do {
      try await runtime.call("extreme_memory_save", ["memory": try .encode(memory)])
      XCTFail("Sensitive memory accepted")
    } catch { XCTAssertTrue(error.localizedDescription.contains("密码")) }
    let security = try await runtime.call("security_snapshot")
    XCTAssertEqual(security["incidents"], .array([]))
    let jobs = try await runtime.call("workAutomationList")
    XCTAssertEqual(jobs, .array([]))
    await runtime.shutdown()
  }
}

extension RuntimeTests {
  @MainActor func testServerAndDisconnectedAgent() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    let runtime = store.runtime
    try await runtime.start(at: dir)
    let server: Args = [
      "id": "test", "name": "Local", "host": "localhost", "port": 22, "username": "test",
      "favorite": false, "tags": .array([]), "status": "disconnected", "created_at": .now,
      "updated_at": .now,
    ]
    try await runtime.call("server_save", ["server": .object(server)])
    try await store.refresh()
    XCTAssertEqual(store.servers.first?.name, "Local")
    let input: Args = [
      "taskId": "none", "sessionId": "missing", "serverId": "test", "server": "Local",
      "workspaceId": "native-test", "cwd": ".", "locale": "zh-CN", "permissionMode": "readonly",
      "messages": .array([.object(["role": "user", "content": "只读检查"])]),
    ]
    for method in ["aiAgentRun", "ai_agent_resume"] {
      do {
        try await runtime.call(method, ["request": .object(input)])
        XCTFail("Missing session accepted")
      } catch {
        XCTAssertTrue(error.localizedDescription.contains("SSH"), error.localizedDescription)
      }
    }
    let control: Args = [
      "taskId": "none", "text": "stop", "allow": false, "callId": "none", "questionId": "none",
      "selected": .array(["no"]),
    ]
    for method in ["aiAgentApprove", "aiAgentAnswer", "aiAgentCancel", "aiAgentSteer"] {
      do {
        let ok = try await runtime.call(method, control)
        XCTAssertEqual(ok, false)
      } catch {
        XCTAssertFalse(
          error.localizedDescription.contains("Unknown method"), error.localizedDescription)
      }
    }
    await runtime.shutdown()
  }
  @MainActor func testBackgroundConversationAndNativeLayout() throws {
    _ = NSApplication.shared
    let store = Workspace()
    let server = Server(
      id: "local", name: "开发服务器", host: "localhost", username: "test", port: 22, credential_id: nil)
    store.servers = [server]
    var first = ExtremeWorkspace(title: "检查运行状态", serverId: server.id)
    first.turns = [
      Turn(
        prompt: "检查服务器负载", answer: "## 最近五分钟\n当前负载 **0.24**。\n```sh\nuptime\n```", status: "success"
      ), Turn(prompt: "检查磁盘空间"),
    ]
    var second = ExtremeWorkspace(title: "检查磁盘", serverId: server.id)
    second.turns = [Turn(prompt: "后台任务")]
    store.chats = [first, second]
    store.selected = first.id
    let background = try XCTUnwrap(second.current?.id)
    store.running = [background]
    store.receive(
      .agent(
        AgentEvent(
          taskId: background, kind: "text_delta", content: "磁盘正常", message: nil, callId: nil,
          context: nil)))
    XCTAssertEqual(store.chat?.current?.answer, "")
    XCTAssertEqual(store.chats[1].current?.answer, "磁盘正常")
    store.ready = true
    let view = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1260, height: 790), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = view
    defer { window.close() }
    for mode in [NSAppearance.Name.aqua, .darkAqua] {
      window.appearance = NSAppearance(named: mode)
      view.layoutSubtreeIfNeeded()
      XCTAssertLessThanOrEqual(view.fittingSize.width, 1260)
      XCTAssertGreaterThan(view.bounds.height, 500)
      if let dest = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"],
        let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)
      {
        view.cacheDisplay(in: view.bounds, to: rep)
        try rep.representation(using: .png, properties: [:])?.write(
          to: URL(fileURLWithPath: dest).appendingPathComponent(mode.rawValue + ".png"))
      }
    }
  }
}

extension RuntimeTests {
  @MainActor func testStartupShutdownAndMemoryIsolation() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    XCTAssertTrue(store.ready, store.error ?? "")
    let prompt = "请检查磁盘空间"
    let server = Server(
      id: "local", name: "Local", host: "localhost", username: "test", port: 22, credential_id: nil)
    store.newChat(server)
    store.draft = "尚未发送"
    var memory = ExtremeMemory(content: "只属于本机", scope: "server", serverId: server.id)
    try await store.runtime.call("extreme_memory_save", ["memory": try .encode(memory)])
    memory.id = UUID().uuidString
    memory.serverId = "other"
    memory.content = "来自另一台服务器"
    try await store.runtime.call("extreme_memory_save", ["memory": try .encode(memory)])
    let snapshot: JSON = .object([
      "taskId": "example", "status": "success", "content": "完成", "cwd": "/", "server": "Local",
      "sessionId": "test", "updatedAt": .now,
      "outcome": .object(["level": "verified"]),
      "steps": .array([
        .object([
          "tool": "run_shell", "state": "failed", "index": 0, "category": "executed",
          "risk": "read", "command": "df -k testvolume", "exitCode": 1,
        ]),
        .object([
          "tool": "run_shell", "state": "success", "index": 1, "category": "executed",
          "risk": "read", "command": "df -h testvolume", "exitCode": 0,
        ]),
      ]),
    ])
    let lesson = try XCTUnwrap(
      MemoryContext.learn(try snapshot.decode(AgentSnapshot.self), server: "local", prompt: prompt))
    XCTAssertFalse(lesson.content.contains("testvolume"))
    try await store.runtime.call("extreme_memory_save", ["memory": try .encode(lesson)])
    let relevant = try await MemoryContext.load(
      store.runtime, server: "local", workspace: store.selected, prompt: "查看磁盘空间")
    XCTAssertTrue(relevant.contains("只属于本机"))
    XCTAssertTrue(relevant.contains("df -h"))
    XCTAssertFalse(relevant.contains("另一台"))
    let unrelated = try await MemoryContext.load(
      store.runtime, server: "local", workspace: store.selected, prompt: "检查服务")
    XCTAssertFalse(unrelated.contains("df -h"))
    await store.shutdown()
    let restored = Workspace()
    await restored.open(at: dir)
    XCTAssertEqual(restored.draft, "尚未发送")
    await restored.shutdown()
  }
}
