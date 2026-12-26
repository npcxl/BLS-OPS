import SwiftUI

struct Connections: View {
  let store: Workspace
  var sectionOverride: Int? = nil
  var onOpenConnections: (() -> Void)? = nil
  @State var query = ""
  @State var name = ""
  @State var endpoint = ""
  @State var arguments = ""
  @State var kind = "stdio"
  @State var status = ""
  @State var results = [JSON]()
  @State private var report: JSON = .null
  @State private var checking = false
  @State private var pending = Set<String>()
  @State private var requestID = UUID()
  @State private var loading = false
  @State private var attempted = false
  @State private var searchError = ""
  @State private var authorization = ""
  @State private var cursor = ""
  @State private var pendingDelete: McpServer?
  @State private var checkingDraft = false
  func search(more: Bool = false) {
    let request = UUID()
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    requestID = request
    loading = true
    searchError = ""
    attempted = true
    let token = more ? cursor : ""
    if !more {
      results = []
      cursor = ""
    }
    Task {
      defer { if requestID == request { loading = false } }
      do {
        let page = try await store.runtime.call(
          "mcp_registry_search",
          ["query": .string(term), "cursor": token.isEmpty ? .null : .string(token), "limit": 20])
        guard requestID == request else { return }
        results += page["servers"].list
        cursor = page["nextCursor"].text
        if page["runtimes"] != .null { report = .object(["statuses": page["runtimes"]]) }
      } catch { if requestID == request { searchError = error.localizedDescription } }
    }
  }
  var draft: JSON {
    var args: Args = [
      "name": .string(name), "transport": .string(kind),
      "command": kind == "stdio" ? .string(endpoint) : "",
      "url": kind == "http" ? .string(endpoint) : "",
      "args": .array(arguments.split(separator: "\n").map { .string(String($0)) }),
    ]
    if kind == "http" && !authorization.isEmpty {
      args["headers"] = .array([
        .object(["name": "Authorization", "value": .string(authorization)])
      ])
    }
    return .object(args)
  }
  func describe(_ check: JSON) -> String {
    if check["ok"].flag { return "连接成功 · 已发现 \(check["tools"].list.count) 个工具" }
    let detail = check["error"].text.isEmpty ? check["status"].text : check["error"].text
    return
      (["401", "403", "auth"].contains(where: detail.lowercased().contains)
      ? "需要授权，请填写 Authorization 后重试。" : "连接未完成。") + detail
  }
  func clear() {
    name = ""
    endpoint = ""
    arguments = ""
    authorization = ""
    status = ""
  }

