import SwiftUI

struct DatabaseTarget: Codable, Sendable, Equatable {
  let id, name, engine: String
  let revision: JSON
  init(_ profile: JSON) {
    id = profile["id"].text
    name = profile["name"].text
    engine = profile["engine"].text
    revision = profile["updated_at"]
  }
}

struct DatabaseProposal: Sendable {
  let id = UUID().uuidString
  let target: DatabaseTarget
  let kind, command: String
  var title: String {
    ["sql": "执行只读查询", "tables": "查看表列表", "databases": "查看数据库", "redis_scan": "扫描 Redis 键"][kind]
      ?? kind
  }
  var card: JSON {
    .object([
      "callId": .string(id), "risk": "read", "tool": "database",
      "summary": .string(title + " · " + target.name),
      "impact": "本次结果只在本机展示。需要模型分析时，请手动选择引用。", "command": .string(command),
      "target": .string(target.name), "cwd": .string(target.engine.uppercased()), "deadline": 0,
    ])
  }
  static func parse(_ response: String, target: DatabaseTarget) throws -> (
    String, DatabaseProposal?
  ) {
    let raw = response.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !raw.contains("DATABASE_RESULT:"), !raw.contains("<tool_call") else {
      throw WorkError("模型返回了无法验证的执行结果，请重新提问。")
    }
    let lines = raw.components(separatedBy: "\n")
    guard let last = lines.last, last.hasPrefix("{"), last.contains("\"tool\"") else {
      guard !raw.contains("\"tool\"") else { throw WorkError("模型的查询请求格式不完整，未执行任何操作。") }
      return (raw, nil)
    }
    let body = lines.dropLast().joined(separator: "\n")
    guard !body.contains("\"tool\""),
      let data = try? JSONDecoder().decode(JSON.self, from: Data(last.utf8))
    else { throw WorkError("请求包含多个操作或格式有误，未执行。") }
    let kind = data["tool"].text
    let cmd: String
    switch kind {
    case "sql" where target.engine != "redis": cmd = data["sql"].text
    case "databases" where target.engine != "redis": cmd = "列出当前连接的数据库"
    case "tables" where target.engine != "redis": cmd = data["database"].text
    case "redis_scan" where target.engine == "redis": cmd = data["pattern"].text
    default: throw WorkError("此连接不支持该操作。")
    }
    guard !cmd.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw WorkError("缺少查询内容。")
    }
    return (body, DatabaseProposal(target: target, kind: kind, command: cmd))
  }
}

