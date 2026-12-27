import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class NativeControlsTests: XCTestCase {
  private func descendant<T: NSView>(_ view: NSView, type: T.Type) -> T? {
    if let field = view as? T { return field }
    for child in view.subviews {
      if let match = descendant(child, type: type) { return match }
    }
    return nil
  }

  func testSearchFieldCompositionNavigationAndEscape() throws {
    _ = NSApplication.shared
    var query = "服务"
    var directions = [Int]()
    var submits = 0
    var cancels = 0
    let search = WorkSearchField(
      "搜索服务", text: Binding(get: { query }, set: { query = $0 }),
      submit: { submits += 1 }, move: { directions.append($0) }, cancel: { cancels += 1 })
    let coordinator = search.makeCoordinator()
    let field = NSSearchField()
    let editor = NSTextView()
    func command(_ selector: Selector) -> Bool {
      coordinator.control(field, textView: editor, doCommandBy: selector)
    }
    editor.setMarkedText(
      "fu", selectedRange: NSRange(location: 2, length: 0),
      replacementRange: NSRange(location: 0, length: 0))
    XCTAssertTrue(editor.hasMarkedText())
    XCTAssertFalse(command(#selector(NSResponder.insertNewline(_:))))
    XCTAssertFalse(command(#selector(NSResponder.moveDown(_:))))
    XCTAssertFalse(command(#selector(NSResponder.cancelOperation(_:))))
    XCTAssertEqual(submits, 0)
    XCTAssertEqual(cancels, 0)
    XCTAssertEqual(query, "服务")
    editor.unmarkText()
    XCTAssertTrue(command(#selector(NSResponder.moveDown(_:))))
    XCTAssertTrue(command(#selector(NSResponder.moveUp(_:))))
    XCTAssertEqual(directions, [1, -1])
    XCTAssertTrue(command(#selector(NSResponder.insertNewline(_:))))
    XCTAssertEqual(submits, 1)
    XCTAssertTrue(command(#selector(NSResponder.cancelOperation(_:))))
    XCTAssertEqual(query, "")
    XCTAssertEqual(cancels, 0)
    XCTAssertTrue(command(#selector(NSResponder.cancelOperation(_:))))
    XCTAssertEqual(cancels, 1)
    field.isEnabled = false
    XCTAssertFalse(command(#selector(NSResponder.insertNewline(_:))))
    XCTAssertEqual(submits, 1)
  }

  func testNativeFieldAndSidebarSizesSurviveAppearanceChanges() async throws {
    _ = NSApplication.shared
    let store = Workspace()
    let row = ExtremeWorkspace(
      title: "检查服务与日志", serverId: "srv-1",
      turns: [Turn(prompt: "检查服务状态", answer: "服务正常。", status: "success")])
    store.chats = [row]
    store.selected = row.id
    defer {
      store.chats = []
      store.selected = ""
    }
    let host = NSHostingView(
      rootView: VStack {
        TaskSidebar(store: store)
        WorkSearchField("搜索任务", text: .constant("查询")).disabled(true)
      }.frame(width: 240, height: 560))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 240, height: 560), styleMask: .titled,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    for appearance in [
      NSAppearance.Name.aqua, .darkAqua, .accessibilityHighContrastAqua,
      .accessibilityHighContrastDarkAqua,
    ] {
      window.appearance = NSAppearance(named: appearance)
      try await Task.sleep(for: .milliseconds(85))
      host.layoutSubtreeIfNeeded()
      XCTAssertNil(descendant(host, type: NSSegmentedControl.self))
      let conversations = try XCTUnwrap(descendant(host, type: NSTableView.self))
      XCTAssertGreaterThan(conversations.numberOfRows, 0)
      let search = try XCTUnwrap(descendant(host, type: NSSearchField.self))
      XCTAssertEqual(search.stringValue, "查询")
      XCTAssertEqual(search.accessibilityLabel(), "搜索任务")
      XCTAssertFalse(search.isEnabled)
    }
  }

  func testShortPromptIsOneLineAndStillSelectable() throws {
    _ = NSApplication.shared
    let text = "检查服务异常"
    let font = NSFont.systemFont(ofSize: 14)
    for width: CGFloat in [300, 600, 864] {
      let style = PromptPreview.style(text, width: width, font: font)
      let layout = NSLayoutManager()
      let storage = NSTextStorage(
        string: text + "\n", attributes: [.paragraphStyle: style, .font: font])
      let container = NSTextContainer(size: NSSize(width: width, height: 1000))
      container.lineFragmentPadding = 0
      storage.addLayoutManager(layout)
      layout.addTextContainer(container)
      let glyphs = layout.glyphRange(for: container)
      var lines = 0
      layout.enumerateLineFragments(forGlyphRange: glyphs) { _, _, _, _, _ in lines += 1 }
      XCTAssertEqual(lines, 1)
      let frame = layout.boundingRect(forGlyphRange: glyphs, in: container)
      XCTAssertGreaterThan(frame.minX, width / 2)
      XCTAssertLessThanOrEqual(frame.maxX, width)
      XCTAssertEqual(storage.string, text + "\n")
    }
  }

  func testCanCopyThroughBubbleAndReplyBoundaries() throws {
    _ = NSApplication.shared
    let view = TranscriptView(frame: NSRect(x: 0, y: 0, width: 450, height: 600))
    let co = Transcript.Coordinator()
    co.view = view
    co.turns = [
      Turn(prompt: "查看磁盘用量", answer: "根分区已使用 36%", status: "success"),
      Turn(prompt: "核对挂载点", answer: "存在重复挂载", status: "success"),
    ]
    co.render()
    let content = view.string as NSString
    let first = content.range(of: "查看磁盘用量")
    let last = content.range(of: "核对挂载点")
    XCTAssertNotEqual(first.location, NSNotFound)
    XCTAssertNotEqual(last.location, NSNotFound)
    let range = NSUnionRange(first, last)
    view.setSelectedRange(range)
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    XCTAssertTrue(view.writeSelection(to: board, types: view.writablePasteboardTypes))
    let copied = try XCTUnwrap(board.string(forType: .string))
    XCTAssertEqual(copied, content.substring(with: range))
    XCTAssertTrue(copied.contains("根分区已使用 36%"))
  }

  func testEditorCompositionAndUndo() throws {
    _ = NSApplication.shared
    var draft = ""
    let store = Workspace()
    var sent = 0
    let host = NSHostingView(
      rootView: MessageInput(
        text: Binding(get: { draft }, set: { draft = $0 }), store: store, submit: { sent += 1 }
      ).frame(width: 410, height: 80))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 410, height: 80), styleMask: .titled,
      backing: .buffered, defer: false)
    window.contentView = host
    window.isReleasedWhenClosed = false
    defer { window.close() }
    host.layoutSubtreeIfNeeded()
    let editor = try XCTUnwrap(store.messageEditor as? DraftEditor)
    XCTAssertTrue(window.makeFirstResponder(editor))
    // XCTest may deliver both programmatic insertions in one AppKit event.
    // Make the two editing events explicit without depending on run loop timing.
    let undo = try XCTUnwrap(editor.undoManager)
    undo.groupsByEvent = false
    defer { undo.groupsByEvent = true }
    undo.beginUndoGrouping()
    editor.setMarkedText(
      "zhong", selectedRange: NSRange(location: 5, length: 0),
      replacementRange: NSRange(location: 0, length: 0))
    XCTAssertTrue(editor.hasMarkedText())
    let co = try XCTUnwrap(editor.delegate as? MessageInput.Coordinator)
    XCTAssertFalse(co.textView(editor, doCommandBy: #selector(NSResponder.insertNewline(_:))))
    XCTAssertEqual(sent, 0)
    editor.insertText("中文", replacementRange: editor.markedRange())
    editor.breakUndoCoalescing()
    undo.endUndoGrouping()
    XCTAssertEqual(draft, "中文")
    undo.beginUndoGrouping()
    editor.insertText("输入", replacementRange: editor.selectedRange())
    editor.breakUndoCoalescing()
    undo.endUndoGrouping()
    XCTAssertEqual(draft, "中文输入")
    undo.undo()
    XCTAssertEqual(editor.string, "中文")
    undo.redo()
    XCTAssertEqual(editor.string, "中文输入")
    XCTAssertEqual(sent, 0)
  }
}

extension NativeControlsTests {
  func testComboBoxRetainsTypedIDAndDoesNotSelectOnReload() async throws {
    _ = NSApplication.shared
    var model = "custom-id"
    let value = Binding(get: { model }, set: { model = $0 })
    let host = NSHostingView(rootView: ModelIDField(value: value, options: ["first", "second"]))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 260, height: 44), styleMask: .titled,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    host.layoutSubtreeIfNeeded()
    let field = try XCTUnwrap(descendant(host, type: NSComboBox.self))
    XCTAssertEqual(field.stringValue, "custom-id")
    XCTAssertEqual(field.indexOfSelectedItem, -1)
    field.selectItem(at: 1)
    XCTAssertEqual(model, "second")
    host.rootView = ModelIDField(value: value, options: ["second", "first"])
    try await Task.sleep(for: .milliseconds(80))
    host.layoutSubtreeIfNeeded()
    XCTAssertEqual(model, "second")
    XCTAssertEqual(field.indexOfSelectedItem, 0)
    host.rootView = ModelIDField(value: value, options: ["other"])
    try await Task.sleep(for: .milliseconds(80))
    host.layoutSubtreeIfNeeded()
    XCTAssertEqual(model, "second")
    XCTAssertEqual(field.stringValue, "second")
    XCTAssertEqual(field.indexOfSelectedItem, -1)
  }

  func testTaskSelectionIsBoundByIDAndPreservesDraft() async throws {
    _ = NSApplication.shared
    let store = Workspace()
    let first = ExtremeWorkspace(title: "服务检查", serverId: "s1", draft: "第一条草稿")
    let second = ExtremeWorkspace(title: "服务检查", serverId: "s1", draft: "另一条草稿")
    store.chats = [first, second]
    store.selected = first.id
    let host = NSHostingView(rootView: TaskSidebar(store: store).frame(width: 240, height: 550))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 240, height: 550), styleMask: .titled,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    try await Task.sleep(for: .milliseconds(120))
    host.layoutSubtreeIfNeeded()
    let list = try XCTUnwrap(descendant(host, type: NSTableView.self))
    let current = list.selectedRow
    XCTAssertTrue(current >= 0)
    let next = current == list.numberOfRows - 1 ? current - 1 : current + 1
    guard next >= 0 && next < list.numberOfRows else {
      XCTFail("Missing conversation row")
      return
    }
    list.selectRowIndexes([next], byExtendingSelection: false)
    try await Task.sleep(for: .milliseconds(100))
    XCTAssertEqual(store.selected, second.id)
    XCTAssertEqual(store.draft, "另一条草稿")
    XCTAssertEqual(store.chats.first?.draft, "第一条草稿")
  }
}

extension NativeControlsTests {
  func testWindowCommandAvailabilityChangesWithSessionAndSheets() {
    let store = Workspace()
    XCTAssertFalse(WorkCommandState(store).available)
    store.ready = true
    let home = WorkCommandState(store)
    XCTAssertTrue(home.available)
    XCTAssertFalse(home.hasChat)
    let row = ExtremeWorkspace(title: "诊断", serverId: "local")
    store.chats = [row]
    store.selected = row.id
    let active = WorkCommandState(store)
    XCTAssertNotEqual(active, home)
    XCTAssertTrue(active.hasChat)
    store.search = true
    XCTAssertFalse(WorkCommandState(store).available)
    store.search = false
    XCTAssertEqual(WorkCommandState(store), active)
    store.history = true
    XCTAssertFalse(WorkCommandState(store).available)
    store.history = false
    store.toggleInspector()
    XCTAssertTrue(store.inspector)
    store.toggleInspector()
    XCTAssertFalse(store.inspector)
  }
}

extension NativeControlsTests {
  func testNarrowServiceFilterKeepsStatusCountsInView() async throws {
    _ = NSApplication.shared
    let store = Workspace()
    let srv = Server(
      id: "srv-1", name: "staging-01", host: "127.0.0.1", username: "ops", port: 22,
      credential_id: nil)
    let items: [JSON] = [
      .object([
        "serviceId": "sample-1", "name": "orbit-worker.service", "serverId": "srv-1",
        "serverName": "staging-01", "kind": "systemd", "status": "failed",
        "statusText": "已停止", "managedLabel": "systemd",
      ]),
      .object([
        "serviceId": "sample-2", "name": "nginx.service", "serverId": "srv-1",
        "serverName": "staging-01", "kind": "systemd", "status": "running",
        "statusText": "运行中", "managedLabel": "systemd",
      ]),
    ]
    let sample = Turn(
      prompt: "查看服务", answer: "", status: "success", services: items,
      serviceGroups: [
        ServiceGroup(
          id: "svc-list", title: "服务列表", server: "staging-01", count: items.count, after: 0)
      ])
    let row = ExtremeWorkspace(title: "服务列表", serverId: "srv-1", turns: [sample])
    store.servers = [srv]
    store.chats = [row]
    store.selected = row.id
    defer {
      store.servers = []
      store.chats = []
      store.selected = ""
    }
    let turn = try XCTUnwrap(store.chat?.current)
    let list = try XCTUnwrap(turn.serviceCards.first)
    let panel = store.panel(for: list, turn: turn)
    panel.query = "orbit"
    let card = ServiceCard(store: store, panel: panel, compact: true)
    let host = NSHostingView(rootView: card.frame(width: 288, height: 340))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 288, height: 340), styleMask: .titled,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.close() }
    try await Task.sleep(for: .milliseconds(100))
    host.layoutSubtreeIfNeeded()
    XCTAssertNil(descendant(host, type: NSSegmentedControl.self))
    let search = try XCTUnwrap(descendant(host, type: NSSearchField.self))
    let frame = search.convert(search.bounds, to: host)
    // In the narrow layout the search field occupies its own row, with filters below.
    XCTAssertGreaterThan(frame.width, 230)
    XCTAssertEqual(frame.midX, host.bounds.midX, accuracy: 2)
    let options = card.statusOptions(panel.matching)
    XCTAssertEqual(options.map(\.filter), [.all, .running, .issue])
    XCTAssertEqual(options.map(\.label), ["全部 1", "运行中 0", "异常/停止 1"])
    panel.filter = .running
    XCTAssertTrue(panel.visible.isEmpty)
    panel.filter = .issue
    XCTAssertEqual(panel.visible.count, 1)
  }
}
