import SwiftUI

struct McpChoices: Codable, Sendable {
  var connections = [String: Bool]()
  var excluded = [String: Set<String>]()
}

struct SelectedMcpTool: Equatable {
  let connection, name, exposed: String
  let readOnly: Bool
  var identity: String {
    JSON.array([.string(connection), .string(name), .string(exposed), .bool(readOnly)]).serialized
  }

  // Mirror ops-core mcp/servers.rs. Swift Character can contain several Rust chars.
  static func sanitize(_ value: String) -> String {
    if value.isEmpty { return "tool" }
    return String(
      value.unicodeScalars.map { c -> Character in
        c.isASCII && (CharacterSet.alphanumerics.contains(c) || c == "-" || c == "_")
          ? Character(c) : "_"
      })
  }
}

extension McpServer {
  var scope: String { binding?["scope"].text ?? "global" }
  var scopeLabel: String {
    switch scope {
    case "global": "全局"
    case "server", "onlyServer": "当前服务器"
    default: "当前工作区"
    }
  }
  func matches(_ row: ExtremeWorkspace) -> Bool {
    switch scope {
    case "global", "server", "workspace": return true
    case "onlyServer": return !row.serverId.isEmpty && binding?["serverId"].text == row.serverId
    case "onlyWorkspace":
      return !row.serverId.isEmpty && binding?["serverId"].text == row.serverId
        && binding?["workspaceId"].text == row.id
    default: return false
    }
  }
  var connectionState: String {
    if !enabled { return "已停用" }
    if needsAuthorization { return "需要授权" }
    switch status {
    case "connected":
      if (tools ?? []).isEmpty && (resources ?? []).isEmpty && (prompts ?? []).isEmpty {
        return "已连接但无可用工具"
      }
      return "已连接"
    case "tools_error": return "工具发现失败"
    case "error": return "连接失败"
    default: return "未验证"
    }
  }
}

extension ExtremeWorkspace {
  var capabilities: McpChoices {
    get { mcpChoices?[serverId] ?? McpChoices() }
    set {
      if mcpChoices == nil { mcpChoices = [:] }
      mcpChoices?[serverId] = newValue
    }
  }
  func uses(_ server: McpServer) -> Bool {
    capabilities.connections[server.id] ?? server.defaultEnabled
  }
  func selectedTools(_ servers: [McpServer]) -> [SelectedMcpTool] {
    guard database == nil, id != "welcome" else { return [] }
    var result = [SelectedMcpTool]()
    var used = Set<String>()
    for server in servers where server.enabled && server.status == "connected" {
      let chosen = server.matches(self) && uses(server)
      for tool in server.tools ?? [] where tool["enabled"].flag {
        let name = tool["name"].text
        let base =
          "mcp__" + SelectedMcpTool.sanitize(server.id) + "__" + SelectedMcpTool.sanitize(name)
        var exposed = base
        var index = 2
        // Even an unselected connection reserves its name in bindings_for.
        while !used.insert(exposed).inserted {
          exposed = base + "_\(index)"
          index += 1
        }
        guard chosen, capabilities.excluded[server.id]?.contains(name) != true else { continue }
        result.append(
          SelectedMcpTool(
            connection: server.id, name: name, exposed: exposed, readOnly: tool["readOnly"].flag))
      }
    }
    return result
  }
}

extension Workspace {
  func reloadMcp() async {
    do {
      mcp = try await runtime.invoke("mcp_server_list", as: [McpServer].self)
      mcpError = nil
    } catch {
      mcpError = error.localizedDescription
    }
  }

  func selectedMcp(for row: ExtremeWorkspace) async throws -> [String] {
    let previous = row.selectedTools(mcp)
    await reloadMcp()
    if let mcpError { throw WorkError("MCP 连接读取失败，请重试。\(mcpError)") }
    guard let current = chats.first(where: { $0.id == row.id }), current.serverId == row.serverId,
      current.selectedTools(mcp) == previous
    else { throw WorkError("当前会话的 MCP 工具已变化，请核对后重新发送。") }
    return previous.map(\.exposed)
  }
}

struct McpReadFailure: View {
  let store: Workspace
  var body: some View {
    if let message = store.mcpError {
      HStack {
        Text("MCP 连接读取失败：\(message)").foregroundStyle(.orange).textSelection(.enabled)
        Spacer()
        Button("重试") { Task { await store.reloadMcp() } }
      }
    }
  }
}

struct ExternalMcpSummary: View {
  let store: Workspace
  var body: some View {
    let tools = store.chat?.selectedTools(store.mcp) ?? []
    Text("当前会话已启用、已连接且绑定到这台服务器或工作区的 MCP 连接。调用仍受会话权限与审批约束。")
      .font(.callout).foregroundStyle(.secondary)
    if store.mcpError != nil {
      McpReadFailure(store: store)
    } else if tools.isEmpty {
      Text("当前会话没有可用的外部 MCP 连接。").foregroundStyle(.secondary)
    } else {
      ForEach(store.mcp) { connection in
        let selected = tools.filter { $0.connection == connection.id }
        if !selected.isEmpty {
          LabeledContent(connection.name) {
            Text(
              "\(selected.count) 个工具（\(selected.filter(\.readOnly).count) 只读） · \(connection.scopeLabel)"
            )
          }
        }
      }
    }
  }
}

struct McpConversationChoices: View {
  let store: Workspace
  let server: McpServer
  var body: some View {
    if let row = store.chat, row.database == nil {
      if server.matches(row) {
        Toggle(
          "当前会话启用",
          isOn: Binding(
            get: { row.uses(server) },
            set: { on in
              store.edit(row.id) { $0.capabilities.connections[server.id] = on }
            })
        ).disabled(!server.enabled)
        if row.uses(server) && server.enabled && server.status == "connected" {
          ForEach(
            Array((server.tools ?? []).filter { $0["enabled"].flag }.enumerated()), id: \.offset
          ) { _, tool in
            let key = tool["name"].text
            Toggle(
              key,
              isOn: Binding(
                get: { row.capabilities.excluded[server.id]?.contains(key) != true },
                set: { on in
                  store.edit(row.id) { chat in
                    if on {
                      chat.capabilities.excluded[server.id]?.remove(key)
                    } else {
                      chat.capabilities.excluded[server.id, default: []].insert(key)
                    }
                  }
                })
            )
            .padding(.leading, 20)
            .help(tool["description"].text)
          }
        }
      } else {
        Label("已绑定到其他服务器或对话", systemImage: "lock")
          .font(.callout).foregroundStyle(.secondary)
      }
    }
  }
}