extension Workspace {
  func newDatabaseChat(_ profile: JSON) {
    let target = DatabaseTarget(profile)
    let row = ExtremeWorkspace(title: "新聊天", serverId: "database-" + target.id, database: target)
    chats.insert(row, at: 0)
    choose(row.id)
    save(row.id)
    creating = false
    inspect(.database)
  }
  func receiveDatabase(_ data: JSON) {
    let task = data["taskId"].text
    guard let i = chats.firstIndex(where: { $0.database != nil && $0.current?.id == task }),
      var turn = chats[i].current, turn.status == "running", dbPending[task] == nil,
      var buffer = dbStreams[task]
    else { return }
    buffer += data["delta"].text
    dbStreams[task] = buffer
    // Render complete prose lines only. A partial tool object must not leak.
    turn.answer = buffer.components(separatedBy: "\n").dropLast().prefix(while: {
      !$0.contains("{") && !$0.contains("<") && !$0.contains("DATABASE_RESULT")
    }).joined(separator: "\n")
    chats[i].turns[chats[i].turns.count - 1] = turn
  }
  func startDatabase(
    _ row: ExtremeWorkspace, target: DatabaseTarget, input: String, queued: String?, fromDraft: Bool
  ) {
    guard !provider.isEmpty else {
      deliveryFailure(row.id, queued, "请先选择模型。")
      return
    }
    let choice = choiceFor(row)
    let turn = Turn(
      prompt: input, model: choice.model, started: Int64(Date().timeIntervalSince1970 * 1000))
    let example =
      target.engine == "redis"
      ? #"{"tool":"redis_scan","pattern":"*"}"#
      : #"{"tool":"sql","sql":"SELECT 1"} 或 {"tool":"databases"} 或 {"tool":"tables","database":"库名"}"#
    let prompt =
      "你是 \(target.engine) 只读数据库助手。只在用户要求操作时，在说明后另起最后一行给出一个 JSON，格式为 " + example
      + "。不要使用围栏包裹 JSON，不得编造结果。查询要经用户审批。输出偏好为" + (row.preference ?? "自动") + "。"
    var messages: [JSON] = [.object(["role": "system", "content": .string(prompt)])]
    for prior in row.turns.suffix(16) where prior.status == "success" {
      messages += [
        .object(["role": "user", "content": .string(prior.prompt)]),
        .object(["role": "assistant", "content": .string(prior.answer)]),
      ]
    }
    messages.append(.object(["role": "user", "content": .string(input)]))
    let args: Args = [
      "taskId": .string(turn.id), "providerId": .string(choice.provider),
      "model": .string(choice.model),
      "messages": .array(messages), "effort": .string(choice.effort),
    ]
    edit(row.id) {
      if $0.turns.isEmpty && $0.title == "新聊天" { $0.title = String(input.prefix(32)) }
      $0.turns.append(turn)
      if fromDraft { $0.draft = "" }
    }
    accepted(row.id, queued)
    dbStreams[turn.id] = ""
    dbTasks[turn.id] = Task {
      defer {
        dbTasks[turn.id] = nil
        dbStreams[turn.id] = nil
      }
      do {
        let response = try await runtime.call("ai_chat_stream", args)
        try Task.checkCancellation()
        let (body, proposal) = try DatabaseProposal.parse(response["content"].text, target: target)
        if let proposal {
          if proposal.kind == "sql" {
            guard
              try await runtime.call("db_chat_query_kind", ["sql": .string(proposal.command)])
                == "read"
            else { throw WorkError("已阻止非只读操作。") }
          }
          try Task.checkCancellation()
          presentDatabase(row.id, task: turn.id, proposal: proposal, body: body)
        } else {
          finishDatabase(row.id, task: turn.id, status: "success", answer: body)
        }
      } catch {
        if !Task.isCancelled {
          finishDatabase(
            row.id, task: turn.id, status: "failed", answer: error.localizedDescription)
        }
      }
    }
  }
  func presentDatabase(_ id: String, task: String, proposal: DatabaseProposal, body: String) {
    guard let row = chats.first(where: { $0.id == id }), row.current?.id == task,
      row.current?.status == "running", row.database == proposal.target
    else { return }
    dbPending[task] = proposal
    snapshots[task] = AgentSnapshot(
      taskId: task, status: "waiting", content: body, cwd: "", server: proposal.target.name,
      sessionId: "",
      updatedAt: Int64(Date().timeIntervalSince1970 * 1000), error: nil, steps: [],
      pendingApproval: proposal.card, pendingQuestion: nil, plan: nil, context: nil,
      serviceLists: nil, outcome: nil, model: row.current?.model, runtimePhase: "waiting")
    edit(id) { c in
      let n = c.turns.count - 1
      c.turns[n].status = "waiting"
      c.turns[n].answer = body
    }
    if selected != id || !NSApp.isActive { notify(row.title, workspace: id) }
  }
  func decideDatabase(_ row: ExtremeWorkspace, task: String, method: String, args: Args) {
    if method == "cancel" {
      dbTasks[task]?.cancel()
      if dbStreams[task] != nil {
        Task { _ = try? await runtime.call("ai_chat_cancel", ["taskId": .string(task)]) }
      }
      finishDatabase(row.id, task: task, status: "cancelled", answer: "已停止")
      return
    }
    guard let proposal = dbPending[task], args["callId"] == .string(proposal.id),
      proposal.target == row.database
    else { return }
    let approved = args["allow"]?.flag == true
    record(task, "approve", approved ? "已允许本次操作" : "已拒绝本次操作", proposal.title)
    if !approved {
      finishDatabase(row.id, task: task, status: "success", answer: "已拒绝，未执行查询。")
      return
    }
    snapshots[task] = nil
    dbPending[task] = nil
    let command = proposal.command
    edit(row.id) { c in
      let n = c.turns.count - 1
      c.turns[n].status = "running"
      c.turns[n].steps = [
        .object([
          "tool": "database", "summary": .string(proposal.title), "command": .string(command),
          "state": "running",
        ])
      ]
    }
    dbTasks[task] = Task {
      defer { dbTasks[task] = nil }
      do {
        let profiles = try await runtime.call("db_profile_list").list
        guard let p = profiles.first(where: { DatabaseTarget($0) == proposal.target }) else {
          throw WorkError("数据库连接已变更，请重新选择。")
        }
        try Task.checkCancellation()
        let result: QueryResult
        switch proposal.kind {
        case "sql": result = try await WorkDatabase.read(runtime, p, command)
        case "redis_scan":
          try await runtime.call("db_redis_connect", ["profileId": p["id"]])
          try Task.checkCancellation()
          let page = try await runtime.call(
            "db_redis_scan",
            ["profileId": p["id"], "dbIndex": 0, "pattern": .string(command), "cursor": 0])
          result = QueryResult(
            columns: ["键", "类型", "TTL (ms)"],
            rows: page["keys"].list.map { [$0["key"].text, $0["kind"].text, $0["ttl_ms"].text] },
            note: "游标 " + page["cursor"].text)
        default:
          let rows = try await runtime.call(
            proposal.kind == "databases" ? "db_metadata_databases" : "db_metadata_tables",
            ["profileId": p["id"], "database": .string(command)]
          ).list
          result = QueryResult(
            columns: ["名称"], rows: rows.map { [$0["name"].text] }, note: "\(rows.count) 项")
        }
        try Task.checkCancellation()
        dbReplies[task] = result
        finishDatabase(
          row.id, task: task, status: "success", answer: "已完成只读查询，返回 \(result.rows.count) 行。")
      } catch {
        if !Task.isCancelled {
          finishDatabase(row.id, task: task, status: "failed", answer: error.localizedDescription)
        }
      }
    }
  }
  func finishDatabase(_ id: String, task: String, status: String, answer: String) {
    guard let row = chats.first(where: { $0.id == id }), row.current?.id == task,
      row.current?.active == true
    else { return }
    dbPending[task] = nil
    snapshots[task] = nil
    edit(id) { c in
      let i = c.turns.count - 1
      c.turns[i].status = status
      c.turns[i].finished = Int64(Date().timeIntervalSince1970 * 1000)
      c.turns[i].answer = answer
      if let step = c.turns[i].steps.last {
        var data = step.object
        data["state"] = .string(status)
        c.turns[i].steps = [.object(data)]
      }
    }
    if id != selected { unread.insert(id) }
    if status == "success" { advance(id) } else { autoQueue.remove(id) }
  }
}
struct QueryResultCard: View {
  let store: Workspace
  let result: QueryResult
  var body: some View {
    GroupBox {
      VStack {
        HStack {
          Label(result.note, systemImage: "tablecells").font(.headline)
          Spacer()
          Button("引用到对话") {
            let text = ([result.columns] + result.rows.prefix(10)).map {
              $0.joined(separator: "\t")
            }.joined(separator: "\n")
            store.appendDraft("请分析以下只读查询结果。\n" + String(text.prefix(6000)))
            store.review = nil
          }
        }
        ResultTable(result: result).frame(height: 155)
      }.padding(6)
    }
  }
}
