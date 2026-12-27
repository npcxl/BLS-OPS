import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class DevInteractionTests: XCTestCase {
  func testNotificationDraftAndRealLocalPreview() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = Workspace()
    try await store.runtime.start(at: root)
    do {
      let routes = try await store.runtime.call("notification_channels")
      XCTAssertTrue(routes["channels"].list.isEmpty)
      XCTAssertTrue(routes["entries"].list.isEmpty)
      var draft = DeliveryDraft("smtp")
      draft.secret = "fixture-unused"
      XCTAssertEqual(draft.args("test")["password"], .null)
      XCTAssertEqual(draft.args("remove")["settings"], .null)
      let preview = try await store.runtime.call("security_mail_preview", ["incidentId": .null])
      XCTAssertFalse(preview["subject"].text.isEmpty)
      let text = NotificationChannels.plainMail(preview["html"].text)
      XCTAssertFalse(text.isEmpty)
      XCTAssertFalse(text.contains("data:image"))
      draft = DeliveryDraft("wecom")
      draft.secret = "fixture-unused"
      XCTAssertEqual(draft.args("create")["input"]?["secret"], "")
      let server = try await ServerEntry(name: "Fixture", host: "127.0.0.1", username: "test",
        secret: "unused", remember: false).save(in: store)
      let row = ExtremeWorkspace(title: "安全", serverId: server.id, draft: "重试覆盖不足")
      store.servers = [server]
      store.chats = [row]
      store.selected = row.id
      store.submit()
      for _ in 0..<100 where store.loading.contains(row.id) {
        try await Task.sleep(for: .milliseconds(20))
      }
      XCTAssertEqual(store.chat?.current?.answer,"当前服务器没有覆盖不足的值守任务。")
      XCTAssertEqual(store.chat?.current?.local, true)
      await store.shutdown()
    } catch {
      await store.shutdown()
      throw error
    }
  }
  func testMcpNamesBindingsIsolationAndQueuePolicy() throws {
    let row = ExtremeWorkspace(title: "A", serverId: "srv")
    let one = McpServer(
      id: "a.b", name: "A", tools: [.object(["name": "查询", "enabled": true])],
      enabled: true, defaultEnabled: true, status: "connected",
      binding: .object(["scope": "onlyWorkspace", "serverId": "srv", "workspaceId": "other"]),
      error: nil)
    let two = McpServer(
      id: "a_b", name: "B",
      tools: [
        .object(["name": "查询", "enabled": true, "readOnly": true]),
        .object(["name": "write", "enabled": false]),
      ],
      enabled: true, defaultEnabled: false, status: "connected",
      binding: .object(["scope": "onlyServer", "serverId": "srv"]), error: nil)
    let offline = McpServer(
      id: "offline", name: "C", tools: two.tools, enabled: true, defaultEnabled: true,
      status: "error", binding: nil, error: "offline")
    let all = [one, two, offline]
    XCTAssertTrue(row.selectedTools(all).isEmpty)
    let store = Workspace()
    store.mcp = all
    var selected = row
    selected.capabilities.connections[two.id] = true
    XCTAssertEqual(selected.selectedTools(all).map(\.exposed), ["mcp__a_b_____2"])
    XCTAssertNotEqual(store.policyKey(row), store.policyKey(selected))
    let restored = try JSON.encode(selected).decode(ExtremeWorkspace.self)
    XCTAssertTrue(restored.selectedTools(all).first?.readOnly == true)
    selected.serverId = "elsewhere"
    XCTAssertTrue(selected.selectedTools(all).isEmpty)
    selected.serverId = "srv"
    selected.capabilities.excluded[two.id] = ["查询"]
    XCTAssertTrue(selected.selectedTools(all).isEmpty)
    XCTAssertTrue(row.selectedTools(all).isEmpty)
    XCTAssertFalse(WorkCommand.suggestions(nil).isEmpty)
  }

  func testWatchGapsAndPastedDraft() throws {
    var fields: Args = [
      "enabled": 1, "lastRead": 110000, "lastAttempt": 110000, "lastEvent": 110000,
      "source": "access",
    ]
    func watch() -> WatchCoverage { WatchCoverage(.object(fields), now: 200000) }
    XCTAssertFalse(watch().eligible)
    fields["lastEvent"] = 109999
    XCTAssertEqual(watch().gap, "新日志未确认")
    XCTAssertTrue(watch().eligible)
    fields["source"] = "systemd"
    fields["checked"] = 1
    fields["faults"] = 0
    XCTAssertFalse(watch().eligible)
    fields["checked"] = 0
    XCTAssertEqual(watch().gap, "未检查到对象")
    fields["issue"] = "ops_ssh_waiting"
    XCTAssertTrue(watch().reconnect)
    XCTAssertFalse(watch().eligible)
    fields["issue"] = ""
    fields["lastRead"] = 200001
    XCTAssertEqual(watch().gap, "采集时间晚于当前时间")
    fields["collecting"] = true
    XCTAssertFalse(watch().eligible)
    fields["enabled"] = 0
    XCTAssertEqual(watch().gap, "")
    let store = Workspace()
    let prompt = "请重试当前服务器安全值守覆盖不足的项"
    var row = ExtremeWorkspace(title: "值守", serverId: "a", draft: prompt)
    store.chats = [row]
    store.selected = row.id
    XCTAssertEqual(store.draftIntent, .retryCoverage)
    row.pasted = true
    store.chats = [try JSON.encode(row).decode(ExtremeWorkspace.self)]
    XCTAssertNil(store.draftIntent)
    store.draft = ""
    store.draft = prompt
    XCTAssertEqual(store.draftIntent, .retryCoverage)
    XCTAssertNil(WorkIntent.parse("解释重试当前服务器安全值守覆盖不足的项是什么意思"))
  }

  func testPackageDraftAndTimeLimits() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let page = "<html><body>测试 &amp; index</body></html>"
    let package = try ReleasePackage.prepare(at: root, owner: "user-1", file: nil, html: page)
    XCTAssertEqual(package.name, "index.html.zip")
    XCTAssertThrowsError(
      try ReleasePackage.prepare(at: root, owner: "user-1", file: nil, html: "plain"))
    XCTAssertThrowsError(try ReleasePackage.location(root, owner: "../up", id: package.id))
    let copy = try ReleasePackage.prepare(at: root, owner: "user-2", file: package.file, html: nil)
    XCTAssertNotEqual(package.id, copy.id)
    let pipe = Pipe()
    let unzip = Process()
    unzip.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
    unzip.arguments = ["-p", copy.file.path, "index.html"]
    unzip.standardOutput = pipe
    try unzip.run()
    let output = try pipe.fileHandleForReading.readToEnd()
    unzip.waitUntilExit()
    XCTAssertEqual(output, Data(page.utf8))
    var options = ScheduleOptions()
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
    let first = try XCTUnwrap(
      cal.date(from: DateComponents(year: 2027, month: 1, day: 31, hour: 9)))
    options.frequency = "monthly"
    XCTAssertEqual(
      options.upcoming(first, calendar: cal).map { cal.component(.day, from: $0) }, [31, 28, 31])
    options.frequency = "interval"
    options.interval = "3"
    XCTAssertFalse(options.validInterval)
    options.interval = "20"
    options.ending = true
    options.until = first
    let last = try XCTUnwrap(cal.date(bySettingHour: 23, minute: 39, second: 0, of: first))
    XCTAssertEqual(options.upcoming(last, calendar: cal).count, 2)
  }

  func testScheduledGitAndMultiServerUseRealStorage() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = Workspace()
    try await store.runtime.start(at: root)
    do {
      var rows: [ExtremeWorkspace] = []
      for i in 1...2 {
        let server = try await ServerEntry(
          name: "Local \(i)", host: "127.0.0.1", port: 2200 + i, username: "test", secret: "unused",
          remember: false
        ).save(in: store)
        rows.append(ExtremeWorkspace(title: "test", serverId: server.id, permissionMode: "ask"))
      }
      let row = rows[0]
      let due = Int64((Date.now.timeIntervalSince1970 + 86400) * 1000)
      var spec: Args = [
        "workspaceId": .string(row.id), "serverId": .string(row.serverId), "title": "Git 发布",
        "kind": "deploy", "source": "git", "gitRef": "main",
        "repo": "https://example.org/team/site.git", "output": ".", "target": "/srv/site/dist",
        "prompt": "发布", "path": "", "fileName": "", "attachmentId": "", "sha256": "", "health": "",
        "locale": "zh-CN",
      ]
      var options = ScheduleOptions()
      func submit(_ mode: String) async throws -> JSON {
        let values = try options.applying(to: spec, row: row, candidates: rows, creating: true)
        return try await store.runtime.call(
          "work_automation_save",
          [
            "spec": .object(values), "revision": 0, "schedule": true, "dueAt": .int(due),
            "policy": .object(["mode": .string(mode), "protectedPaths": .array([])]),
          ])
      }
      do {
        _ = try await submit("readonly")
        XCTFail("read-only publish")
      } catch { XCTAssertTrue(error.localizedDescription.contains("只读")) }
      let saved = try await submit("ask")
      XCTAssertEqual(saved["status"], "scheduled")
      XCTAssertEqual(saved["spec"]["schedule"]["frequency"], "once")
      options.additional.insert(rows[1].id)
      XCTAssertThrowsError(
        try options.applying(to: spec, row: row, candidates: rows, creating: true))
      spec["kind"] = "check"
      spec["title"] = "联合巡检"
      spec["prompt"] = "检查磁盘"
      options.frequency = "interval"
      options.interval = "20"
      options.notify = "errors"
      do {
        _ = try await submit("readonly")
        XCTFail("missing notification route")
      } catch { XCTAssertTrue(error.localizedDescription.contains("渠道")) }
      options.notify = "off"
      _ = try await submit("readonly")
      let jobs = try await store.runtime.call("work_automation_list").list
      XCTAssertEqual(jobs.count, 3)
      let checks = jobs.filter { $0["spec"]["kind"] == "check" }
      XCTAssertEqual(Set(checks.map { $0["spec"]["workspaceId"].text }), Set(rows.map(\.id)))
      for job in jobs {
        try await store.runtime.call(
          "work_automation_change",
          ["id": job["id"], "revision": job["revision"], "action": "delete"])
      }
    } catch {
      await store.runtime.shutdown()
      throw error
    }
    await store.runtime.shutdown()
  }
}

