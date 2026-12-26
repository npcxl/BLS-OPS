import SwiftUI

// Import copies only. New IDs keep deletes, resume, audit and checkpoint
// writes in the native workspace separate from the original tasks.
struct LegacyHistory: Identifiable {
  let value: JSON
  var id: String { value["id"].text }
  var title: String {
    if !value["title"].text.isEmpty { return value["title"].text }
    let text = value["messages"].list.first(where: { $0["role"] == "user" })?["text"].text ?? ""
    return text.isEmpty ? "历史对话" : String(text.prefix(42))
  }
  var endpoint: String { value["server"].text }
  func convert(tasks: [JSON], profiles: [JSON], servers: [Server]) -> ExtremeWorkspace {
    let dbID = value["databaseProfileId"].text
    let serverID = value["serverId"].text
    let profile = profiles.first(where: {
      $0["id"].text == dbID && $0["engine"] == value["databaseEngine"]
    })
    let server = servers.first(where: { $0.id == serverID })
    var copy = ExtremeWorkspace(title: title, serverId: "unlinked-" + UUID().uuidString)
    copy.legacyID = id
    if !dbID.isEmpty {
      if let profile {
        copy.database = DatabaseTarget(profile)
        copy.serverId = "database-" + dbID
      }
    } else if let server {
      copy.serverId = server.id
    }
    copy.draft = value["draft"].text
    if let t = Int64(value["updatedAt"].text) { copy.updatedAt = t }
    for message in value["messages"].list {
      let role = message["role"].text
      let stamp = Int64(message["createdAt"].text)
      if role == "user" {
        let files = message["attachmentSnapshot"].list.map { $0["name"].text }.filter {
          !$0.isEmpty
        }
        copy.turns.append(
          Turn(
            prompt: message["text"].text, status: "interrupted", started: stamp, archived: true,
            filenames: files))
        continue
      }
      guard role == "assistant" else { continue }
      var turn = copy.turns.popLast() ?? Turn(prompt: "", archived: true)
      let record = tasks.first(where: {
        $0["id"] == message["taskId"] && $0["workspaceId"].text == id
          && $0["serverId"].text == serverID
      })
      let saved =
        record.flatMap {
          try? JSONDecoder().decode(JSON.self, from: Data($0["planJson"].text.utf8))
        }?.list ?? []
      let status =
        message["interrupted"].text.isEmpty
        ? record?["status"].text ?? "success" : message["interrupted"].text
      turn.status =
        ["success", "failed", "cancelled"].contains(status) && !message["awaitingReply"].flag
        ? status : "interrupted"
      turn.finished = stamp
      if !message["model"].text.isEmpty { turn.model = message["model"].text }
      var prose = ""
      for part in message["parts"].list {
        switch part["kind"].text {
        case "text", "note": prose += part["text"].text
        case "plan": turn.plan = part["plan"]
        case "service-list": turn.upsertServiceList(part["list"], historical: true)
        case "question":
          let answer = part["answer"]
          let selected = answer["selected"].list
          let labels = part["question"]["options"].list.filter { selected.contains($0["id"]) }.map {
            $0["label"].text
          }
          let detail = (labels + [answer["custom"].text]).filter { !$0.isEmpty }.joined(
            separator: "、")
          let note = TurnNote(
            kind: "answer", title: part["question"]["question"].text,
            detail: detail.isEmpty ? "未回答" : detail, position: turn.steps.count)
          turn.notes = (turn.notes ?? []) + [note]
        case "step":
          let index = Int(part["stepIndex"].text) ?? -1
          let n = turn.steps.count
          if !prose.isEmpty {
            turn.preceding = (turn.preceding ?? []) + [StepText(before: n, text: prose)]
            prose = ""
          }
          var step = (saved.indices.contains(index) ? saved[index] : part["databaseStep"]).object
          step["index"] = .int(Int64(n))
          step["summary"] = step["title"] ?? part["label"]
          step["tool"] = step["sourceTool"] ?? "历史操作"
          if part["denied"].flag {
            step["category"] = "denied"
            step["state"] = "skipped"
          }
          if step["state"] == nil
            || ["running", "waiting", "pending"].contains(step["state"]?.text ?? "")
          {
            step["state"] = "未核实"
          }
          step["stale"] = true
          for field in [
            "childRun", "childId", "script", "params", "changeId", "sessionId", "rollback",
          ] { step[field] = nil }
          turn.steps.append(.object(step))
        default: break
        }
      }
      let body = message["text"].text
      let prefix = (turn.preceding ?? []).map(\.text).joined()
      if body.hasPrefix(prefix) && !body.isEmpty {
        prose = String(body.dropFirst(prefix.count))
      } else if !body.isEmpty && prose.isEmpty {
        prose = body
      }
      if !prose.isEmpty { turn.answer += (turn.answer.isEmpty ? "" : "\n") + prose }
      copy.turns.append(turn)
    }
    return copy
  }
}
extension Workspace {
  func importLegacy(_ source: LegacyHistory) async throws {
    guard !source.id.isEmpty, !source.value["messages"].list.isEmpty else {
      throw WorkError("记录没有可导入的消息。")
    }
    if let existing = chats.first(where: { $0.legacyID == source.id }) {
      choose(existing.id)
      return
    }
    let tasks = try await runtime.call(
      "extreme_task_list", ["workspaceId": .string(source.id), "limit": 500]
    ).list
    let row = source.convert(tasks: tasks, profiles: databaseList, servers: servers)
    guard !row.turns.isEmpty else { throw WorkError("记录格式无法识别。") }
    let args: Args = ["id": .string(row.id), "payload": try .encode(row)]
    try await runtime.call("extreme_native_workspace", args)
    chats.insert(row, at: 0)
    choose(row.id)
  }
}