  var body: some View {
    Form {
      if (sectionOverride ?? store.section) == 0 {
        Section("本地运行环境") {
          HStack {
            ForEach(["uvx", "npx", "docker"], id: \.self) { tool in
              let current = report["statuses"][tool].text
              Text(
                (tool == "docker" ? "Docker" : tool) + "  " + (current.isEmpty ? "未确认" : current))
            }
            Spacer()
            Button("重新检测", systemImage: "arrow.clockwise") {
              checking = true
              store.perform {
                defer { checking = false }
                report = try await store.runtime.call("mcp_runtime_status")
              }
            }.disabled(checking)
          }
          if report == .null { Text("尚未检测本机运行环境。").foregroundStyle(.secondary) }
          ForEach(report["runtimes"].list.indices, id: \.self) { i in
            let runtime = report["runtimes"].list[i]
            Text(
              [runtime["label"].text, runtime["message"].text, runtime["version"].text].filter {
                !$0.isEmpty
              }.joined(separator: " · ")
            ).textSelection(.enabled)
          }
        }
        Section("官方 MCP Registry") {
          HStack {
            WorkSearchField("搜索官方目录", text: $query, submit: { if !loading { search() } }).onChange(
              of: query
            ) { _, _ in
              requestID = UUID()
              loading = false
              attempted = false
              searchError = ""
              cursor = ""
              results = []
            }
            if loading { ProgressView().controlSize(.small) }
            Button("搜索") { search() }.disabled(loading)
          }
          if !searchError.isEmpty {
            WorkIssue(searchError).textSelection(.enabled)
            Button("重试") { search(more: !cursor.isEmpty) }
          } else if attempted && !loading && results.isEmpty {
            Text("没有找到匹配的 MCP 服务").foregroundStyle(.secondary)
          }
          ForEach(results.indices, id: \.self) { i in
            let entry = results[i]
            DisclosureGroup(entry["name"].text) {
              Text(entry["description"].text)
              Text(entry["packages"].list.map { $0["identifier"].text }.joined(separator: ", "))
                .textSelection(.enabled)
              if let config = McpLaunch.candidate(entry, statuses: report["statuses"]) {
                Text(([config.command] + config.arguments).joined(separator: " ")).font(
                  .callout.monospaced()
                ).textSelection(.enabled)
                Button("添加连接…") {
                  clear()
                  name = entry["name"].text
                  kind = config.kind
                  endpoint = config.command
                  arguments = config.arguments.joined(separator: "\n")
                  if let onOpenConnections {
                    onOpenConnections()
                  } else {
                    store.section = 1
                  }
                }.disabled(checkingDraft)
              } else {
                Text("目录没有提供客户端可直接配置的连接方式。").foregroundStyle(.secondary)
              }
            }
          }
          if !cursor.isEmpty { Button("加载更多") { search(more: true) }.disabled(loading) }
        }
        if !pending.isEmpty || checkingDraft {
          Section("正在连接服务…") {
            HStack {
              ProgressView().controlSize(.small)
              Text(status)
            }
          }
        }
        McpSkills(store: store)
      } else {
        Section("本地连接") {
          Picker("传输", selection: $kind) {
            Text("stdio").tag("stdio")
            Text("HTTP").tag("http")
          }
          WorkFormField("名称", text: $name)
          WorkFormField(kind == "stdio" ? "命令" : "URL", text: $endpoint)
          if kind == "stdio" {
            WorkFormTextArea("参数，每行一个", text: $arguments, lines: 2...5)
          }
          if kind == "http" { WorkFormSecureField("Authorization（可选）", text: $authorization) }
          HStack {
            Button("取消") { clear() }
            Spacer()
            if checkingDraft { ProgressView().controlSize(.small) }
            Button("测试并发现工具") {
              let input = draft
              checkingDraft = true
              status = "正在测试连接…"
              Task {
                defer { checkingDraft = false }
                do {
                  let check = try await store.runtime.call(
                    "mcp_server_test_draft", ["request": input])
                  if draft == input { status = describe(check) }
                } catch { if draft == input { status = error.localizedDescription } }
              }
            }.disabled(endpoint.isEmpty || name.isEmpty)
            Button("保存并连接") {
              let input = draft
              checkingDraft = true
              store.perform {
                defer { checkingDraft = false }
                let saved = try await store.runtime.call("mcp_server_save", ["request": input])
                let id = saved["id"].text
                guard !id.isEmpty else { throw WorkError("保存连接未返回连接 ID，请刷新后重试。") }
                if draft == input { clear() }
                pending.insert(id)
                defer { pending.remove(id) }
                status = input["name"].text + " · 已保存，正在连接并发现工具…"
                do {
                  let check = try await store.runtime.call("mcp_server_test", ["id": .string(id)])
                  status = input["name"].text + " · " + describe(check)
                } catch {
                  status = input["name"].text + " · 已保存，连接失败。" + error.localizedDescription
                }
                try await store.refresh()
              }
            }.disabled(endpoint.isEmpty || name.isEmpty)
          }.disabled(checkingDraft)
          if !status.isEmpty {
            Text(status)
              .font(.callout)
              .foregroundStyle(status.contains("成功") ? Color.green : Color.secondary)
              .textSelection(.enabled)
          }
          if kind == "stdio" {
            Text("测试或保存并连接会在本机运行上述命令，首次运行可能下载依赖或镜像。").font(.caption).foregroundStyle(.secondary)
          }
          ForEach(store.mcp) { m in
            VStack(alignment: .leading) {
              HStack {
                Text(m.name)
                Spacer()
                if pending.contains(m.id) { ProgressView().controlSize(.small) }
                Button("测试并发现工具") {
                  guard pending.insert(m.id).inserted else { return }
                  store.perform {
                    defer { pending.remove(m.id) }
                    let check = try await store.runtime.call(
                      "mcp_server_test", ["id": .string(m.id)])
                    status = m.name + " · " + describe(check)
                    try await store.refresh()
                  }
                }.disabled(pending.contains(m.id))
                Button("移除", role: .destructive) { pendingDelete = m }.disabled(
                  pending.contains(m.id))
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
                        if on {
                          store.enabledTools.insert(id)
                        } else {
                          store.enabledTools.remove(id)
                        }
                        try await store.refresh()
                      }
                    }))
              }
            }
          }
        }
      }
    }.formStyle(.grouped)
      .onChange(of: draft) { _, _ in if !checkingDraft { status = "" } }
      .alert(
        "移除连接？",
        isPresented: Binding(
          get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
        presenting: pendingDelete
      ) { item in
        Button("取消", role: .cancel) {}
        Button("移除", role: .destructive) {
          store.perform {
            try await store.runtime.call("mcp_server_delete", ["id": .string(item.id)])
            try await store.refresh()
          }
        }
      } message: {
        Text($0.name)
      }

  }
  func safe(_ s: String) -> String {
    String(
      s.map { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") ? $0 : "_" })
  }
}