extension TranscriptTests {
  func testDevNativeSheets() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
    var row = try XCTUnwrap(store.chat)
    row.turns = []
    row.draft = "每个工作日上午九点半巡检服务，汇总磁盘和日志异常"
    store.chats = [row]
    func render<V: View>(_ content: V, _ name: String) async throws {
      _ = NSApplication.shared
      let host = NSHostingView(rootView: content.background(Color(nsColor: .windowBackgroundColor)))
      let window = NSWindow(
        contentRect: NSRect(origin: .zero, size: host.fittingSize), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.appearance = NSAppearance(named: .aqua)
      window.contentView = host
      defer { window.close() }
      try await settle(window)
      XCTAssertGreaterThan(host.bounds.width, 400)
      try save(window, name)
      window.appearance = NSAppearance(named: .darkAqua)
      try await settle(window)
      try save(window, name + "Dark")
    }
    let schedule = AutomationRequest.preview(row: row)
    try await render(
      AutomationEditor(store: store, job: schedule.job, template: schedule.text, request: schedule),
      "DevSchedule")
    let edits = try XCTUnwrap(WorkPreferenceEdit.parse("最大执行轮数改为25轮，命令超时设置为5分钟，关闭后台通知"))
    try await render(
      WorkPreferenceReview(store: store, review: PreferenceReview(owner: row.id, changes: edits)),
      "DevPreferences")
    let git = GitSuggestion(
      owner: row.id, serverID: row.serverId,
      input: "添加 SSH 授权 git@example.org:team/site.git /home/ops/.ssh/id_ed25519", previous: "")
    try await render(
      GitSettings(store: store, suggestion: git).frame(width: 510, height: 390), "DevGit")
    try await render(
      NotificationChannels(store: store).padding().frame(width: 660, height: 340), "DevChannels")
  }
}

