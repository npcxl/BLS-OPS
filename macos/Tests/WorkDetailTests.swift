import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class WorkDetailTests: XCTestCase {
  func testEvidenceTargetsUseRecordedIndicesAndNeverGuessMissingSteps() throws {
    let outcome: JSON = .object([
      "level": "verified", "reason": "改动后做了只读验证。",
      "evidence": .array(["#1 缺失", "#5 检查", "#2 内部", "#5x 无效", "未编号"]),
    ])
    let step: JSON = .object(["index": 4, "callId": "check"])
    var turn = Turn(prompt: "检查", steps: [step, .object(["index": 1, "category": "internal"])],
                    outcome: outcome)
    let info = try XCTUnwrap(turn.outcomeDisplay())
    let rows = turn.conclusionRows(info, serverID: nil)
    XCTAssertEqual(rows.first?.text, "改动后做了只读验证。")
    XCTAssertEqual(rows.compactMap(\.target), [.output(turn.stepKey(0))])
    turn.steps.append(step)
    XCTAssertTrue(turn.conclusionRows(info, serverID: nil).compactMap(\.target).isEmpty)
    turn.steps = [.object(["tool": "run_shell"])]
    XCTAssertEqual(turn.conclusionRows(info, serverID: nil).compactMap(\.target), [.output(turn.stepKey(0))])
  }

  func testReadOnlyConclusionUsesLocalChecksOrRecordedServiceList() throws {
    let outcome: JSON = .object(["level": "verified", "reason": "结论来自只读命令的真实输出。"])
    let read: Args = ["tool": "run_shell", "state": "success", "risk": "read", "serverId": "a"]
    func step(_ index: Int64, _ extra: Args = [:]) -> JSON {
      .object(read.merging(["index": .int(index), "stdout": .string("output \(index)")]) { $1 }
        .merging(extra) { $1 })
    }
    var turn = Turn(prompt: "查看容器", steps: [
      step(2), step(0), step(3, ["state": "failed"]), step(4, ["stale": true]),
      step(5, ["category": "internal"]), step(6, ["serverId": "b"]), step(7, ["childId": "c"]),
    ], outcome: outcome)
    let info = try XCTUnwrap(turn.outcomeDisplay())
    let rows = turn.conclusionRows(info, serverID: "a")
    XCTAssertEqual(rows.compactMap(\.target), [.output(turn.stepKey(0))])
    XCTAssertTrue(rows.map(\.text).contains("最近检查 · output 2"))
    turn.steps.append(step(8, ["risk": "write"]))
    XCTAssertEqual(turn.conclusionRows(info, serverID: "a").map(\.text), [info.reason])
    turn.steps = []
    turn.services = [.object(["serviceId": "api", "name": "api"])]
    XCTAssertEqual(turn.conclusionRows(info, serverID: "a").compactMap(\.target), [.services(turn.id)])
    turn.outcome = .object(["level": "partial", "reason": "缺少核验记录", "evidence": .array([" "])])
    XCTAssertFalse(try XCTUnwrap(turn.outcomeDisplay()).canExpand)
  }

  func testMonitorKeepsMountsSeparateAndHandlesMissingValues() {
    let root: JSON = .object(["mount_point": "/", "usage_percent": 36])
    let other: JSON = .object(["mount_point": "/data", "usage_percent": .number(74.7)])
    let overlay: JSON = .object([
      "mount_point": "/var/lib/docker/overlay2/abc", "usage_percent": 36,
    ])
    let view = MonitorOverview(snapshot: .object(["disks": .array([other, root, overlay])]))
    XCTAssertEqual(view.root, root)
    XCTAssertEqual(view.mounts, [other, overlay])
    XCTAssertEqual(MonitorOverview.usage(other), 74.7)
    XCTAssertNil(MonitorOverview.usage(.null))
    XCTAssertNil(MonitorOverview.usage(.object(["usage_percent": "nan"])))
    XCTAssertNil(MonitorOverview(snapshot: .object(["disks": .array([other])])).root)
  }

  func testOperationSummaryUsesReceiptsAndFileIdentity() {
    let file: JSON = .object([
      "tool": "write_file", "path": "/etc/a.conf", "state": "success", "serverId": "one",
    ])
    let other: JSON = .object([
      "tool": "write_file", "path": "/etc/a.conf", "state": "success", "serverId": "two",
    ])
    let read: JSON = .object([
      "tool": "read_file", "summary": "read_file", "path": "/etc/a.conf", "state": "success",
    ])
    let skipped: JSON = .object(["tool": "run_shell", "state": "skipped"])
    let shell: JSON = .object([
      "tool": "run_shell", "command": "uname -a", "summary": "uname -a", "state": "running",
    ])
    XCTAssertEqual(read.actionTitle, "读取文件 a.conf")
    XCTAssertEqual(file.actionTitle, "更新文件 a.conf")
    XCTAssertEqual(shell.actionTitle, "系统信息 · uname -a")
    XCTAssertEqual(StepActivity([file, file, other, read, skipped]).label, "编辑了 2 个文件 · 读取文件 1 次")
    XCTAssertEqual(StepActivity([file, shell, read, skipped]).label, "正在执行 3 个操作")
    XCTAssertEqual(StepActivity([skipped]).label, "")
    let parent: JSON = .object(["tool": "parallel_readonly_agents", "state": "success"])
    let child: JSON = .object(["tool": "child_agent", "state": "success"])
    XCTAssertEqual(StepActivity([parent, child, child]).label, "2 个子任务")
  }
  func testStageDetailsAndLegacyTitle() throws {
    let step: JSON = .object([
      "tool": "run_shell", "summary": "核查端口", "state": "success", "elapsedMs": 670,
    ])
    let turn = Turn(prompt: "检查", steps: [step, step], outcome: .object(["level": "verified"]))
    let phase = ToolPhase(
      id: "check", objective: "核对现场", server: "", sections: [[0, 1]], isolated: false)
    XCTAssertEqual(phase.caption(turn, after: "", open: false).meta, "")
    XCTAssertEqual(phase.caption(turn, after: "", open: false, nested: true).meta, "2 次调用")
    XCTAssertEqual(phase.caption(turn, after: "", open: true).meta, "执行了 2 条命令 · 2 项成功")
    XCTAssertEqual(phase.batchTitle(turn), "核查端口")
    let old = Turn(prompt: "历史", steps: [.object(["state": "success", "summary": "保留原摘要"])])
    guard case .phase(let group) = old.blocks().first else { return XCTFail() }
    XCTAssertEqual(group.caption(old, after: "开始检查", open: false).title, "保留原摘要")
  }
  func testApprovalOnlyUsesRelatedCallAndLegacyDataDecodes() throws {
    var note = try JSONDecoder().decode(
      TurnNote.self,
      from: Data(
        #"{"id":"1","position":1,"kind":"approve","title":"已允许本次操作","detail":"修改文件"}"#.utf8))
    let turn = Turn(
      prompt: "修改",
      steps: [
        .object(["callId": "1", "state": "failed"]), .object(["callId": "2", "state": "success"]),
      ])
    XCTAssertEqual(note.approvalLabel(in: turn), note.title)
    note.callID = "1"
    XCTAssertEqual(note.approvalLabel(in: turn), "已允许 · 执行失败")
    note.callID = "2"
    XCTAssertEqual(note.approvalLabel(in: turn), "已允许 · 已完成")
  }
  func testPromptWrapAndDraftProtection() {
    let font = NSFont.systemFont(ofSize: 14)
    let style = PromptPreview.style("短内容\n第二行", width: 800, font: font)
    XCTAssertEqual(style.alignment, .left)
    XCTAssertEqual(style.headIndent, style.firstLineHeadIndent)
    XCTAssertGreaterThan(style.textBlocks.first?.width(for: .margin, edge: .minX) ?? 0, 600)
    XCTAssertGreaterThan(
      PromptPreview.style(String(repeating: "测", count: 121), width: 800, font: font)
        .textBlocks.first?.width(for: .margin, edge: .minX) ?? 0, 100)
    let store = Workspace()
    store.draft = "草稿不能丢"
    store.editPrompt("旧问题")
    XCTAssertEqual(store.draft, "草稿不能丢")
    XCTAssertTrue(store.error?.contains("未发送的草稿") == true)
    store.draft = " "
    store.editPrompt("旧问题")
    XCTAssertEqual(store.draft, "旧问题")
    XCTAssertTrue(store.chats.isEmpty)
  }
  func testSelectionSurvivesStepDisclosure() throws {
    _ = NSApplication.shared
    let view = TranscriptView(frame: NSRect(x: 0, y: 0, width: 730, height: 600))
    let co = Transcript.Coordinator()
    co.view = view
    let step: JSON = .object(["state": "success", "summary": "核对端口", "callId": "x", "stdout": "ok"])
    let turn = Turn(prompt: "查一下", answer: "普通结论和可选择的文本", status: "success", steps: [step])
    co.turns = [turn]
    co.render()
    let target = "可选择的文本"
    view.setSelectedRange((view.string as NSString).range(of: target))
    guard case .phase(let phase) = turn.blocks().first else { return XCTFail() }
    for key in [phase.id, turn.stepKey(0), phase.id] {
      _ = co.textView(view, clickedOnLink: key, at: 0)
      XCTAssertEqual((view.string as NSString).substring(with: view.selectedRange()), target)
    }
  }
  func testTableKeepsLastColumnAndEmptyCells() throws {
    let lines = [
      "|名称|过滤表达式|备注|", "|---|:---:|---:|",
      "|nginx|ps aux \\| grep nginx|正常监听|", "|app|\u{60}a \\| b\u{60}|<none>|",
      "|redis|running||", "|mysql|running|", "最后一段",
    ]
    let table = try XCTUnwrap(ReplyTable(lines, at: 0))
    XCTAssertEqual(table.rows[1], ["nginx", "ps aux | grep nginx", "正常监听"])
    XCTAssertEqual(table.rows[3][2], "")
    XCTAssertEqual(table.rows[4][2], "")
    let rendered = ReplyText(size: 14).render(lines.joined(separator: "\n"))
    XCTAssertTrue(rendered.string.contains("a | b"))
    XCTAssertTrue(rendered.string.contains("<none>"))
    XCTAssertFalse(rendered.string.contains("—"))
    XCTAssertTrue(rendered.string.contains("最后一段"))
    var empty = 0
    rendered.enumerateAttribute(.emptyWorkCell, in: NSRange(location: 0, length: rendered.length)) {
      value, range, _ in
      if value != nil { empty += range.length }
    }
    XCTAssertEqual(empty, 2)
    let storage = NSTextStorage(attributedString: rendered)
    let manager = NSLayoutManager()
    let container = NSTextContainer(size: NSSize(width: 450, height: 2000))
    manager.addTextContainer(container)
    storage.addLayoutManager(manager)
    manager.ensureLayout(for: container)
    XCTAssertLessThanOrEqual(manager.usedRect(for: container).maxX, 451)
    XCTAssertGreaterThan(manager.usedRect(for: container).height, 80)
  }
  func testModelCatalogPreservesRawIDsAndSelection() throws {
    let provider = Provider(
      id: "id", name: "示例", model: "gpt-4o-mini", base_url: "https://api.openai.com/v1",
      enabled: true, is_default: true, model_ids: ["gpt-4o-mini", "custom-7b"],
      catalog_fetched_at: 1_798_295_684_000)
    let rows = ModelSource.sources(
      [provider], category: 0, active: "id", model: "custom-7b", free: [:])
    XCTAssertEqual(rows.first?.models, ["custom-7b", "gpt-4o-mini"])
    XCTAssertEqual(rows.first?.catalogCount, 2)
    XCTAssertEqual(rows.first?.catalogFetchedAt, 1_798_295_684_000)
    XCTAssertEqual(rows.first?.icon, "openai")
    XCTAssertTrue(rows.first?.matches("4O") == true)
    XCTAssertEqual(ModelDisplay.name("openai/gpt-4o-mini"), "OpenAI/GPT-4o-Mini")
    XCTAssertEqual(ModelDisplay.name("deepseek-A35b"), "DeepSeek-A35B")
    XCTAssertFalse(
      ModelSource.sources([provider], category: 1, active: "", model: "", free: [:]).contains {
        $0.icon == "openai"
      })
    XCTAssertTrue(
      ModelSource.sources([provider], category: 2, active: "", model: "", free: [:]).isEmpty)
  }
  func testOverviewUsesLoadedTaskIdentity() {
    let store = Workspace()
    let old = Turn(prompt: "以前的对话", status: "success")
    let active = Turn(prompt: "当前任务", status: "waiting")
    store.chats = [ExtremeWorkspace(title: "同一台", serverId: "one", turns: [old])]
    XCTAssertTrue(store.loadedTasks.isEmpty)
    store.chats[0].turns.append(active)
    XCTAssertEqual(store.loadedTasks.map(\.id), [active.id])
    XCTAssertTrue(store.loadedTasks[0].active)
  }

  func testQuickModelShowsCurrentThenSiblingsAndOtherProviders() {
    let first = ModelSource(
      id: "a", name: "第一家", icon: "", url: "", configured: "default",
      models: ["custom-ID", "default"])
    let second = ModelSource(
      id: "b", name: "第二家", icon: "", url: "", configured: "other", models: ["other", "hidden"])
    let items = QuickModel.options([first, second], active: "a", model: "custom-ID", query: "")
    XCTAssertEqual(items.map(\.model), ["custom-ID", "default", "other"])
    XCTAssertEqual(items.filter(\.current).map(\.provider), ["a"])
    XCTAssertEqual(
      QuickModel.options([first, second], active: "a", model: "custom-ID", query: "第二家").map(
        \.model), ["other"])
    XCTAssertEqual(
      QuickModel.options([first, second], active: "a", model: "custom-ID", query: "CUSTOM-id")
        .count, 1)
  }
  func testTaskAttentionAndQueueFailures() {
    let store = Workspace()
    var row = ExtremeWorkspace(
      title: "检查", serverId: "srv", turns: [Turn(prompt: "先核对", status: "waiting")])
    XCTAssertEqual(store.taskAttention(row), "待确认")
    row.turns[0].status = "success"
    XCTAssertNil(store.taskAttention(row))
    row.outbox = [
      QueuedMessage(text: "a", policyKey: "k"),
      QueuedMessage(text: "b", policyKey: "k", error: "保留草稿"),
    ]
    XCTAssertEqual(store.taskAttention(row), "发送失败")
    XCTAssertTrue(store.matches(row, filter: "待关注"))
  }
  func testCodeAndMetadataUseRawContentForCopy() {
    _ = NSApplication.shared
    let view = TranscriptView(frame: NSRect(x: 0, y: 0, width: 790, height: 560))
    let co = Transcript.Coordinator()
    co.view = view
    let fence = String(repeating: "\u{60}", count: 3)
    let turn = Turn(
      prompt: "检查服务", answer: "\(fence)sh\nsystemctl status demo\n\(fence)", status: "success",
      model: "gpt-4o-mini")
    co.turns = [turn]
    co.render()
    XCTAssertTrue(view.string.contains("GPT-4o-Mini"))
    XCTAssertEqual(Array(co.codes.values), ["systemctl status demo"])
    XCTAssertFalse(view.string.contains("已完成"))
  }
}
