import SwiftUI

struct Management: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        Button("返回对话", systemImage: "chevron.left") { store.page = .chat }
          .labelStyle(.iconOnly).help("返回对话").keyboardShortcut("[", modifiers: .command)
        Label(store.page.rawValue, systemImage: store.page.symbol).font(.title2.weight(.semibold))
        Spacer()
        Button("刷新", systemImage: "arrow.clockwise") { store.perform { try await store.refresh() } }
          .labelStyle(.iconOnly)
      }.padding(22)
      switch store.page {
      case .memory: Memories(store: store)
      case .permissions: Permissions(store: store)
      case .mcp: Connections(store: store)
      case .automation: Automations(store: store)
      case .security: SecurityView(store: store)
      case .chat: EmptyView()
      }
    }
  }
}
struct Memories: View {
  let store: Workspace
  @State var layer = "全局"
  @State var sid = ""
  @State var issue = ""
  @State var memories = [ExtremeMemory]()
  @State var draft = ExtremeMemory()
  @State var deleting: ExtremeMemory?
  var entries: [ExtremeMemory] {
    memories.filter { m in
      if layer == "自动经验" { return m.source.hasPrefix("observed:") }
      if m.source.hasPrefix("observed:") { return false }
      return layer == "全局" ? m.scope == "global" : m.serverId == sid
    }
  }
  var body: some View {
    Form {
      Picker("范围", selection: $layer) { ForEach(["全局", "指定服务器", "自动经验"], id: \.self) { Text($0) } }
        .pickerStyle(.segmented)
        .onChange(of: layer) { _, _ in
          draft = ExtremeMemory()
          issue = ""
        }
      if layer == "指定服务器" {
        Picker("服务器", selection: $sid) { ForEach(store.servers) { s in Text(s.name).tag(s.id) } }
          .onChange(of: sid) { _, _ in draft = ExtremeMemory() }
      }
      if layer != "自动经验" || entries.contains(where: { $0.id == draft.id }) {
        TextField("标题", text: $draft.title)
        TextField("记忆内容", text: $draft.content, axis: .vertical).lineLimit(3...9)
        HStack {
          Button("保存") {
            var value = draft
            if layer != "自动经验" {
              value.scope = layer == "全局" ? "global" : "server"
              value.serverId = layer == "全局" ? nil : sid
            }
            value.updatedAt = Int64(Date.now.timeIntervalSince1970 * 1000)
            store.perform {
              do {
                try await store.runtime.call("extreme_memory_save", ["memory": try .encode(value)])
                draft = ExtremeMemory()
                issue = ""
                try await load()
              } catch { issue = error.localizedDescription }
            }
          }
          Button("取消编辑") {
            draft = ExtremeMemory()
            issue = ""
          }
        }
      }
      if !issue.isEmpty { Text(issue).foregroundStyle(.red) }
      ForEach(entries) { m in
        HStack {
          VStack(alignment: .leading) {
            Text(m.title).bold()
            Text(m.content).textSelection(.enabled)
          }
          Spacer()
          Button("编辑") { draft = m }
          Button("删除", role: .destructive) { deleting = m }
        }
      }
    }.formStyle(.grouped).task {
      sid = store.server?.id ?? store.servers.first?.id ?? ""
      store.perform { try await load() }
    }
    .alert(
      "删除这条记忆？", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
      presenting: deleting
    ) { m in
      Button("删除", role: .destructive) {
        store.perform {
          try await store.runtime.call("extreme_memory_delete", ["id": .string(m.id)])
          try await load()
        }
      }
      Button("取消", role: .cancel) {}
    }
  }
  func load() async throws {
    memories = try await store.runtime.invoke("extreme_memory_list", as: [ExtremeMemory].self)
  }
}
struct Connections: View {
  let store: Workspace
  @State var query = ""
  @State var name = ""
  @State var endpoint = ""
  @State var arguments = ""
  @State var kind = "stdio"
  @State var status = ""
  @State var results = [JSON]()
  var body: some View {
    Form {
      Section("MCP 市场") {
        HStack {
          TextField("搜索官方目录", text: $query)
          Button("搜索") {
            store.perform {
              results = try await store.runtime.call(
                "mcp_registry_search", ["query": .string(query)])["servers"].list
            }
          }
        }
        ForEach(results.indices, id: \.self) { i in
          let entry = results[i]
          DisclosureGroup(entry["name"].text) {
            Text(entry["description"].text)
            Text(entry["packages"].list.map { $0["identifier"].text }.joined(separator: ", "))
              .textSelection(.enabled)
            ForEach(entry["remotes"].list.indices, id: \.self) { j in
              let url = entry["remotes"].list[j]["url"].text
              Button("填入 " + url) {
                name = entry["name"].text
                kind = "http"
                endpoint = url
              }
            }
          }
        }
      }
      Section("本地连接") {
        Picker("传输", selection: $kind) {
          Text("stdio").tag("stdio")
          Text("HTTP").tag("http")
        }
        TextField("名称", text: $name)
        TextField(kind == "stdio" ? "命令" : "URL", text: $endpoint)
        if kind == "stdio" { TextField("参数，每行一个", text: $arguments, axis: .vertical) }
        Button("保存连接") {
          let request: Args = [
            "name": .string(name), "transport": .string(kind),
            "command": kind == "stdio" ? .string(endpoint) : "",
            "url": kind == "http" ? .string(endpoint) : "",
            "args": .array(arguments.split(separator: "\n").map { .string(String($0)) }),
          ]
          store.perform {
            try await store.runtime.call("mcp_server_save", ["request": .object(request)])
            try await store.refresh()
            endpoint = ""
            arguments = ""
            name = ""
          }
        }.disabled(endpoint.isEmpty || name.isEmpty)
        Text(status).textSelection(.enabled)
        ForEach(store.mcp) { m in
          VStack(alignment: .leading) {
            HStack {
              Text(m.name)
              Spacer()
              Button("测试并发现工具") {
                store.perform {
                  let check = try await store.runtime.call("mcp_server_test", ["id": .string(m.id)])
                  status = check["error"].text.isEmpty ? check["status"].text : check["error"].text
                  try await store.refresh()
                }
              }
              Button("移除", role: .destructive) {
                store.perform {
                  try await store.runtime.call("mcp_server_delete", ["id": .string(m.id)])
                  try await store.refresh()
                }
              }
            }
            ForEach(Array((m.tools ?? []).enumerated()), id: \.offset) { _, tool in
              let id = "mcp__" + safe(m.id) + "__" + safe(tool["name"].text)
              Toggle(
                tool["name"].text,
                isOn: Binding(
                  get: { store.enabledTools.contains(id) },
                  set: { on in
                    store.perform {
                      try await store.runtime.call(
                        "mcp_tool_set_enabled",
                        ["id": .string(m.id), "tool": tool["name"], "enabled": .bool(on)])
                      if on { store.enabledTools.insert(id) } else { store.enabledTools.remove(id) }
                      try await store.refresh()
                    }
                  }))
            }
          }
        }
      }
    }.formStyle(.grouped)
  }
  func safe(_ s: String) -> String {
    String(
      s.map { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") ? $0 : "_" })
  }
}
struct SecurityView: View {
  let store: Workspace
  var body: some View {
    Form {
      Section("安全事件") {
        let rows = store.security["incidents"].list
        if rows.isEmpty { Text("暂无事件") }
        ForEach(rows.indices, id: \.self) { i in
          let row = rows[i]
          HStack {
            VStack(alignment: .leading) {
              Text(row["signal"].text + " · " + row["severity"].text)
              Text(row["basis"].text)
              Text(row["assessment"].text).foregroundStyle(.secondary)
            }
            Spacer()
            Menu(row["status"].text) {
              Button("确认收到") { act(row, "ack") }
              Button("静音一小时") { act(row, "mute") }
              Button("标记为误报") { act(row, "false_positive") }
              Button("关闭事件") { act(row, "closed") }
            }.fixedSize()
          }
        }
      }
      Section("值守任务") {
        ForEach(store.security["watches"].list.indices, id: \.self) { i in
          let w = store.security["watches"].list[i]
          HStack {
            Text(w["path"].text)
            Spacer()
            Button("重试") { act(w, "retry") }
            Button("暂停") { act(w, "pause") }
          }
        }
      }
      Section("审计记录") {
        ForEach(store.security["history"].list.indices, id: \.self) { i in
          let r = store.security["history"].list[i]
          LabeledContent(r["action"].text, value: r["detail"].text)
        }
      }
    }.formStyle(.grouped)
  }
  func act(_ row: JSON, _ action: String) {
    store.perform {
      try await store.runtime.call(
        "security_action",
        ["id": row["id"], "action": .string(action), "revision": row["revision"]])
      try await store.counts()
    }
  }
}
struct Automations: View {
  @Environment(\.scheduledTemplate) private var scheduledTemplate
  let store: Workspace
  @State var name = ""
  @State var prompt = ""
  @State var frequency = "once"
  @State var date = Date.now.addingTimeInterval(3600)
  var body: some View {
    Form {
      Section("新建巡检任务") {
        if let chat = store.chat, let server = store.server {
          LabeledContent("当前对话", value: server.name + " / " + chat.title)
          TextField("任务名称", text: $name)
          TextField("只读巡检内容", text: $prompt, axis: .vertical).lineLimit(2...6)
          DatePicker("首次运行", selection: $date, in: Date.now...)
          Picker("重复", selection: $frequency) {
            Text("仅一次").tag("once")
            Text("每天").tag("daily")
            Text("每周").tag("weekly")
          }
          Text("到期时需要保持应用运行和服务器在线。").foregroundStyle(.secondary)
          Button("创建任务") { schedule(chat) }.disabled(name.isEmpty || prompt.isEmpty)
        } else {
          Button("先新建服务器对话") { store.creating = true }
        }
      }
      Section("任务") {
        ForEach(store.jobs.indices, id: \.self) { i in
          let job = store.jobs[i]
          HStack {
            VStack(alignment: .leading) {
              Text(job["spec"]["title"].text)
              Text(job["result"].text).textSelection(.enabled)
            }
            Spacer()
            Text(job["status"].text)
            if job["status"] == "scheduled" { Button("暂停") { change(job, "pause") } }
            Button("删除", role: .destructive) { change(job, "delete") }.disabled(
              job["status"] == "running")
          }
        }
      }
    }.formStyle(.grouped)
      .onChange(of: scheduledTemplate, initial: true) { _, text in
        if !text.isEmpty {
          prompt = text
          name = String(text.prefix(24))
        }
      }
  }
  func schedule(_ chat: ExtremeWorkspace) {
    let spec: Args = [
      "serverId": .string(chat.serverId), "workspaceId": .string(chat.id), "kind": "check",
      "title": .string(name), "prompt": .string(prompt), "source": "", "repo": "", "gitRef": "",
      "attachmentId": "", "fileName": "", "path": "", "sha256": "", "target": "", "output": "",
      "health": "", "locale": "zh-CN", "schedule": .object(["frequency": .string(frequency)]),
    ]
    store.perform {
      try await store.runtime.call(
        "work_automation_save",
        [
          "spec": .object(spec), "schedule": true, "revision": 0, "policy": store.policy,
          "dueAt": .int(Int64(date.timeIntervalSince1970 * 1000)),
        ])
      name = ""
      prompt = ""
      try await store.counts()
    }
  }
  func change(_ job: JSON, _ action: String) {
    store.perform {
      try await store.runtime.call(
        "work_automation_change",
        ["id": job["id"], "revision": job["revision"], "action": .string(action)])
      try await store.counts()
    }
  }
}
