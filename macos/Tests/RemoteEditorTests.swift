import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class RemoteEditorTests: XCTestCase {
  func testRemoteEditorActivation() {
    func opens(_ name: String, _ kind: String = "file", size: UInt64 = 0) -> Bool {
      RemoteFile(name: name, path: "/" + name, kind: kind, size: size).opensInEditor
    }
    for file in [
      "nginx.conf", "API.SERVICE", "compose.yaml", ".env.test", "Dockerfile.stage",
      "example.sql", ".gitignore", "authorized_keys", "server.ts", "Makefile",
    ] {
      XCTAssertTrue(opens(file), file)
    }
    for file in ["logo.png", "export.pdf", "index.zip", "unknown", "movie.webm"] {
      XCTAssertFalse(opens(file), file)
    }
    XCTAssertFalse(opens(".ssh", "directory"))
    XCTAssertFalse(opens("worker.service", "symlink"))
    XCTAssertTrue(opens("large.log", size: 2 * 1024 * 1024))
    XCTAssertFalse(opens("large.log", size: 2 * 1024 * 1024 + 1))
  }

  func testRemoteEditorRejectsRetargetingAndUnversionedWrites() {
    let store = Workspace()
    store.servers = [
      Server(
        id: "s", name: "test", host: "localhost", username: "test", port: 22, credential_id: nil)
    ]
    store.chats = [
      ExtremeWorkspace(title: "first", serverId: "s"),
      ExtremeWorkspace(title: "second", serverId: "s"),
    ]
    store.selected = store.chats[0].id
    store.sessions["s"] = "ssh"
    let editor = RemoteEditor(store: store, session: "ssh", path: "/tmp/worker.service")
    XCTAssertTrue(editor.connected(store))
    editor.text = "not loaded"
    XCTAssertFalse(editor.canSave(store))
    store.permission = "readonly"
    XCTAssertFalse(editor.writable(store))
    store.permission = "ask"
    XCTAssertTrue(editor.writable(store))
    store.selected = store.chats[1].id
    XCTAssertFalse(editor.connected(store))
    store.selected = store.chats[0].id
    store.sessions["s"] = "another-ssh"
    XCTAssertFalse(editor.connected(store))
  }
}

extension LiveWorkTests {
  private func waitForSaveStart(_ editor: RemoteEditor) async throws {
    for _ in 0..<200 {
      if editor.saving { return }
      await Task.yield()
    }
    throw WorkError("未发起远程保存")
  }

  // Runs only with the local Rust SSH integration fixture. Never write to a
  // configured user endpoint, even when the external smoke test is enabled.
  func exerciseRemoteEditor(_ store: Workspace, session: String, sheet: NSWindow) async throws {
    let editor = try XCTUnwrap(store.remoteEditor)
    XCTAssertFalse(editor.editing)
    let path = "/tmp/worker.service"
    let original = "[Service]\nWorkingDirectory=/tmp\n"
    XCTAssertEqual(editor.path, path)
    XCTAssertEqual(editor.preview?.text, original)
    func findText(_ view: NSView?) -> NSTextView? {
      guard let view else { return nil }
      if let text = view as? NSTextView, text.isEditable, text.usesFindBar { return text }
      for subview in view.subviews {
        if let text = findText(subview) { return text }
      }
      return nil
    }
    func capture(_ name: String) throws {
      guard let dir = ProcessInfo.processInfo.environment["WORK_RENDER_DIR"] else { return }
      let view = try XCTUnwrap(sheet.contentView)
      view.layoutSubtreeIfNeeded()
      let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
      view.cacheDisplay(in: view.bounds, to: rep)
      let data = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
      try data.write(to: URL(fileURLWithPath: dir).appending(path: name + ".png"))
    }
    func remote(_ name: String = "/tmp/worker.service") async throws -> String {
      try await store.runtime.call(
        "sftp_read_file", ["sessionId": .string(session), "path": .string(name)])["content"].text
    }
    func replaceRemote(_ value: String) async throws {
      try await store.runtime.call(
        "sftp_write_file",
        [
          "sessionId": .string(session), "path": .string(path), "content": .string(value),
        ])
    }

    try await Task.sleep(for: .milliseconds(250))
    try capture("EditorPreview")
    try await press("e", code: 14, in: sheet, modifiers: .command)
    try await waitFor(store, "从预览进入编辑器") {
      editor.failure != nil || (editor.loaded && findText(sheet.contentView) != nil)
    }
    XCTAssertNil(editor.failure)
    XCTAssertEqual(editor.text, original)
    let field = try XCTUnwrap(findText(sheet.contentView))
    XCTAssertTrue(sheet.makeFirstResponder(field))
    let first = original + "Restart=on-failure\n"
    field.insertText(
      "Restart=on-failure\n", replacementRange: NSRange(location: original.utf16.count, length: 0))
    XCTAssertEqual(editor.text, first)
    XCTAssertTrue(editor.dirty)
    try await Task.sleep(for: .milliseconds(150))
    try capture("RemoteEditor")
    try await press("s", code: 1, in: sheet, modifiers: .command)
    try await waitFor(store, "⌘S 保存") { !editor.busy }
    XCTAssertNil(editor.failure)
    XCTAssertFalse(editor.dirty)
    let saved = try await remote("/tmp/current.service")
    XCTAssertEqual(saved, first)
    XCTAssertTrue(store.remoteEditor === editor)
    try capture("EditorSaved")
    let changes = try await ChangesView.changes(store.runtime, owner: store.selected, turn: nil)
    let change = try XCTUnwrap(changes.first { $0["path"].text == path && $0["tool"] == "editor" })
    XCTAssertEqual(change["status"], "written")
    XCTAssertEqual(change["additions"], 1)
    let detail = try await store.runtime.call(
      "agent_file_change_detail", ["changeId": change["id"]])
    XCTAssertTrue(detail["diff"]["hunks"].serialized.contains("Restart=on-failure"))

    let second = first + "RestartSec=5\n"
    editor.text = second
    let saving = Task { await editor.save(store) }
    try await waitForSaveStart(editor)
    editor.text = second + "# 仍在输入\n"
    await saving.value
    XCTAssertEqual(editor.baseline, second)
    XCTAssertTrue(editor.dirty)
    let written = try await remote()
    XCTAssertEqual(written, second)
    await editor.listHistory(store)
    let oldest = try XCTUnwrap(editor.history?.last)
    await editor.restore(oldest, store: store)
    XCTAssertEqual(editor.text, original)
    let untouched = try await remote()
    XCTAssertEqual(untouched, second)

    try await replaceRemote("updated elsewhere\n")
    await editor.save(store)
    XCTAssertNotNil(editor.conflict)
    XCTAssertEqual(editor.text, original)
    let external = try await remote()
    XCTAssertEqual(external, "updated elsewhere\n")
    try await Task.sleep(for: .milliseconds(150))
    try capture("EditorConflict")
    try await replaceRemote("updated again\n")
    await editor.save(store, mode: .overwrite)
    XCTAssertNotNil(editor.conflict)
    let preserved = try await remote()
    XCTAssertEqual(preserved, "updated again\n")
    await editor.save(store, mode: .copy)
    XCTAssertNil(editor.conflict)
    XCTAssertTrue(editor.dirty)
    let copies = try await ChangesView.changes(store.runtime, owner: store.selected, turn: nil)
    let copy = try XCTUnwrap(copies.first { $0["path"].text.hasPrefix(path + ".bls-conflict-") })
    let copyText = try await remote(copy["path"].text)
    XCTAssertEqual(copyText, original)
    let afterCopy = try await remote()
    XCTAssertEqual(afterCopy, "updated again\n")

    await editor.save(store)
    XCTAssertNotNil(editor.conflict)
    await editor.save(store, mode: .overwrite)
    XCTAssertNil(editor.conflict)
    XCTAssertFalse(editor.dirty)
    let overwritten = try await remote()
    XCTAssertEqual(overwritten, original)
    store.permission = "readonly"
    editor.text = "blocked"
    await editor.save(store)
    let readOnly = try await remote()
    XCTAssertEqual(readOnly, original)
    store.permission = "ask"
    try await replaceRemote("latest\n")
    await editor.save(store)
    XCTAssertNotNil(editor.conflict)
    await editor.load(store)
    XCTAssertNil(editor.conflict)
    XCTAssertEqual(editor.text, "latest\n")
    XCTAssertFalse(editor.dirty)
    try await press("f", code: 3, in: sheet, modifiers: .command)
    try await waitFor(store, "⌘F 查找") { field.enclosingScrollView?.isFindBarVisible == true }
  }

