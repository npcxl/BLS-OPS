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
  @MainActor func testBackgroundConversationAndNativeLayout() async throws {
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
    let q: JSON = .object([
      "questionId": "q-bg",
      "question": "保留多久日志？",
      "multiple": false,
      "options": .array([
        .object(["id": "7", "label": "7 天"]),
        .object(["id": "14", "label": "14 天"]),
      ]),
    ])
    if let first = store.chat?.current {
      store.edit(store.selected) { $0.turns[$0.turns.count - 1].status = "waiting" }
      store.snapshots[first.id] = AgentSnapshot(
        taskId: first.id, status: "waiting", content: "", cwd: "/", server: "local",
        sessionId: "", updatedAt: 1, error: nil, steps: [], pendingApproval: nil,
        pendingQuestion: q, plan: nil, context: nil, serviceLists: nil, outcome: nil, model: nil,
        runtimePhase: nil)
    }
    let view = NSHostingView(rootView: WorkWindow(store: store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 1260, height: 790), styleMask: [.titled, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = view
    defer { window.close() }
    for mode in [NSAppearance.Name.aqua, .darkAqua] {
      if mode == .darkAqua, let first = store.chat?.current {
        store.edit(store.selected) {
          $0.turns[$0.turns.count - 1].questionDraft = QuestionDraft(
            questionID: "q-bg", selected: ["14"])
        }
        XCTAssertEqual(store.chats[0].turns.last?.questionDraft?.selected, ["14"])
        XCTAssertNil(store.chats[0].turns.first?.questionDraft)
        XCTAssertEqual(first.id, store.chat?.current?.id)
      }
      window.appearance = NSAppearance(named: mode)
      view.layoutSubtreeIfNeeded()
      try await Task.sleep(for: .milliseconds(180))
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

extension RuntimeTests {
  @MainActor func testCardTransitionsAndQueue() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let turn = Turn(prompt: "检查服务", status: "waiting")
    let row = ExtremeWorkspace(title: "队列流转", serverId: "srv", turns: [turn])
    store.chats = [row]
    store.selected = row.id
    store.running = [turn.id]
    let question: JSON = .object([
      "questionId": "q-queue",
      "question": "保留几天？",
      "multiple": false,
      "options": .array([.object(["id": "30", "label": "30 天"])]),
    ])
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "waiting", content: "", cwd: "/", server: "srv", sessionId: "",
      updatedAt: 1, error: nil, steps: [], pendingApproval: nil, pendingQuestion: question,
      plan: nil, context: nil, serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    store.draft = "稍后发出"
    store.submit()
    XCTAssertEqual(store.chat?.queue.count, 1)
    XCTAssertTrue(store.draft.isEmpty)
    store.decide("answer", ["questionId": "stale", "selected": .array(["30"])])
    XCTAssertNotNil(store.snapshot?.pendingQuestion)
    store.decide("cancel")
    XCTAssertFalse(store.autoQueue.contains(store.selected))
    XCTAssertTrue(store.deciding.contains(turn.id))
    XCTAssertEqual(store.chat?.queue.first?.text, "稍后发出")
    store.chats = []
    store.selected = ""
    XCTAssertTrue(store.chats.isEmpty)
    let saved = try await store.runtime.call("extreme_native_workspace_list")
    XCTAssertTrue(saved.list.isEmpty)
    await store.shutdown()
  }

  @MainActor func testQueuePausesOnPolicyChangeAndPersists() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let turn = Turn(prompt: "正在运行")
    let row = ExtremeWorkspace(title: "队列测试", serverId: "local", turns: [turn])
    store.chats = [row]
    store.selected = row.id
    // The app's default may already be "full". Exercise an actual change
    // on this temporary chat without changing the user's default.
    store.permission = "ask"
    store.draft = "下一个任务"
    store.submit()
    store.permission = "full"
    store.chats[0].turns[0].status = "success"
    store.advance(row.id)
    XCTAssertNotNil(store.chat?.queue.first?.error)
    XCTAssertFalse(store.autoQueue.contains(row.id))
    await store.shutdown()
    let restored = Workspace()
    await restored.open(at: dir)
    XCTAssertEqual(restored.chat?.queue.first?.text, "下一个任务")
    XCTAssertTrue(restored.autoQueue.isEmpty)
    await restored.shutdown()
  }

  func testDeadlineAndLegacyWorkspace() throws {
    let question: JSON = .object(["deadline": 1000])
    XCTAssertFalse(question.expired(at: Date(timeIntervalSince1970: 0.99)))
    XCTAssertTrue(question.expired(at: Date(timeIntervalSince1970: 1)))
    XCTAssertFalse(JSON.object(["deadline": 0]).expired(at: .now))
    let saved: JSON = .object([
      "id": "native-1", "title": "旧任务", "serverId": "a", "pinned": false,
      "turns": .array([
        .object([
          "id": "t", "status": "success", "prompt": "test", "answer": "ok", "steps": .array([]),
          "services": .array([]),
        ])
      ]), "draft": "", "updatedAt": 1,
    ])
    let row = try saved.decode(ExtremeWorkspace.self)
    XCTAssertTrue(row.queue.isEmpty)
    XCTAssertEqual(row.current?.answer, "ok")
  }
}

extension RuntimeTests {
  @MainActor func testLiveToolOutputIsScopedAndFinalSnapshotWins() throws {
    let store = Workspace()
    let first = ExtremeWorkspace(title: "A", serverId: "a", turns: [Turn(id: "t1", prompt: "检查")])
    let second = ExtremeWorkspace(title: "B", serverId: "b", turns: [Turn(id: "t2", prompt: "检查")])
    store.chats = [first, second]
    store.running = ["t1", "t2"]
    store.selected = first.id
    for chunk in ["out", "put"] {
      let payload: JSON = .object([
        "taskId": "t2", "stepIndex": 3, "kind": "tool_output", "stdout": .string(chunk),
        "stderr": "!",
      ])
      store.receive(.agent(try payload.decode(AgentEvent.self)))
    }
    let streamed = try XCTUnwrap(store.chats.last?.current?.steps)
    XCTAssertTrue(store.chat?.current?.steps.isEmpty == true)
    XCTAssertEqual(streamed.first?["stdout"], "output")
    XCTAssertEqual(streamed.first?["stderr"], "!!")
    var snapshot: Args = [
      "taskId": "t2", "status": "running", "content": "", "cwd": "/", "server": "b",
      "sessionId": "2", "updatedAt": 1,
      "steps": .array([.object(["index": 3, "state": "running", "stdout": "out"])]),
    ]
    let live = try JSON.object(snapshot).decode(AgentSnapshot.self)
    XCTAssertEqual(store.reconciledSteps(live, previous: streamed)[0]["stdout"], "output")
    snapshot["status"] = "success"
    let final = try JSON.object(snapshot).decode(AgentSnapshot.self)
    XCTAssertEqual(store.reconciledSteps(final, previous: streamed), final.steps)
  }

  @MainActor func testDatabaseApprovalTargetsAndReceipt() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let file = dir.appendingPathComponent("fixture.sqlite")
    try FileManager.default.copyItem(
      at: dir.appendingPathComponent("ops-workbench.sqlite3"), to: file)
    let profile = WorkDatabase.profile("临时测试", "sqlite", file.path, 0, "", "", false)
    let saved = try await store.runtime.call(
      "db_profile_save", ["request": .object(["profile": profile])])
    store.newDatabaseChat(saved)
    let target = try XCTUnwrap(store.chat?.database)
    let (body, proposal) = try DatabaseProposal.parse(
      "检查中\n" + #"{"tool":"sql","sql":"SELECT 123 AS answer"}"#, target: target)
    XCTAssertEqual(body, "检查中")
    XCTAssertThrowsError(
      try DatabaseProposal.parse(#"{"tool":"tables"} {"tool":"sql"}"#, target: target))
    let item = try XCTUnwrap(proposal)
    let task = Turn(prompt: "检查")
    store.edit(store.selected) { $0.turns.append(task) }
    store.presentDatabase(store.selected, task: task.id, proposal: item, body: body)
    store.decide("approve", ["callId": "unrelated", "allow": true])
    XCTAssertTrue(store.pending)
    XCTAssertNil(store.dbReplies[task.id])
    store.decide("approve", ["callId": .string(item.id), "allow": true])
    await store.dbTasks[task.id]?.value
    XCTAssertEqual(store.chat?.current?.status, "success", store.chat?.current?.answer ?? "")
    XCTAssertEqual(store.dbReplies[task.id]?.rows, [["123"]])
    let next = Turn(prompt: "拒绝测试")
    store.edit(store.selected) { $0.turns.append(next) }
    store.presentDatabase(store.selected, task: next.id, proposal: item, body: body)
    store.decide("approve", ["callId": .string(item.id), "allow": false])
    XCTAssertNil(store.dbReplies[next.id])
    let history = try await store.runtime.call("db_history_list", ["profileId": saved["id"]])
    XCTAssertEqual(history.list.count, 1)
    await store.shutdown()
  }
}

extension RuntimeTests {
  @MainActor func testQueueSteerAndMediaRouting() throws {
    let store = Workspace()
    let turn = Turn(prompt: "检查服务", status: "waiting")
    let row = ExtremeWorkspace(title: "队列", serverId: "srv", turns: [turn])
    let question: JSON = .object([
      "questionId": "q-route",
      "question": "确认操作",
      "multiple": false,
      "options": .array([.object(["id": "ok", "label": "继续"])]),
    ])
    store.chats = [row]
    store.selected = row.id
    store.running = [turn.id]
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "waiting", content: "", cwd: "/", server: "srv", sessionId: "",
      updatedAt: 1, error: nil, steps: [], pendingApproval: nil, pendingQuestion: question,
      plan: nil, context: nil, serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    XCTAssertTrue(store.shouldQueue(try XCTUnwrap(store.chat), option: true))
    store.draft = "允许"
    store.submit(alternate: true)
    XCTAssertNotNil(store.snapshot?.pendingQuestion)
    XCTAssertEqual(store.chat?.queue.count, 1)
    store.updateQueue(store.selected) { $0.removeAll() }
    store.edit(store.selected) { $0.turns[0].status = "running" }
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "running", content: "", cwd: "/", server: "srv", sessionId: "",
      updatedAt: 2, error: nil, steps: [], pendingApproval: nil, pendingQuestion: nil, plan: nil,
      context: nil, serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    store.edit(store.selected) { $0.queueWhileBusy = true }
    let c = try XCTUnwrap(store.chat)
    XCTAssertTrue(store.shouldQueue(c, option: false))
    XCTAssertFalse(store.shouldQueue(c, option: true))
    store.edit(store.selected) { $0.queueWhileBusy = false }
    XCTAssertFalse(store.shouldQueue(try XCTUnwrap(store.chat), option: true))
    store.media[store.selected] = [
      MediaPart(name: "test.png", value: .object(["url": "local-test"]))
    ]
    store.submit(alternate: true)
    let entry = try XCTUnwrap(store.chat?.queue.first)
    XCTAssertEqual(entry.filenames, ["test.png"])
    XCTAssertEqual(store.queuedMedia[entry.id]?.count, 1)
    XCTAssertFalse(try JSON.encode(store.chat).serialized.contains("local-test"))
    store.updateQueue(store.selected) { $0.removeAll() }
    XCTAssertTrue(store.queuedMedia.isEmpty)
  }

  @MainActor func testCommandScopeAndHistoryTarget() throws {
    let store = Workspace()
    var row = ExtremeWorkspace(title: "一", serverId: "host")
    let first = Turn(prompt: "查看服务", status: "success")
    row.turns = [first, Turn(prompt: "新任务")]
    store.chats = [row, ExtremeWorkspace(title: "二", serverId: "host")]
    store.selected = row.id
    XCTAssertFalse(WorkCommand.suggestions(row).contains { $0.hasPrefix("/clear") })
    XCTAssertTrue(WorkCommand.suggestions(row).contains { $0.hasPrefix("/diff") })
    XCTAssertEqual(WorkCommand.inspect.apply(store), "巡检这台服务器，给出结论 ")
    XCTAssertEqual(WorkCommand.diff.apply(store), "")
    XCTAssertEqual(store.selectedTab, .changes)
    store.showHistory(first, tab: .services)
    XCTAssertEqual(store.inspectedTurn?.id, first.id)
    store.choose(store.chats[1].id)
    XCTAssertNil(store.focusedHistory)
    XCTAssertNil(store.turnFocus)
    XCTAssertTrue(store.matches(row, filter: "运行中"))
    XCTAssertFalse(store.matches(row, filter: "待确认"))
  }

  @MainActor func testTranscriptChronologyExpansionAndLongHistory() throws {
    _ = NSApplication.shared
    let editor = TranscriptView(frame: NSRect(x: 0, y: 0, width: 780, height: 580))
    let coordinator = Transcript.Coordinator()
    coordinator.view = editor
    let first = Turn(prompt: "earliest", status: "success")
    let step: JSON = .object([
      "index": 7, "state": "success", "summary": "middle", "stdout": "real output",
      "stderr": "errors",
    ])
    let last = Turn(
      prompt: String(repeating: "用户问题", count: 280), answer: "after [unsafe](work:action-0)",
      status: "success", steps: [step], preceding: [StepText(before: 7, text: "before")])
    coordinator.turns =
      [first] + (0..<41).map { Turn(prompt: "Q\($0)", answer: "A", status: "success") } + [last]
    coordinator.render()
    XCTAssertFalse(editor.string.contains("earliest"))
    XCTAssertTrue(editor.string.contains("展开全文"))
    XCTAssertFalse(editor.string.contains("real output"))
    let s = editor.string as NSString
    XCTAssertLessThan(s.range(of: "before").location, s.range(of: "middle").location)
    XCTAssertLessThan(s.range(of: "middle").location, s.range(of: "after").location)
    let u = s.range(of: "unsafe")
    XCTAssertNotEqual(u.location, NSNotFound)
    if u.location != NSNotFound {
      XCTAssertNil(editor.textStorage?.attribute(.link, at: u.location, effectiveRange: nil))
    }
    _ = coordinator.textView(editor, clickedOnLink: "work:step-\(last.id)-0", at: 0)
    XCTAssertTrue(editor.string.contains("real output"))
    XCTAssertTrue(editor.string.contains("errors"))
    coordinator.render(target: first.id)
    XCTAssertTrue(editor.string.contains("earliest"))
  }

  @MainActor func testCompositionAndEmptyEscape() throws {
    _ = NSApplication.shared
    let store = Workspace()
    let turn = Turn(prompt: "运行中任务", status: "running")
    let row = ExtremeWorkspace(title: "测试", serverId: "srv", turns: [turn])
    store.chats = [row]
    store.selected = row.id
    store.running = [turn.id]
    var sends = 0
    let input = MessageInput(text: .constant(""), store: store) { sends += 1 }
    let c = input.makeCoordinator()
    let editor = NSTextView()
    editor.setMarkedText(
      "中文", selectedRange: NSRange(location: 2, length: 0),
      replacementRange: NSRange(location: 0, length: 0))
    XCTAssertTrue(editor.hasMarkedText())
    XCTAssertFalse(c.textView(editor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
    XCTAssertEqual(sends, 0)
    editor.unmarkText()
    XCTAssertTrue(c.textView(editor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
    XCTAssertEqual(sends, 1)
    editor.string = ""
    XCTAssertTrue(c.textView(editor, doCommandBy: #selector(NSResponder.cancelOperation(_:))))
    XCTAssertTrue(store.deciding.contains(turn.id))
    XCTAssertFalse(store.autoQueue.contains(row.id))
  }
}

extension RuntimeTests {
  @MainActor func testAttachmentSelectionDoesNotFollowLinks() async throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let source = directory.appendingPathComponent("one")
    try Data([1, 2, 3]).write(to: source)
    try await UploadCheck.validate([directory])
    try FileManager.default.createSymbolicLink(
      at: directory.appendingPathComponent("alias"), withDestinationURL: source)
    do {
      try await UploadCheck.validate([directory])
      XCTFail("Symbolic link accepted")
    } catch { XCTAssertTrue(error.localizedDescription.contains("符号链接")) }
  }
}

extension RuntimeTests {
  @MainActor func testSideChatIsolationRecoveryAndLateData() {
    let store = Workspace()
    let a = store.sideThread("a")
    let b = store.sideThread("b")
    a.pending = "pending-a"
    a.turns = [Turn(id: "pending-a", prompt: "保留问题")]
    store.receive(.named("ai-chat-delta", .object(["taskId": "pending-a", "delta": "未完成"])))
    XCTAssertEqual(a.turns.last?.answer, "未完成")
    XCTAssertTrue(b.turns.isEmpty)
    a.recover()
    store.receive(.named("ai-chat-delta", .object(["taskId": "pending-a", "delta": "迟到"])))
    XCTAssertTrue(a.turns.isEmpty)
    XCTAssertEqual(a.draft, "保留问题")
    a.turns = (0..<12).map { Turn(prompt: "Q\($0)", answer: "A", status: "success") }
    let history = a.history("next")
    XCTAssertEqual(history.count, 21)
    XCTAssertEqual(history.first?["content"], "Q2")
    XCTAssertEqual(history.last?["content"], "next")
    XCTAssertEqual(b.history("test").count, 1)
  }
}
