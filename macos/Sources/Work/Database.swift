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
    _ database: String, _ tls: Bool, readOnly: Bool = true
  ) -> JSON {
    var args: Args = [
      "id": .string(UUID().uuidString), "name": .string(name), "engine": .string(engine),
      "host": .string(host), "port": .int(Int64(port)), "username": .string(user),
      "default_database": database.isEmpty ? .null : .string(database), "has_password": false,
      "tls_mode": tls ? "verify_identity" : "disabled", "read_only": .bool(readOnly),
      "connect_timeout_ms": 10000, "query_timeout_ms": 30000, "created_at": .now,
      "updated_at": .now,
    ]
    if engine == "sqlite" { args["engine_options"] = .object(["path": .string(host)]) }
    if engine == "redis" { args["redis_mode"] = "standalone" }
    return .object(args)
  }
  static func access(
    _ profile: JSON, _ db: JSON, _ kind: JSON, listen: Bool = false, confirmation: String? = nil
  ) -> JSON {
    .object([
      "profileId": profile["id"], "revision": profile["updated_at"], "timeoutMs": 30000,
      "grants": .array(listen ? ["read", "listen"] : [kind]), "expected": kind, "database": db,
      "monitoring": .bool(listen), "deleteConfirmation": confirmation.map(JSON.string) ?? .null,
    ])
  }
  static func read(_ runtime: OpsRuntime, _ profile: JSON, _ sql: String, watch: Bool = false)
    async throws -> QueryResult
  {
    try await execute(runtime, profile, sql, expected: "read", watch: watch)
  }
  static func execute(
    _ runtime: OpsRuntime, _ profile: JSON, _ sql: String, expected: String, watch: Bool = false,
    confirmation: String? = nil
  ) async throws -> QueryResult {
    let kind = try await runtime.call("db_chat_query_kind", ["sql": .string(sql)])
    if expected == "read" && kind != "read" { throw WorkError("此查询入口只允许单条只读语句。") }
    guard kind.text == expected, kind == "read" || (!watch && profile["read_only"] == false),
      kind != "delete" || (confirmation != nil && confirmation == profile["name"].text)
    else { throw WorkError("语句类型、连接权限或删除确认与审批不符。") }
    try Task.checkCancellation()
    let info = try await runtime.call("db_chat_connect", ["profileId": profile["id"]])
    let session = info["session_id"]
    var q: JSON = .null
    do {
      try Task.checkCancellation()
      let query = try await runtime.call(
        "db_chat_query_start",
        [
          "sessionId": session, "sql": .string(sql),
          "access": access(
            profile, info["current_database"], kind, listen: watch, confirmation: confirmation),
        ])
      q = query["query_id"]
      var result = QueryResult()
      var affected = 0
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
        case "result_set_end": affected += Int(b["affected_rows"].text) ?? 0
        case "error": throw WorkError(b["error"]["message"].text)
        case "finished":
          guard b["state"] == "completed" else { throw WorkError(b["state"].text) }
          result.note =
            (kind == "read" ? "\(result.rows.count) 行" : "操作成功，影响 \(affected) 行")
            + " · \(b["elapsed_ms"].text) ms"
            + (b["truncated"].flag ? " · 已截断" : "")
          if !watch {
            let entry: Args = [
              "profile_id": profile["id"], "session_id": session, "sql": .string(sql),
              "succeeded": true, "rows": b["rows"], "elapsed_ms": b["elapsed_ms"],
            ]
            do { try await runtime.call("db_history_record", ["request": .object(entry)]) } catch {
              result.note += " · 历史保存失败，勿重复执行"
            }
          }
          break loop
        default:
          if b == .null && next["state"] == "completed" { break loop }
          if ["failed", "cancelled", "outcome_unknown"].contains(next["state"].text) {
            throw WorkError(next["state"].text)
          }
        }
      }
      _ = try? await runtime.call("db_query_release", ["queryId": q])
      _ = try? await runtime.call("db_disconnect", ["sessionId": session])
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
        Button("添加", systemImage: "plus") { adding = true }.labelStyle(.iconOnly).help("添加数据库连接")
      }
      Picker("数据库视图", selection: $tab) {
        ForEach(["查询", "对象", "历史", "监听", "连接"], id: \.self) { Text($0) }
      }.pickerStyle(.menu).fixedSize().frame(maxWidth: .infinity, alignment: .leading)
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
        ContentUnavailableView {
          Label(
            profiles.isEmpty ? "尚未添加数据库连接" : "请选择数据库",
            systemImage: "cylinder.split.1x2"
          )
        } description: {
          if profiles.isEmpty {
            Text("添加一个数据库连接即可查看对象或执行只读查询")
          }
        } actions: {
          if profiles.isEmpty {
            Button("添加数据库连接") { adding = true }
              .buttonStyle(.borderedProminent)
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        if tab == "查询" || tab == "监听" {
          if redis {
            TextField(tab == "监听" ? "订阅频道" : "键匹配模式", text: $channel)
              .textFieldStyle(.roundedBorder)
              .multilineTextAlignment(.leading)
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
              store.reference(TextReference(kind: "命令输出", text: String(sample.prefix(6000))))
            }.disabled(result.rows.isEmpty || store.chat == nil)
          }
        } else if tab == "对象" {
          HStack {
            TextField("库名，留空列出全部库", text: $db)
              .textFieldStyle(.roundedBorder)
              .multilineTextAlignment(.leading)
            Button("查看") { browse() }
          }
        }
        ResultTable(
          result: result,
          activate: { row in
            guard let first = row.first else { return }
            if tab == "历史" {
              sql = first
              tab = "查询"
            } else if tab == "对象" && !redis && result.columns == ["名称"] {
              if db.isEmpty {
                db = first
                browse()
              } else {
                schema(table: first)
              }
            }
          })
        .overlay {
          if result.columns.isEmpty && result.rows.isEmpty {
            let emptyTitle =
              tab == "历史"
              ? "暂无查询历史"
              : (tab == "对象" ? "暂无对象列表" : (tab == "监听" ? "开始监听后在此显示实时消息" : "执行查询后在此显示结果"))
            ContentUnavailableView(
              emptyTitle,
              systemImage: tab == "历史" ? "clock" : (tab == "对象" ? "tablecells" : "tablecells.badge.ellipsis")
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
          }
        }
        HStack {
          Text(result.note.isEmpty ? "\(result.rows.count) 行" : result.note).foregroundStyle(
            .secondary
          ).font(.caption)
          Spacer()
          CSVExportButton(result: result)
        }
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
    .onChange(of: store.dbLastQuery[store.selected]?.1.id) { _, _ in
      if tab == "查询", query == nil, let latest = store.dbLastQuery[store.selected],
        sql == "SELECT 1" || sql == latest.0
      {
        sql = latest.0
        result = latest.1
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
      if let draft = store.dbSQL[store.selected] {
        sql = draft
      } else if let latest = store.dbLastQuery[store.selected] {
        sql = latest.0
        result = latest.1
      }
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
    if tab == "查询", store.chat?.database?.id == selected,
      let latest = store.dbLastQuery[store.selected], latest.0 == sql
    {
      result = latest.1
    }
  }
  func schema(table: String) {
    let pid = selected
    let database = db
    store.perform {
      let meta = try await store.runtime.call(
        "db_metadata_table",
        ["profileId": .string(pid), "database": .string(database), "table": .string(table)])
      guard selected == pid, tab == "对象", db == database else { return }
      result = QueryResult(
        columns: ["字段", "类型", "主键", "可空"],
        rows: meta["columns"].list.map {
          [
            $0["name"].text, $0["column_type"].text, $0["primary_key"].flag ? "是" : "否",
            $0["nullable"].flag ? "是" : "否",
          ]
        }, note: table + " · 点击查看返回表列表")
    }
  }
  func browse() {
    guard !selected.isEmpty else { return }
    let p = profile
    let pid = p["id"]
    let database = db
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
          database.isEmpty ? "db_metadata_databases" : "db_metadata_tables",
          ["profileId": pid, "database": .string(database)]
        ).list
        output = QueryResult(columns: ["名称"], rows: rows.map { [$0["name"].text] })
      }
      if selected == pid.text && tab == section && db == database { result = output }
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
  @State var readOnly = true
  @State var busy = false
  @State var latency: String?
  @State var issue = ""
  var body: some View {
    Form {
      Picker("引擎", selection: $engine) {
        ForEach(["sqlite", "mysql", "postgres", "redis"], id: \.self) { Text($0) }
      }.onChange(of: engine) { _, kind in
        port = kind == "postgres" ? 5432 : kind == "redis" ? 6379 : 3306
        host = ""
        readOnly = true
        tls = kind == "mysql"
      }
      WorkFormField("连接名称", text: $name)
      if engine == "sqlite" {
        LabeledContent("数据库路径") {
          HStack(spacing: 6) {
            TextField("数据库路径", text: $host)
              .labelsHidden()
              .textFieldStyle(.roundedBorder)
              .multilineTextAlignment(.leading)
              .frame(maxWidth: 200, alignment: .leading)
            Button("选择…") {
              let p = NSOpenPanel()
              if p.runModal() == .OK, let url = p.url {
                host = url.path
                if name.isEmpty { name = url.deletingPathExtension().lastPathComponent }
              }
            }
          }
        }
      } else {
        WorkFormField("主机", text: $host)
        WorkFormNumberField("端口", value: $port)
        WorkFormField("用户名", text: $user)
        WorkFormSecureField("密码", text: $password)
        WorkFormField("默认库", text: $database)
        Toggle("TLS 身份验证", isOn: $tls).disabled(engine == "postgres")
        if !tls { Text("此连接未启用 TLS，仅适用于可信网络。").foregroundStyle(.orange) }
      }
      if engine != "redis" {
        Toggle("限制为只读连接", isOn: $readOnly)
        if !readOnly { Text("新增、修改、删除与维护需要在对话中单独开启权限，每次执行前仍会请求确认。").foregroundStyle(.orange) }
      }
      if let latency { Label(latency, systemImage: "checkmark.circle").foregroundStyle(.green) }
      WorkIssue(issue).textSelection(.enabled)
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        if busy { ProgressView().controlSize(.small) }
        Spacer()
        Button("测试连接") { submit(save: false) }.disabled(host.isEmpty || name.isEmpty)
        Button(readOnly ? "保存只读连接" : "保存可写连接") { submit(save: true) }.disabled(
          host.isEmpty || name.isEmpty)
      }
    }.padding(24).frame(width: 470).disabled(busy).interactiveDismissDisabled(busy)
      .onChange(of: [
        host, String(port), user, database, engine, String(tls), String(readOnly), password,
      ]) { latency = nil }
  }
  func submit(save: Bool) {
    busy = true
    latency = nil
    issue = ""
    Task {
      defer { busy = false }
      do {
        let profile = WorkDatabase.profile(
          name, engine, host, port, user, database, tls, readOnly: readOnly)
        let request: JSON = .object([
          "profile": profile, "password": password.isEmpty ? .null : .string(password),
        ])
        let reply = try await store.runtime.call(
          save ? "db_profile_save" : "db_test_connection", ["request": request])
        if save {
          done()
          dismiss()
        } else if reply["ok"].flag {
          latency = "连接成功 · " + reply["latency_ms"].text + " ms"
        } else {
          issue =
            reply["error"]["message"].text.isEmpty ? "无法连接数据库" : reply["error"]["message"].text
        }
      } catch { issue = error.localizedDescription }
    }
  }
}