extension DevInteractionTests {
  func testMcpRegistryEligibilityAndMatching() throws {
    let directory = McpDirectory()
    directory.query = "🪐a"
    XCTAssertTrue(directory.short)
    directory.query = "orbit"
    let remote: JSON = .object(["type": "streamable-http", "url": "https://example.org/mcp"])
    let entry: JSON = .object([
      "id": "registry:orbit", "name": "Orbit", "remotes": .array([remote]),
    ])
    directory.entries = [.object(["id": "bad"]), entry, entry]
    XCTAssertEqual(directory.listings.count, 1)
    let listing = try XCTUnwrap(directory.listings.first)
    let server: JSON = .object([
      "name": "manual", "transport": "http", "url": remote["url"], "id": "s",
      "status": "error", "error": "HTTP 401", "enabled": true, "defaultEnabled": false,
      "headers": .array([.object(["name": "Authorization", "hasValue": true])]),
    ])
    let existing = try server.decode(McpServer.self)
    XCTAssertTrue(listing.matches(existing))
    XCTAssertTrue(existing.needsAuthorization)
    var edit = McpDraft(existing)
    XCTAssertEqual(try edit.request()["headers"].list.first?["value"], "")
    edit.url = "https://example.net/new"
    XCTAssertThrowsError(try edit.request())
    var draft = McpDraft(listing)
    draft.token = "sample"
    XCTAssertEqual(try draft.request()["headers"].list.first?["value"], "Bearer sample")
    XCTAssertEqual(try draft.request()["catalogId"], entry["id"])
    directory.applyStatus(.object(["docker": "not_running"]), details: .null, at: 2)
    directory.applyStatus(.object(["docker": "ready"]), details: .null, at: 1)
    XCTAssertTrue(directory.blocked("docker"))
    XCTAssertEqual(directory.listings.count, 1)
    directory.query = ""
    XCTAssertFalse(directory.short)
    XCTAssertTrue(directory.entries.isEmpty)
    XCTAssertThrowsError(try McpDraft.parseImport("{}"))
    XCTAssertThrowsError(try McpDraft.parseImport(#"{"servers":{"a":{"url":"file:///tmp/foo"}}}"#))
    let parsed = try McpDraft.parseImport(
      #"{"servers":{"A":{"url":"https://example.org/mcp","headers":{"X-Test":"test"}}}}"#)
    XCTAssertEqual(try parsed.first?.request()["headers"].list.first?["name"], "X-Test")
  }
}

extension TranscriptTests {
  func testMcpDirectoryScreensAndLocalPreview() async throws {
    let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let store = Workspace()
    try await store.runtime.start(at: root)
    store.ready = true
    let directory = store.mcpDirectory
    func capture<V: View>(_ view: V, _ name: String) async throws {
      _ = NSApplication.shared
      let host = NSHostingView(rootView: view.background(Color(nsColor: .windowBackgroundColor)))
      let window = NSWindow(
        contentRect: NSRect(origin: .zero, size: host.fittingSize), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = host
      defer { window.close() }
      for dark in [false, true] {
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        try await settle(window)
        try save(window, name + (dark ? "Dark" : ""))
      }
    }
    func waitForDiscovery() async throws {
      for _ in 0..<150 {
        if directory.pending.isEmpty { return }
        try await Task.sleep(for: .milliseconds(40))
      }
      throw WorkError("连接超时")
    }
    store.settingsTab = .mcpConnections
    try await capture(SettingsModalView(store: store), "McpEmpty")
    store.settingsTab = .mcpMarket
    directory.query = "orbit"
    directory.searched = true
    directory.entries = [
      .object([
        "id": "registry:orbit", "name": "Orbit", "publisher": "Example",
        "description": "测试服务，仅用于核对本地浏览、配置与连接状态。", "version": "1.0",
        "remotes": .array([.object(["type": "streamable-http", "url": "https://example.org/mcp"])]),
      ])
    ]
    try await capture(SettingsModalView(store: store), "McpMarket")
    let item = try XCTUnwrap(directory.listings.first)
    try await capture(McpEditor(store: store, draft: McpDraft(item)), "McpFromMarket")
    try await capture(McpEditor(store: store, draft: McpDraft()), "McpCustom")
    try await capture(McpImport(store: store), "McpImport")
    if ProcessInfo.processInfo.environment["BLS_QA_REGISTRY"] == "1" {
      directory.query = "github"
      await directory.search(store.runtime)
      XCTAssertTrue(directory.error.isEmpty, directory.error)
      XCTAssertFalse(directory.entries.isEmpty)
      try await capture(SettingsModalView(store: store), "McpLiveSearch")
    }
    let script = #"""
      import json,sys
      for line in sys.stdin:
          msg=json.loads(line)
          if 'id' not in msg: continue
          init={'protocolVersion':'2025-06-18','capabilities':{'tools':{}},'serverInfo':{'name':'demo','version':'1'}}
          tool={'name':'work_qa_ping','inputSchema':{'type':'object','properties':{}},'annotations':{'readOnlyHint':True}}
          reply={'initialize':init,'tools/list':{'tools':[tool]},'tools/call':{'content':[{'type':'text','text':'BLS-QA-PONG-42'}]}}.get(msg['method'],{})
          print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':reply}),flush=True)
      """#
    let sample: JSON = .object([
      "mcpServers": .object([
        "BLS Work QA": .object([
          "command": "/usr/bin/python3", "args": .array(["-I", "-u", "-c", .string(script)]),
        ])
      ])
    ])
    let input = try XCTUnwrap(McpDraft.parseImport(sample.serialized).first)
    XCTAssertTrue(store.mcp.isEmpty)
    try await directory.save(store, draft: input)
    try await waitForDiscovery()
    let connected = try XCTUnwrap(store.mcp.first)
    XCTAssertEqual(connected.status, "connected", connected.error ?? "")
    XCTAssertEqual(connected.tools?.first?["readOnly"], true)
    let result = try await store.runtime.call(
      "mcp_preview",
      [
        "id": .string(connected.id), "method": "tools/call",
        "target": "work_qa_ping", "arguments": .object([:]), "serverId": .null,
        "workspaceId": .null,
      ])
    XCTAssertEqual(result["content"].list.first?["text"], "BLS-QA-PONG-42")
    store.settingsTab = .mcpConnections
    try await capture(SettingsModalView(store: store), "McpConnected")
    var edit = McpDraft(connected)
    edit.enabled = false
    try await directory.save(store, draft: edit)
    XCTAssertEqual(store.mcp.first?.connectionState, "已停用")
    edit.enabled = true
    edit.name = "Renamed"
    try await directory.save(store, draft: edit)
    try await waitForDiscovery()
    XCTAssertEqual(store.mcp.count, 1)
    XCTAssertEqual(store.mcp.first?.name, "Renamed")
    XCTAssertEqual(directory.history, [connected.id])
    try await directory.remove(store, server: connected)
    XCTAssertTrue(store.mcp.isEmpty)
    XCTAssertTrue(directory.history.isEmpty)
    var failed = McpDraft()
    failed.name = "Unavailable"
    failed.command = "/usr/bin/false"
    try await directory.save(store, draft: failed)
    try await waitForDiscovery()
    let saved = try XCTUnwrap(store.mcp.first)
    XCTAssertNotEqual(saved.status, "connected")
    directory.connect(store, server: saved)
    directory.connect(store, server: saved)
    try await waitForDiscovery()
    XCTAssertEqual(store.mcp.map(\.id), [saved.id])
    XCTAssertEqual(directory.history, [saved.id])
    try await directory.remove(store, server: saved)
    await store.shutdown()
  }
}
