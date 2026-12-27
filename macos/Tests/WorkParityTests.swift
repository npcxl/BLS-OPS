import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class WorkParityTests: XCTestCase {
  private func step(
    _ index: Int, _ plan: String, state: String = "success", server: String = "srv",
    batch: String = ""
  ) -> JSON {
    .object([
      "callId": .string("call-\(index)"), "index": .int(Int64(index)), "planStepId": .string(plan),
      "risk": "read", "groupId": .string(batch), "state": .string(state),
      "serverId": .string(server), "tool": "run_shell", "summary": .string("检查第 \(index) 步"),
      "command": "systemctl status example", "elapsedMs": 2000,
    ])
  }
  private func phases(_ turn: Turn) -> [ToolPhase] {
    turn.blocks().compactMap {
      if case .phase(let phase) = $0 { return phase }
      return nil
    }
  }
  func testCompactTimelineRetainsBatchesAndBoundaries() {
    let plan: JSON = .object([
      "steps": .array(
        ["核对服务", "核对服务", "读取配置", "检查版本"].enumerated().map { i, title in
          .object(["id": .string("p\(i)"), "phase": .string(title), "state": "done"])
        })
    ])
    let turn = Turn(
      prompt: "检查服务异常", answer: "已检查", status: "success",
      steps: [
        step(0, "p0", state: "failed", batch: "g1"), step(1, "p0", batch: "g1"),
        step(2, "p1", batch: "g2"), step(3, "p2"), step(4, "p3"),
      ], plan: plan)
    let groups = phases(turn)
    XCTAssertEqual(groups.map(\.indices), [[0, 1, 2], [3], [4]])
    XCTAssertEqual(groups.first?.sections, [[0, 1], [2]])
    XCTAssertEqual(groups.first?.heading(turn, after: ""), "核对服务")
    XCTAssertEqual(groups.first?.status(turn), "")
    XCTAssertEqual(groups.first?.elapsed(turn), "6 秒")
    XCTAssertEqual(turn.steps.first?["state"], "failed")
    var extra = turn
    extra.preceding = [StepText(before: 2, text: "现在独立核查")]
    XCTAssertEqual(phases(extra).count, 4)
    extra.steps.append(step(5, "p3", server: "other"))
    XCTAssertEqual(phases(extra).count, 5)
    extra.steps.append(step(5, "p3", server: "other"))
    XCTAssertEqual(phases(extra).last?.indices, [5])
    let skipped = Turn(
      prompt: "跳过", steps: [step(1, "x", state: "skipped"), step(2, "x", state: "skipped")])
    XCTAssertEqual(phases(skipped).first?.status(skipped), "已跳过")
    let failed = Turn(prompt: "失败", steps: [step(1, "p0", state: "failed")])
    XCTAssertEqual(phases(failed).first?.status(failed), "失败")
  }
  func testWaitHandoff() {
    var turn = Turn(prompt: "你好")
    XCTAssertEqual(turn.waitLabel(), "正在思考")
    XCTAssertFalse(turn.needsPlan)
    turn.phase = "model_requesting"
    turn.plan = .object(["steps": .array([.object(["id": "p", "state": "pending"])])])
    XCTAssertTrue(turn.needsPlan)
    XCTAssertEqual(turn.waitLabel(), "正在准备执行…")
    turn.phase = "compacting"
    XCTAssertEqual(turn.waitLabel(), "正在压缩上下文")
    XCTAssertNil(turn.waitLabel(decision: true))
    turn.steps = [step(0, "p", state: "running")]
    XCTAssertNil(turn.waitLabel())
    turn.steps = [step(0, "p")]
    turn.phase = "ssh_reconnecting"
    XCTAssertEqual(turn.waitLabel(), "服务器连接断开，正在重连…")
    turn.streamingText = true
    XCTAssertNil(turn.waitLabel())
    turn.streamingText = false
    turn.status = "success"
    XCTAssertNil(turn.waitLabel())
    turn.plan = .object(["steps": .array([.object(["id": "p", "superseded": true])])])
    XCTAssertFalse(turn.needsPlan)
  }
  func testInlinePasteAndFiveRenderedLines() throws {
    let text = String(repeating: "𠮷", count: 200)
    XCTAssertNil(TextReference.paste(" \n" + text + " "))
    XCTAssertNotNil(TextReference.paste(text + "😀"))
    let raw = Array(repeating: "文字    ", count: 47).joined(separator: "\n")
    let ref = try XCTUnwrap(TextReference.paste(raw))
    XCTAssertEqual(ref.text, raw)
    XCTAssertTrue(ref.label.contains("47 行"))
    let mixed = TextReference(kind: "引用文本", text: "第一行\r\n第二行\r第三行\t\t内容")
    XCTAssertEqual(mixed.label, "引用文本 · 3 行 · 第一行 第二行 第三行 内容")
    let style = NSMutableParagraphStyle()
    let font = NSFont.systemFont(ofSize: 14)
    let short = (1...5).map(String.init).joined(separator: "\n")
    XCTAssertNil(PromptPreview.measure(short, width: 190, font: font, paragraph: style))
    XCTAssertNotNil(PromptPreview.measure(short + "\n6", width: 190, font: font, paragraph: style))
    XCTAssertNotNil(
      PromptPreview.measure(
        "https://example.org/" + String(repeating: "abc", count: 170), width: 200, font: font,
        paragraph: style))
  }
  func testScopeOwnershipAndSessionEvidence() throws {
    var row = ExtremeWorkspace(title: "旧任务", serverId: "srv")
    row.turns = (0..<28).map { Turn(prompt: "问题\($0)", answer: "结论\($0)", status: "success") }
    var local = step(0, "p").object
    local["stdout"] = "证据 A"
    var other = step(1, "p", server: "second").object
    other["stdout"] = "证据 B"
    row.turns[0].steps = [.object(local), .object(other)]
    let messages = row.context.messages(row, query: "检查服务")
    XCTAssertEqual(messages.count, 56)
    XCTAssertTrue(messages[1]["content"].text.contains("证据 A"))
    XCTAssertFalse(messages[1]["content"].text.contains("证据 B"))
    XCTAssertTrue(RequestContext(scope: .only).messages(row, query: "仅本条").isEmpty)
    let pick = RequestContext(
      scope: .picked, references: [TextReference(kind: "远程路径", text: "/etc/example")])
    XCTAssertTrue(pick.messages(row, query: "自选").isEmpty)
    XCTAssertTrue(pick.materialText.contains("/etc/example"))
    XCTAssertFalse(pick.materialText.contains("证据 A"))
  }
  func testQueueEditAndForegroundSignal() throws {
    var selection = TraySelection()
    selection.selected = .changes
    selection.enqueued()
    XCTAssertEqual(selection.selected, .queue)
    selection.drained()
    XCTAssertEqual(selection.selected, .changes)
    let store = Workspace()
    let turn = Turn(prompt: "检查服务", status: "waiting")
    let row = ExtremeWorkspace(title: "对话", serverId: "srv", turns: [turn])
    store.chats = [row, ExtremeWorkspace(title: "其他", serverId: "other")]
    store.selected = row.id
    store.reference(TextReference(kind: "引用文本", text: "引用"))
    store.draft = "1"
    store.submit(alternate: true)
    store.draft = "允许"
    store.submit()
    XCTAssertEqual(store.chat?.queue.map(\.input), ["引用\n\n1", "允许"])
    XCTAssertEqual(store.chat?.current?.status, "waiting")
    let first = try XCTUnwrap(store.chat?.queue.first)
    store.queueEditing[row.id] = first
    store.queueEditing[row.id]?.text = " 新内容 "
    store.updateQueue(row.id) { $0.swapAt(0, 1) }
    store.finishQueueEdit(row.id, save: true)
    XCTAssertEqual(store.chat?.queue.map(\.input), ["允许", "引用\n\n新内容"])
    let stored = try XCTUnwrap(store.chat)
    let entry = try XCTUnwrap(stored.queue.last)
    let decoded = try JSON.encode(stored).decode(ExtremeWorkspace.self)
    XCTAssertEqual(decoded.queue.last?.input, entry.input)
    store.restoreQueued(entry, row: stored)
    XCTAssertEqual(store.chat?.context.text(store.draft), "引用\n\n新内容")
    XCTAssertTrue(store.chats[1].context.references.isEmpty)
    XCTAssertEqual(store.chat?.queue.count, 1)
    let active = ExtremeWorkspace(
      title: "活跃", serverId: "srv", turns: [Turn(prompt: "运行")], queueWhileBusy: false)
    XCTAssertFalse(store.shouldQueue(active, option: true))
    XCTAssertTrue(store.shouldQueue(active, option: true, hasMedia: true))
  }
  func testPaneBoundsAndInstances() {
    XCTAssertTrue(WorkLayout(preferred: 580, available: 619).overlay)
    XCTAssertEqual(WorkLayout(preferred: 580, available: 619).actual, 539)
    XCTAssertEqual(WorkLayout(preferred: 580, available: 620).actual, 300)
    XCTAssertEqual(WorkLayout(preferred: 580, available: 1300).actual, 580)
    XCTAssertEqual(
      [920, 1280, 1440, 1920].map { WorkLayout.column(CGFloat($0)) }, [800, 800, 864, 960])
    let store = Workspace()
    store.chats = [
      ExtremeWorkspace(title: "1", serverId: "srv"), ExtremeWorkspace(title: "2", serverId: "srv"),
    ]
    store.choose(store.chats[0].id)
    let a = InspectorInstance(.browser, instance: UUID())
    let b = InspectorInstance(.browser, instance: UUID())
    store.selectPane(a)
    store.browserURLs[store.toolScope] = URL(string: "https://example.org/a")
    store.selectPane(b)
    XCTAssertNil(store.browserURLs[store.toolScope])
    store.inspect(.files)
    store.selectPane(a)
    XCTAssertEqual(store.panes, [a, b, InspectorInstance(.files)])
    store.choose(store.chats[1].id)
    XCTAssertNil(store.browserURLs[store.toolScope])
    store.choose(store.chats[0].id)
    XCTAssertEqual(store.activePane, a)
    store.closePane(a)
    XCTAssertEqual(store.activePane.kind, .files)
    store.closePane(b, others: true)
    XCTAssertEqual(store.panes, [b])
    store.closePane(b)
    XCTAssertFalse(store.inspector)
  }
  func testServiceListLimitsAndOfflineActions() {
    let store = Workspace()
    var turn = Turn(prompt: "查看所有服务", status: "success")
    store.chats = [ExtremeWorkspace(title: "服务", serverId: "srv", turns: [turn])]
    store.selected = store.chats[0].id
    for count in [0, 1, 6, 7, 39] {
      let list: [JSON] = (0..<count).map { i in
        .object([
          "serviceId": .string("item-\(i)"), "name": .string("unknown-\(i)"),
          "status": i == 0 ? "failed" : "running", "serverId": "srv",
        ])
      }
      turn.upsertServiceList(.object(["listId": "a", "items": .array(list)]), historical: true)
      XCTAssertEqual(turn.serviceCards.count, 1)
      let panel = store.panel(for: turn.serviceCards[0], turn: turn)
      panel.filter = .all
      XCTAssertEqual(panel.visible.count, count)
      XCTAssertEqual(panel.visible.prefix(ServiceCard.previewCount).count, min(6, count))
      panel.filter = .issue
      XCTAssertEqual(panel.visible.count, min(1, count))
      if let item = list.first { XCTAssertFalse(panel.enabled("restart", item, store)) }
    }
  }

  func testRealAutomationDraftSchedulePauseAndEdit() async throws {
    let root = FileManager.default.temporaryDirectory.appending(
      path: "test-work-" + UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = Workspace()
    try await store.runtime.start(at: root)
    let endpoint = try await ServerEntry(
      name: "Example", host: "127.0.0.1", username: "tester", secret: "unused", remember: false
    ).save(in: store)
    let row = ExtremeWorkspace(title: "检查", serverId: endpoint.id)
    var spec: Args = [
      "serverId": .string(endpoint.id), "workspaceId": .string(row.id), "kind": "check",
      "title": "只读巡检", "prompt": "查看服务状态", "schedule": .object(["frequency": "once"]),
      "locale": "zh-CN",
    ]
    for key in [
      "source", "repo", "gitRef", "attachmentId", "fileName", "path", "sha256", "target", "output",
      "health",
    ] { spec[key] = "" }
    var args: Args = [
      "spec": .object(spec), "revision": 0, "schedule": false,
      "policy": store.automationPolicy(row),
      "dueAt": .int(Int64(Date.now.addingTimeInterval(86400).timeIntervalSince1970 * 1000)),
    ]
    let draft = try await store.runtime.call("work_automation_save", args)
    XCTAssertEqual(draft["status"], "draft")
    args["revision"] = draft["revision"]
    args["id"] = draft["id"]
    args["schedule"] = true
    let saved = try await store.runtime.call("work_automation_save", args)
    XCTAssertEqual(saved["status"], "scheduled")
    try await store.runtime.call(
      "work_automation_change",
      ["id": saved["id"], "revision": saved["revision"], "action": "pause"])
    let paused = try await store.runtime.call("work_automation_list").list
    XCTAssertEqual(paused.first?["status"], "paused")
    do {
      try await store.runtime.call("work_automation_save", args)
      XCTFail("A stale revision changed an existing schedule")
    } catch {}
    args["revision"] = paused.first?["revision"]
    spec["title"] = "修改后的巡检"
    args["spec"] = .object(spec)
    let edited = try await store.runtime.call("work_automation_save", args)
    XCTAssertEqual(edited["spec"]["title"], "修改后的巡检")
    XCTAssertEqual(edited["status"], "scheduled")
    try await store.runtime.call(
      "work_automation_change",
      ["id": edited["id"], "revision": edited["revision"], "action": "delete"])
    let empty = try await store.runtime.call("work_automation_list").list
    XCTAssertTrue(empty.isEmpty)
    await store.runtime.shutdown()
  }
  func testOutlineDoesNotCountSupersededSteps() {
    let plan: JSON = .object([
      "steps": .array([
        .object(["id": "a", "phase": "读取配置", "state": "failed", "superseded": true]),
        .object(["id": "a2", "phase": "读取配置", "state": "done", "fallbackFor": "a"]),
        .object(["id": "b", "phase": "核验", "state": "paused"]),
        .object(["id": "c", "phase": "核验", "state": "done"]),
      ])
    ])
    let turn = Turn(prompt: "检查", plan: plan)
    XCTAssertEqual(turn.planGroups.count, 2)
    XCTAssertEqual(turn.planHeading, "主计划  1/2  3 个子步骤")
    XCTAssertEqual(turn.attempts(of: turn.planSteps[0]).first?["id"], "a")
  }
}

extension WorkParityTests {
  func testScopedSkillsAndRegistryCandidates() throws {
    let report = try WorkSkill.parse(
      "@@@docker\nyes\n@@@compose\nno\n@@@nginx\nno\n@@@database\nno\n@@@systemd\nyes\n@@@dns\nno")
    XCTAssertThrowsError(try WorkSkill.parse("@@@docker\nyes"))
    var row = ExtremeWorkspace(title: "A", serverId: "server")
    XCTAssertTrue(row.builtins(report, input: "状态").contains("docker"))
    XCTAssertFalse(row.builtins(report, input: "状态").contains("security"))
    XCTAssertFalse(row.builtins(report, input: "状态").contains("dns"))
    XCTAssertTrue(row.builtins(report, input: "安全巡检").contains("security"))
    row.disabledSkills = ["docker", "security"]
    XCTAssertFalse(row.builtins(report, input: "安全巡检").contains("security"))
    XCTAssertFalse(row.builtins(report, input: "状态").contains("docker"))
    let npm: JSON = .object([
      "registryType": "npm", "transport": "stdio", "identifier": "@example/server",
      "version": "1.3.0",
    ])
    let launch = try XCTUnwrap(McpLaunch.package(npm))
    XCTAssertEqual(launch.arguments, ["-y", "@example/server@1.3.0"])
    XCTAssertNil(
      McpLaunch.package(
        .object(["registryType": "npm", "transport": "stdio", "identifier": "-bad"])))
    XCTAssertNil(
      McpLaunch.package(
        .object([
          "registryType": "npm", "transport": "stdio", "identifier": "demo",
          "requiresConfiguration": true,
        ])))
    let remote: JSON = .object(["type": "streamable-http", "url": "https://example.org/{token}"])
    XCTAssertNil(McpLaunch.candidate(.object(["remotes": .array([remote])]), statuses: .null))
  }
  func testMcpLocalDiscoveryAndFailedDraftIsolation() async throws {
    // Launch a local JSON-RPC fixture through the real stdio connector.
    let script = #"""
      import json,sys
      for line in sys.stdin:
          msg=json.loads(line)
          if 'id' not in msg: continue
          init={'protocolVersion':msg.get('params',{}).get('protocolVersion','2025-06-18'),'capabilities':{'tools':{}},'serverInfo':{'name':'fixture','version':'1'}}
          tool={'name':'fixture_status','description':'local fixture','inputSchema':{'type':'object','properties':{}}}
          reply={'initialize':init,'tools/list':{'tools':[tool]},'resources/list':{'resources':[]},'prompts/list':{'prompts':[]}}.get(msg['method'],{})
          print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':reply}),flush=True)
      """#
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let runtime = OpsRuntime()
    try await runtime.start(at: dir)
    do {
      let good: JSON = .object([
        "name": "fixture", "transport": "stdio", "command": "/usr/bin/python3",
        "args": .array(["-u", "-c", .string(script)]),
      ])
      let bad: JSON = .object(["name": "failed", "transport": "stdio", "command": "/usr/bin/false"])
      let failure = try await runtime.call("mcp_server_test_draft", ["request": bad])
      XCTAssertFalse(failure["ok"].flag)
      let empty = try await runtime.call("mcp_server_list")
      XCTAssertTrue(empty.list.isEmpty)
      let saved = try await runtime.call("mcp_server_save", ["request": good])
      XCTAssertFalse(saved["id"].text.isEmpty)
      let check = try await runtime.call("mcp_server_test", ["id": saved["id"]])
      XCTAssertTrue(check["ok"].flag, check["error"].text)
      XCTAssertEqual(check["tools"].list.first?["name"], "fixture_status")
      let found = try await runtime.invoke("mcp_server_list", as: [McpServer].self)
      XCTAssertEqual(found.first?.tools?.first?["name"], "fixture_status")
      try await runtime.call("mcp_server_delete", ["id": saved["id"]])
    } catch {
      await runtime.shutdown()
      throw error
    }
    await runtime.shutdown()
  }
  func testServiceSelectionFollowsOwner() throws {
    let store = Workspace()
    var turn = Turn(prompt: "服务", status: "success")
    turn.upsertServiceList(
      .object([
        "listId": "services", "items": .array([.object(["serviceId": "a", "name": "one"])]),
      ]), historical: true)
    store.chats = [
      ExtremeWorkspace(title: "A", serverId: "server", turns: [turn]),
      ExtremeWorkspace(title: "B", serverId: "server"),
    ]
    store.choose(store.chats[0].id)
    let panel = store.panel(for: try XCTUnwrap(turn.serviceCards.first), turn: turn)
    store.inspectServices(panel, selected: "a")
    store.choose(store.chats[1].id)
    XCTAssertNil(store.servicePanel)
    store.choose(store.chats[0].id)
    XCTAssertEqual(store.servicePanel?.selectedID, "a")
    store.closePane(store.activePane)
    XCTAssertNil(store.servicePanel)
  }
}

extension WorkParityTests {
  func testParallelDurationAndExpiredCard() throws {
    let phase = ToolPhase(
      id: "p", objective: "检查", server: "srv", sections: [[0, 1], [2]], isolated: false)
    var measuredTurn = Turn(
      prompt: "检查",
      steps: [
        .object(["tool": "child_agent", "elapsedMs": 5000, "childId": "one"]),
        .object(["tool": "child_agent", "elapsedMs": 3000, "childId": "two"]),
        .object(["tool": "run_shell", "elapsedMs": 1000]),
      ])
    XCTAssertEqual(phase.elapsed(measuredTurn), "6 秒")
    measuredTurn.steps[1] = .object(["tool": "parallel_readonly_agents", "elapsedMs": 7000])
    XCTAssertEqual(phase.elapsed(measuredTurn), "8 秒")
    let store = Workspace()
    let turn = Turn(prompt: "清理日志", status: "waiting")
    let row = ExtremeWorkspace(title: "清理日志", serverId: "srv", turns: [turn])
    store.chats = [row]
    store.selected = row.id
    let original: JSON = .object([
      "questionId": "q-expired",
      "question": "选择保留天数",
      "deadline": 1,
      "options": .array([.object(["id": "30", "label": "30 天"])]),
    ])
    store.snapshots[turn.id] = AgentSnapshot(
      taskId: turn.id, status: "waiting", content: "", cwd: "", server: "srv", sessionId: "",
      updatedAt: 1, error: nil, steps: [], pendingApproval: nil, pendingQuestion: original,
      plan: nil, context: nil, serviceLists: nil, outcome: nil, model: nil, runtimePhase: nil)
    store.decide("answer", ["questionId": original["questionId"], "custom": "过期回答"])
    XCTAssertEqual(store.snapshot?.pendingQuestion?["questionId"], original["questionId"])
    XCTAssertTrue(store.chat?.current?.notes?.isEmpty ?? true)
    store.chats = []
    store.selected = ""
    store.snapshots = [:]
  }
}

extension WorkParityTests {
  func testQueueDoesNotFollowNewConnection() throws {
    let store = Workspace()
    let row = ExtremeWorkspace(
      title: "A", serverId: "server", turns: [Turn(prompt: "等待确认", status: "waiting")])
    store.chats = [row]
    store.selected = row.id
    store.sessions[row.serverId] = "session1"
    store.draft = "请等待"
    store.submit()
    XCTAssertTrue(store.autoQueue.contains(row.id))
    store.sessions[row.serverId] = "session2"
    store.chats[0].turns[0].status = "success"
    store.advance(row.id)
    XCTAssertFalse(store.autoQueue.contains(row.id))
    XCTAssertNotNil(store.chat?.queue.first?.error)
    XCTAssertFalse(store.loading.contains(row.id))
  }
}
