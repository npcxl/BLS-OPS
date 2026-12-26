import XCTest

@testable import BLSWork

@MainActor final class DatabaseGrantTests: XCTestCase {
  func testReviewedMutationsAndRevocation() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let store = Workspace()
    await store.open(at: dir)
    let file = dir.appending(path: "local.sqlite")
    try FileManager.default.copyItem(at: dir.appending(path: "ops-workbench.sqlite3"), to: file)
    let raw = WorkDatabase.profile(
      "Temporary", "sqlite", file.path, 0, "", "", false, readOnly: false)
    let profile = try await store.runtime.call(
      "db_profile_save", ["request": .object(["profile": raw])])
    store.newDatabaseChat(profile)
    let id = store.selected
    let target = try XCTUnwrap(store.chat?.database)
    let statements = [
      ("create", "CREATE TABLE sample (id INTEGER PRIMARY KEY, amount INTEGER)"),
      ("create", "INSERT INTO sample VALUES (1, 42)"),
      ("change", "UPDATE sample SET amount = 7 WHERE id = 1"),
      ("delete", "DELETE FROM sample WHERE id = 1"),
    ]
    for (access, sql) in statements {
      let kind = try await store.runtime.call("db_chat_query_kind", ["sql": .string(sql)])
      XCTAssertEqual(kind.text, access)
      let item = DatabaseProposal(target: target, kind: "sql", command: sql, access: access)
      let turn = Turn(prompt: "operation")
      store.edit(id) { $0.turns.append(turn) }
      store.presentDatabase(id, task: turn.id, proposal: item, body: "")
      let decision: Args = ["callId": .string(item.id), "allow": true]
      store.decide("approve", decision)
      XCTAssertTrue(store.pending)
      XCTAssertNotNil(store.cardFailures[turn.id])
      store.dbGrants[id] = [access]
      var confirmed = decision
      if access == "delete" {
        store.decide("approve", decision)
        XCTAssertTrue(store.pending)
        confirmed["deleteConfirmation"] = "Wrong name"
        store.decide("approve", confirmed)
        XCTAssertTrue(store.pending)
        let current = try await WorkDatabase.read(
          store.runtime, profile, "SELECT amount FROM sample")
        XCTAssertEqual(current.rows, [["7"]])
        confirmed["deleteConfirmation"] = "Temporary"
      }
      store.decide("approve", confirmed)
      await store.dbTasks[turn.id]?.value
      XCTAssertEqual(store.chat?.current?.status, "success", store.chat?.current?.answer ?? "")
      XCTAssertNil(store.cardFailures[turn.id])
      store.dbGrants[id] = nil
    }
    let remaining = try await WorkDatabase.read(
      store.runtime, profile, "SELECT count(*) FROM sample")
    XCTAssertEqual(remaining.rows, [["0"]])
    let item = DatabaseProposal(
      target: target, kind: "schema", command: "main · sample", database: "main", table: "sample")
    let last = Turn(prompt: "columns")
    store.edit(id) { $0.turns.append(last) }
    store.presentDatabase(id, task: last.id, proposal: item, body: "")
    store.decide("approve", ["callId": .string(item.id), "allow": true])
    await store.dbTasks[last.id]?.value
    XCTAssertEqual(
      store.dbReplies[last.id]?.rows.map { $0.first ?? "" }, ["id", "amount"],
      store.chat?.current?.answer ?? "")
    await store.shutdown()
  }
}

extension DatabaseGrantTests {
  func testExportEscapingAndReplace() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let url = dir.appending(path: "results.csv")
    let result = QueryResult(
      columns: ["name", "value"], rows: [["a\"b,\nc", "=A1"], ["sample", "-7"]])
    try Data("previous".utf8).write(to: url)
    try await TableCSV.export(result, to: url) { _ in }
    let content = try String(contentsOf: url, encoding: .utf8)
    XCTAssertTrue(content.contains("\"a\"\"b,\nc\",\"'=A1\""))
    XCTAssertTrue(content.contains("\"sample\",\"-7\""))
  }
  func testComposeNeedsAllServicesAndHealthChecks() throws {
    let expected: Set<String> = ["web", "api"]
    for text in [
      "", "web running healthy", "web running unhealthy\napi running", "web exited 1\napi running",
    ] {
      XCTAssertThrowsError(try ComposeReview.verify(text, expected: expected))
    }
    XCTAssertNoThrow(
      try ComposeReview.verify("web running healthy\napi running", expected: expected))
    XCTAssertEqual(ComposeReview.quote("a'b"), "'a'\\''b'")
  }
}