  func doubleClickRemoteFile(_ table: NSTableView, row: Int, in window: NSWindow) throws {
    table.scrollRowToVisible(row)
    let rect = table.rect(ofRow: row)
    let point = table.convert(NSPoint(x: rect.minX + 28, y: rect.midY), to: nil)
    for count in 1...2 {
      func event(_ type: NSEvent.EventType) throws -> NSEvent {
        try XCTUnwrap(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: count,
            clickCount: count, pressure: type == .leftMouseDown ? 1 : 0))
      }
      NSApp.postEvent(try event(.leftMouseUp), atStart: true)
      window.sendEvent(try event(.leftMouseDown))
      if let up = NSApp.nextEvent(
        matching: .leftMouseUp, until: .now, inMode: .default, dequeue: true)
      {
        window.sendEvent(up)
      }
    }
  }

  func exerciseRemoteEditorEdges(_ store: Workspace, session: String) async throws {
    let path = "/tmp/worker.service-edge"
    func write(_ text: String) async throws {
      try await store.runtime.call(
        "sftp_write_file",
        [
          "sessionId": .string(session), "path": .string(path), "content": .string(text),
        ])
    }
    let editor = RemoteEditor(store: store, session: session, path: path)
    try await write("Binary\u{0}data")
    await editor.load(store)
    XCTAssertFalse(editor.loaded)
    XCTAssertNotNil(editor.failure)
    XCTAssertFalse(editor.canSave(store))
    let full = String(repeating: "0123456789abcdef", count: 32768) + "文件末尾\r\n"
    try await write(full)
    await editor.load(store)
    XCTAssertEqual(editor.text.utf8.count, full.utf8.count)
    XCTAssertTrue(editor.text.hasSuffix("文件末尾\r\n"))
    editor.text = String(repeating: "x", count: RemoteEditor.limit + 1)
    XCTAssertFalse(editor.canSave(store))
    editor.text = ""
    XCTAssertTrue(editor.canSave(store))
    try await store.runtime.call(
      "sftp_remove", ["sessionId": .string(session), "path": .string(path)])
    await editor.save(store)
    XCTAssertEqual(editor.conflict, JSON.null)
    await editor.save(store, mode: .overwrite)
    XCTAssertEqual(editor.conflict, JSON.null)
    XCTAssertTrue(editor.dirty)
    await editor.load(store)
    XCTAssertNotNil(editor.failure)
    XCTAssertEqual(editor.text, "")
    XCTAssertTrue(editor.dirty)
  }

}