struct LegacyHistoryView: View {
  let store: Workspace
  @Environment(\.dismiss) var dismiss
  @State var sources = [LegacyHistory]()
  @State var query = ""
  @State var selected = Set<String>()
  @State var busy = true
  @State var issue = ""
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("导入旧版 Work 对话").font(.title2.bold())
      Text("复制本机历史消息、草稿、计划和可用的操作记录。旧任务不会重新运行。未匹配到原连接的对话仅供查阅。").foregroundStyle(.secondary)
      WorkSearchField("搜索对话或服务器", text: $query)
      List(selection: $selected) {
        ForEach(
          sources.filter {
            query.isEmpty || ($0.title + " " + $0.endpoint).localizedCaseInsensitiveContains(query)
          }
        ) { source in
          HStack {
            VStack(alignment: .leading) {
              Text(source.title).lineLimit(1)
              Text(source.endpoint).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if store.chats.contains(where: { $0.legacyID == source.id }) {
              Text("已导入").foregroundStyle(.secondary)
            }
            Text("\(source.value["messages"].list.count) 条消息").monospacedDigit()
          }.tag(source.id)
        }
      }.overlay {
        if busy {
          ProgressView()
        } else if sources.isEmpty {
          ContentUnavailableView("没有可导入的旧版对话", systemImage: "clock")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }.disabled(busy)
      if !issue.isEmpty { WorkIssue(issue) }
      HStack {
        Button("全选") {
          selected = Set(
            sources.filter {
              query.isEmpty
                || ($0.title + " " + $0.endpoint).localizedCaseInsensitiveContains(query)
            }.map(\.id))
        }
        Spacer()
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("导入或打开（\(selected.count)）") {
          busy = true
          Task {
            defer { busy = false }
            do {
              for item in sources.reversed() where selected.contains(item.id) {
                try await store.importLegacy(item)
              }
              dismiss()
            } catch { issue = error.localizedDescription }
          }
        }.keyboardShortcut(.defaultAction).disabled(selected.isEmpty)
      }.disabled(busy)
    }.padding(20).frame(width: 570, height: 460).interactiveDismissDisabled(busy)
      .task {
        defer { busy = false }
        do {
          sources = try await store.runtime.call("extreme_workspace_list").list.filter {
            !$0["id"].text.isEmpty && !$0["messages"].list.isEmpty
          }.map(LegacyHistory.init)
        } catch { issue = error.localizedDescription }
      }
  }
}
