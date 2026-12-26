import XCTest

@testable import BLSWork

@MainActor final class LegacyHistoryTests: XCTestCase {
  func testImportCopiesHistoryWithoutActivatingOldActions() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let record: JSON = .object([
      "id": "original", "serverId": "missing-server", "server": "Old", "draft": "draft",
      "updatedAt": 123,
      "messages": .array([
        .object(["role": "user", "text": "inspect"]),
        .object([
          "role": "assistant", "taskId": "original-task", "text": "beforeafter",
          "interrupted": "startup",
          "parts": .array([
            .object(["kind": "text", "text": "before"]),
            .object(["kind": "step", "stepIndex": 0, "label": "inspect"]),
            .object(["kind": "text", "text": "after"]),
          ]),
        ]),
      ]),
    ])
    try await store.runtime.call("extreme_workspace_sync", ["workspaces": .array([record])])
    let rows = try await store.runtime.call("extreme_workspace_list").list
    let item = LegacyHistory(value: try XCTUnwrap(rows.first))
    try await store.importLegacy(item)
    try await store.importLegacy(item)
    XCTAssertEqual(store.chats.count, 1)
    XCTAssertEqual(store.chat?.title, "inspect")
    XCTAssertNil(store.server)
    XCTAssertEqual(store.chat?.current?.answer, "after")
    XCTAssertEqual(store.chat?.current?.preceding?.first?.text, "before")
    XCTAssertEqual(store.chat?.current?.status, "interrupted")
    XCTAssertEqual(store.chat?.current?.archived, true)
    XCTAssertNotEqual(store.chat?.current?.id, "original-task")
    XCTAssertEqual(store.draft, "draft")
    let copied = try await store.runtime.call("extreme_native_workspace_list").list
    XCTAssertEqual(copied.count, 1)
    let after = try await store.runtime.call("extreme_workspace_list").list
    XCTAssertEqual(after, rows)
    await store.shutdown()
  }
}
