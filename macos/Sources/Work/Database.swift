import SwiftUI

struct QueryResult: Sendable {
  var id = UUID()
  var columns = [String]()
  var rows = [[String]]()
  var note = ""
}
enum WorkDatabase {
  static func profile(
    _ name: String, _ engine: String, _ host: String, _ port: Int, _ user: String,
    _ database: String, _ tls: Bool
  ) -> JSON {
    var args: Args = [
      "id": .string(UUID().uuidString), "name": .string(name), "engine": .string(engine),
      "host": .string(host), "port": .int(Int64(port)), "username": .string(user),
      "default_database": database.isEmpty ? .null : .string(database), "has_password": false,
      "tls_mode": tls ? "verify_identity" : "disabled", "read_only": true,
      "connect_timeout_ms": 10000, "query_timeout_ms": 30000, "created_at": .now,
      "updated_at": .now,
    ]
    if engine == "sqlite" { args["engine_options"] = .object(["path": .string(host)]) }
    if engine == "redis" { args["redis_mode"] = "standalone" }
    return .object(args)
  }
  static func access(_ profile: JSON, _ db: JSON, _ kind: JSON, listen: Bool = false) -> JSON {
    .object([
      "profileId": profile["id"], "revision": profile["updated_at"], "timeoutMs": 30000,
      "grants": .array(listen ? ["read", "listen"] : [kind]), "expected": kind, "database": db,
      "monitoring": .bool(listen),
    ])
  }
  static func read(_ runtime: OpsRuntime, _ profile: JSON, _ sql: String, watch: Bool = false)
    async throws -> QueryResult
  {
    let kind = try await runtime.call("db_chat_query_kind", ["sql": .string(sql)])
    guard kind == "read" else { throw WorkError("此查询入口只允许单条只读语句") }
    let info = try await runtime.call("db_chat_connect", ["profileId": profile["id"]])
    let session = info["session_id"]
    var q: JSON = .null
    do {
      let query = try await runtime.call(
        "db_chat_query_start",
        [
          "sessionId": session, "sql": .string(sql),
          "access": access(profile, info["current_database"], kind, listen: watch),
        ])
      q = query["query_id"]
      var result = QueryResult()
      loop: while true {
        try Task.checkCancellation()
        let next = try await runtime.call("db_query_next", ["queryId": q])
        let b = next["batch"]
        switch b["kind"] {
        case "result_set": result.columns = b["columns"].list.map { $0["name"].text }
        case "rows":
          result.rows += b["rows"].list.map { r in
            r.list.map { cell in
              cell["kind"] == "null"
                ? "NULL" : cell["value"] == .null ? cell["kind"].text : cell["value"].text
            }
          }
        case "error": throw WorkError(b["error"]["message"].text)
        case "finished":
          guard b["state"] == "completed" else { throw WorkError(b["state"].text) }
          result.note =
            "\(result.rows.count) 行 · \(b["elapsed_ms"].text) ms"
            + (b["truncated"].flag ? " · 已截断" : "")
          if !watch {
            let entry: Args = [
              "profile_id": profile["id"], "session_id": session, "sql": .string(sql),
              "succeeded": true, "rows": b["rows"], "elapsed_ms": b["elapsed_ms"],
            ]
            try await runtime.call("db_history_record", ["request": .object(entry)])
          }
          break loop
        default:
          if b == .null && next["state"] == "completed" { break loop }
          if ["failed", "cancelled", "outcome_unknown"].contains(next["state"].text) {
            throw WorkError(next["state"].text)
          }
        }
      }
      try await runtime.call("db_query_release", ["queryId": q])
      try await runtime.call("db_disconnect", ["sessionId": session])
      return result
    } catch {
      if q != .null {
        _ = try? await runtime.call("db_query_cancel", ["queryId": q])
        _ = try? await runtime.call("db_query_release", ["queryId": q])
      }
      _ = try? await runtime.call("db_disconnect", ["sessionId": session])
      throw error
    }
  }
}
struct DatabaseView: View {
  let store: Workspace
  @State var profiles = [JSON]()
  @State var selected = ""
  @State var tab = "查询"
  @State var sql = "SELECT 1"
  @State var db = ""
  @State var result = QueryResult()
  @State var channel = ""
  @State var query: Task<Void, Never>?
  @State var adding = false
  var profile: JSON { profiles.first { $0["id"].text == selected } ?? .null }
  var redis: Bool { profile["engine"] == "redis" }
  var body: some View {
    VStack {
      HStack {
        Picker("数据库", selection: $selected) {
          Text("选择连接").tag("")
          ForEach(profiles.indices, id: \.self) { i in
            Text(profiles[i]["name"].text).tag(profiles[i]["id"].text)
          }
        }.labelsHidden().disabled(store.chat?.database != nil)
        Button("添加", systemImage: "plus") { adding = true }.labelStyle(.iconOnly)
      }
      Picker("", selection: $tab) {
        ForEach(["查询", "对象", "历史", "监听", "连接"], id: \.self) { Text($0) }
      }.labelsHidden().pickerStyle(.segmented)
      if tab == "连接" {
        List(profiles.indices, id: \.self) { i in
          let p = profiles[i]
          Button {
            if let target = store.chat?.database, target.id != p["id"].text {
              store.newDatabaseChat(p)
              return
            }
            selected = p["id"].text
            tab = "查询"
          } label: {
            LabeledContent(p["name"].text, value: p["engine"].text)
          }.buttonStyle(.plain)
        }
      } else if profile == .null {
        ContentUnavailableView("请选择数据库", systemImage: "cylinder.split.1x2")
      } else {
        if tab == "查询" || tab == "监听" {
          if redis {
            TextField(tab == "监听" ? "订阅频道" : "键匹配模式", text: $channel)
          } else {
            TextEditor(text: $sql).font(.body.monospaced()).frame(height: 100)
          }
          HStack {
            if query != nil {
              Button("停止") { stop() }
            } else {
              Button(tab == "监听" ? "开始监听" : "执行查询") { start() }.keyboardShortcut(
                .return, modifiers: [.command, .shift])
            }
            Spacer()
            Button("引用到对话") {
              let sample = ([result.columns] + result.rows.prefix(10)).map {
                $0.joined(separator: "\t")
              }.joined(separator: "\n")
              store.appendDraft("请分析以下只读查询结果。\n" + String(sample.prefix(6000)))
            }.disabled(result.rows.isEmpty || store.chat == nil)
          }
        } else if tab == "对象" {
          HStack {
            TextField("库名，留空列出全部库", text: $db)
            Button("查看") { browse() }
          }
        }
        ResultTable(result: result)
        Text(result.note).foregroundStyle(.secondary).font(.caption)
      }
    }.padding(12).task { await load() }.sheet(isPresented: $adding) {
      ConnectionForm(store: store, done: { Task { await load() } })
    }
    .onChange(of: tab) { _, _ in changed() }.onChange(of: selected) { _, _ in changed() }
    .onChange(of: store.dbSQL[store.selected]) { _, next in
      if let next {
        sql = next
        tab = "查询"
      }
    }
    .onDisappear { stop() }
  }
  func load() async {
    do {
      profiles = try await store.runtime.call("db_profile_list").list
      store.databaseList = profiles
      if let target = store.chat?.database {
        guard profiles.contains(where: { DatabaseTarget($0) == target }) else {
          selected = ""
          throw WorkError("连接已变更，请新建数据库对话。")
        }
        selected = target.id
      } else {
        selected = profiles.first?["id"].text ?? ""
      }
      if let draft = store.dbSQL[store.selected] { sql = draft }
    } catch { store.error = error.localizedDescription }
  }
  func stop() {
    query?.cancel()
    query = nil
  }
  func changed() {
    stop()
    result = QueryResult()
    if tab == "对象" || tab == "历史" { browse() }
  }
  func browse() {
    guard !selected.isEmpty else { return }
    let p = profile
    let pid = p["id"]
    let section = tab
    store.perform {
      var output = QueryResult()
      if section == "历史" {
        let rows = try await store.runtime.call("db_history_list", ["profileId": pid]).list
        output = QueryResult(
          columns: ["SQL", "行数", "耗时 (ms)"],
          rows: rows.map { [$0["sql"].text, $0["rows"].text, $0["elapsed_ms"].text] })
      } else if p["engine"] == "redis" {
        output = try await scan(p)
      } else {
        let rows = try await store.runtime.call(
          db.isEmpty ? "db_metadata_databases" : "db_metadata_tables",
          ["profileId": pid, "database": .string(db)]
        ).list
        output = QueryResult(columns: ["名称"], rows: rows.map { [$0["name"].text] })
      }
      if selected == pid.text && tab == section { result = output }
    }
  }
  func scan(_ p: JSON) async throws -> QueryResult {
    try await store.runtime.call("db_redis_connect", ["profileId": p["id"]])
    let page = try await store.runtime.call(
      "db_redis_scan",
      [
        "profileId": p["id"], "dbIndex": 0, "pattern": .string(channel.isEmpty ? "*" : channel),
        "cursor": 0,
      ])
    return QueryResult(
      columns: ["键", "类型", "TTL (ms)"],
      rows: page["keys"].list.map { [$0["key"].text, $0["kind"].text, $0["ttl_ms"].text] },
      note: "游标 " + page["cursor"].text)
  }
  func start() {
    let p = profile
    let statement = sql
    let watch = tab == "监听"
    query = Task {
      defer { if !Task.isCancelled { query = nil } }
      do {
        if p["engine"] == "redis" {
          if watch {
            try await subscribe(p)
          } else {
            let page = try await scan(p)
            try Task.checkCancellation()
            result = page
          }
        } else {
          repeat {
            let data = try await WorkDatabase.read(store.runtime, p, statement, watch: watch)
            try Task.checkCancellation()
            result = data
            if watch { try await Task.sleep(for: .seconds(10)) }
          } while watch && !Task.isCancelled
        }
      } catch is CancellationError {} catch { store.error = error.localizedDescription }
    }
  }
  func subscribe(_ p: JSON) async throws {
    try await store.runtime.call("db_redis_connect", ["profileId": p["id"]])
    try Task.checkCancellation()
    let stream = store.runtime.bus.stream()
    let id = try await store.runtime.call(
      "db_chat_redis_subscribe",
      [
        "profileId": p["id"], "dbIndex": 0, "channel": .string(channel),
        "access": WorkDatabase.access(p, "0", "listen"),
      ])
    result = QueryResult(columns: ["频道", "消息"])
    for await event in stream {
      if case .named("redis-message", let payload) = event {
        let msg = payload["data"]
        guard msg["subId"] == id else { continue }
        if msg["event"] == "unsubscribed" { break }
        result.rows.append([
          msg["channel"].text,
          Data(base64Encoded: msg["messageBase64"].text).flatMap {
            String(data: $0, encoding: .utf8)
          } ?? msg.text,
        ])
        if result.rows.count > 2000 { result.rows.removeFirst() }
        result.id = UUID()
      }
    }
    try await store.runtime.call("db_redis_unsubscribe", ["subId": id])
  }
}
struct ResultTable: NSViewRepresentable {
  let result: QueryResult
  func makeCoordinator() -> DataSource { DataSource() }
  func makeNSView(context: Context) -> NSScrollView {
    let table = NSTableView()
    table.usesAlternatingRowBackgroundColors = true
    table.dataSource = context.coordinator
    table.delegate = context.coordinator
    let view = NSScrollView()
    view.documentView = table
    view.hasVerticalScroller = true
    view.hasHorizontalScroller = true
    return view
  }
  func updateNSView(_ view: NSScrollView, context: Context) {
    guard let table = view.documentView as? NSTableView, context.coordinator.result.id != result.id
    else { return }
    if context.coordinator.result.columns != result.columns {
      for c in table.tableColumns { table.removeTableColumn(c) }
      for (i, title) in result.columns.enumerated() {
        let column = NSTableColumn(identifier: .init(String(i)))
        column.title = title
        column.width = 155
        table.addTableColumn(column)
      }
    }
    context.coordinator.result = result
    table.reloadData()
  }
  @MainActor final class DataSource: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    var result = QueryResult()
    func numberOfRows(in tableView: NSTableView) -> Int { result.rows.count }
    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
      guard let column, let index = Int(column.identifier.rawValue),
        result.rows[row].indices.contains(index)
      else { return nil }
      let field =
        tableView.makeView(withIdentifier: column.identifier, owner: self) as? NSTextField
        ?? NSTextField(labelWithString: "")
      field.identifier = column.identifier
      field.isSelectable = true
      field.lineBreakMode = .byTruncatingTail
      field.stringValue = result.rows[row][index]
      return field
    }
  }
}
struct ConnectionForm: View {
  let store: Workspace
  let done: () -> Void
  @Environment(\.dismiss) var dismiss
  @State var engine = "sqlite"
  @State var name = ""
  @State var host = ""
  @State var user = ""
  @State var password = ""
  @State var database = ""
  @State var port = 3306
  @State var tls = false
  @State var issue = ""
  var body: some View {
    Form {
      Picker("引擎", selection: $engine) {
        ForEach(["sqlite", "mysql", "postgres", "redis"], id: \.self) { Text($0) }
      }.onChange(of: engine) { _, kind in
        port = kind == "postgres" ? 5432 : kind == "redis" ? 6379 : 3306
        host = ""
        tls = kind == "mysql"
      }
      TextField("连接名称", text: $name)
      if engine == "sqlite" {
        HStack {
          TextField("数据库路径", text: $host)
          Button("选择…") {
            let p = NSOpenPanel()
            if p.runModal() == .OK { host = p.url?.path ?? "" }
          }
        }
      } else {
        TextField("主机", text: $host)
        TextField("端口", value: $port, format: .number.grouping(.never))
        TextField("用户名", text: $user)
        SecureField("密码", text: $password)
        TextField("默认库", text: $database)
        Toggle("TLS 身份验证", isOn: $tls).disabled(engine == "postgres")
        if !tls { Text("此连接未启用 TLS，仅适用于可信网络。").foregroundStyle(.orange) }
      }
      Text(issue).foregroundStyle(.red)
      HStack {
        Button("取消") { dismiss() }
        Button("保存只读连接") {
          Task {
            do {
              let p = WorkDatabase.profile(name, engine, host, port, user, database, tls)
              try await store.runtime.call(
                "db_profile_save",
                [
                  "request": .object([
                    "profile": p, "password": password.isEmpty ? .null : .string(password),
                  ])
                ])
              done()
              dismiss()
            } catch { issue = error.localizedDescription }
          }
        }.disabled(host.isEmpty || name.isEmpty)
      }
    }.padding(24).frame(width: 430)
  }
}
