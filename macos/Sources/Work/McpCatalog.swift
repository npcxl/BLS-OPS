import Foundation
import Observation

// Registry entries are untrusted. Match registryToCatalog before offering a
// launch configuration. An entry never starts a process during search or fill.
struct McpLaunch: Equatable {
  var kind = "stdio"
  let command: String
  var arguments = [String]()
  static func candidate(_ entry: JSON, statuses: JSON) -> Self? {
    for remote in entry["remotes"].list {
      let value = remote["url"].text
      guard remote["type"] == "streamable-http", !remote["requiresConfiguration"].flag,
        !value.contains("{"), !value.contains("}"), let url = URL(string: value),
        url.scheme?.lowercased() == "https", url.host != nil, url.user == nil, url.password == nil
      else { continue }
      return Self(kind: "http", command: value)
    }
    let packages = entry["packages"].list.compactMap(package)
    return packages.first(where: { statuses[$0.command] == "ready" }) ?? packages.first
  }
  static func package(_ item: JSON) -> Self? {
    guard item["transport"] == "stdio", !item["requiresConfiguration"].flag else { return nil }
    let id = item["identifier"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let version = item["version"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    func valid(_ value: String, _ pattern: String) -> Bool {
      value.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    guard version.isEmpty || valid(version, #"\A[a-z0-9][a-z0-9._+-]*\z"#) else { return nil }
    switch item["registryType"].text.lowercased() {
    case "npm" where valid(id, #"\A(?:@[a-z0-9][a-z0-9_.-]*/)?[a-z0-9][a-z0-9_.-]*\z"#):
      return Self(command: "npx", arguments: ["-y", version.isEmpty ? id : id + "@" + version])
    case "pypi" where valid(id, #"\A[a-z0-9][a-z0-9_.-]*\z"#):
      if id == "k8s-aiops" && version == "0.16.0" {
        return Self(command: "uvx", arguments: ["--from", "k8s-aiops==0.16.0", "k8s-aiops-mcp"])
      }
      return Self(command: "uvx", arguments: [version.isEmpty ? id : id + "==" + version])
    case "oci"
    where valid(
      id,
      #"\A[a-z0-9][a-z0-9._:-]*(?:/[a-z0-9][a-z0-9._-]*)*(?::[a-z0-9_.-]+)?(?:@sha256:[a-f0-9]{64})?\z"#
    ):
      let pinned = id.split(separator: "/").last?.contains(":") == true
      return Self(
        command: "docker",
        arguments: ["run", "-i", "--rm", pinned || version.isEmpty ? id : id + ":" + version])
    default: return nil
    }
  }
}

extension McpServer {
  var needsAuthorization: Bool {
    guard transport == "http", status != "connected", let error else { return false }
    return error.workMatches("401|403|unauthori[sz]ed|forbidden|授权|鉴权|认证失败|访问令牌")
  }
  var capabilities: [JSON] { (tools ?? []) + (resources ?? []) + (prompts ?? []) }
}

struct McpListing: Identifiable {
  let entry: JSON
  let launch: McpLaunch
  var id: String { entry["id"].text }
  var name: String { entry["name"].text.isEmpty ? entry["registryName"].text : entry["name"].text }
  var local: Bool { launch.kind == "stdio" }
  var target: String { ([launch.command] + launch.arguments).joined(separator: " ") }
  var source: URL? {
    for key in ["repositoryUrl", "websiteUrl"] {
      if let url = URL(string: entry[key].text), url.scheme == "https", url.host != nil,
        url.user == nil
      {
        return url
      }
    }
    return nil
  }
  func matches(_ server: McpServer) -> Bool {
    if server.catalogId == id { return true }
    guard server.transport == launch.kind else { return false }
    if local { return server.command == launch.command && (server.args ?? []) == launch.arguments }
    return server.url?.trimmingCharacters(in: .whitespacesAndNewlines) == launch.command
  }
}

struct McpSecretField: Identifiable {
  let id = UUID()
  var name = ""
  var value = ""
  var saved = false
}

struct McpDraft: Identifiable {
  let id = UUID()
  var existing: McpServer?
  var catalog: McpListing?
  var name = ""
  var transport = "stdio"
  var command = ""
  var url = ""
  var arguments = [String]()
  var env = [McpSecretField]()
  var headers = [McpSecretField]()
  var binding: JSON = .object(["scope": "global"])
  var enabled = true
  var defaultEnabled = true
  var token = ""

  init() {}
  init(_ listing: McpListing) {
    catalog = listing
    name = listing.name
    transport = listing.launch.kind
    if listing.local {
      command = listing.launch.command
      arguments = listing.launch.arguments
    } else {
      url = listing.launch.command
    }
  }
  init(_ server: McpServer) {
    existing = server
    name = server.name
    transport = server.transport ?? "stdio"
    url = server.url ?? ""
    command = server.command ?? ""
    arguments = server.args ?? []
    binding = server.binding ?? binding
    enabled = server.enabled
    defaultEnabled = server.defaultEnabled
    func fields(_ items: [JSON]?) -> [McpSecretField] {
      (items ?? []).map { McpSecretField(name: $0["name"].text, saved: $0["hasValue"].flag) }
    }
    env = fields(server.env)
    headers = fields(server.headers)
  }
  var http: Bool { transport == "http" }
  var target: String { http ? url : ([command] + arguments).joined(separator: " ") }
  var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
  var valid: Bool {
    guard !trimmedName.isEmpty else { return false }
    if !http { return !command.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    guard let address = URL(string: url.trimmingCharacters(in: .whitespacesAndNewlines)) else {
      return false
    }
    return ["https", "http"].contains(address.scheme?.lowercased()) && address.host != nil
      && address.user == nil && address.password == nil
  }
  var endpointChanged: Bool {
    guard let existing else { return false }
    return existing.transport != transport
      || (http
        ? existing.url != url : existing.command != command || existing.args ?? [] != arguments)
  }
  func request() throws -> JSON {
    guard valid else { throw WorkError("请填写名称和有效的启动命令或 HTTP 服务地址。") }
    var fields = http ? headers : env
    let bearer = token.trimmingCharacters(in: .whitespacesAndNewlines)
    if http && !bearer.isEmpty {
      fields.append(McpSecretField(name: "Authorization", value: "Bearer " + bearer))
    }
    var names = Set<String>()
    let pairs: [JSON] = try fields.map { item in
      let key = item.name.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !key.isEmpty, !key.contains("="), !key.contains(where: \.isWhitespace),
        names.insert(http ? key.lowercased() : key).inserted
      else { throw WorkError("请检查空白或重复的键名。") }
      if endpointChanged && item.saved && item.value.isEmpty {
        throw WorkError("目标已改变，请重新填写或移除已保存的凭据。")
      }
      return .object(["name": .string(key), "value": .string(item.value)])
    }
    return .object([
      "id": existing.map { .string($0.id) } ?? .null,
      "catalogId": (catalog?.id ?? existing?.catalogId).map(JSON.string) ?? .null,
      "name": .string(trimmedName), "transport": .string(transport),
      "enabled": .bool(enabled), "defaultEnabled": .bool(defaultEnabled), "binding": binding,
      "command": .string(http ? "" : command.trimmingCharacters(in: .whitespacesAndNewlines)),
      "args": .array(http ? [] : arguments.map(JSON.string)),
      "url": .string(http ? url.trimmingCharacters(in: .whitespacesAndNewlines) : ""),
      "env": .array(http ? [] : pairs), "headers": .array(http ? pairs : []),
      "tools": .array(existing?.tools ?? []), "resources": .array(existing?.resources ?? []),
      "prompts": .array(existing?.prompts ?? []),
    ])
  }

  static func parseImport(_ text: String) throws -> [Self] {
    guard let parsed = try? JSONDecoder().decode(JSON.self, from: Data(text.utf8)) else {
      throw WorkError("JSON 格式不正确。")
    }
    let servers = (parsed["mcpServers"] == .null ? parsed["servers"] : parsed["mcpServers"]).object
    guard !servers.isEmpty else { throw WorkError("未找到可导入的 mcpServers / servers 配置。") }
    return try servers.keys.sorted().map { key in
      let info = servers[key] ?? .null
      var draft = Self()
      draft.name = key
      draft.command = info["command"].text
      draft.url = info["url"].text
      draft.transport = draft.url.isEmpty ? "stdio" : "http"
      draft.arguments = info["args"].list.map(\.text)
      func pairs(_ value: JSON) -> [McpSecretField] {
        value.object.keys.sorted().map { McpSecretField(name: $0, value: value[$0].text) }
      }
      draft.env = pairs(info["env"])
      draft.headers = pairs(info["headers"])
      guard draft.valid, info["type"].text.lowercased() != "sse" else {
        throw WorkError("「" + key + "」缺少可用的命令或 Streamable HTTP 地址。")
      }
      _ = try draft.request()
      return draft
    }
  }
}

@MainActor @Observable final class McpDirectory {
  var query = "" {
    didSet {
      guard oldValue != query else { return }
      requestID = UUID()
      loading = false
      searched = false
      error = ""
      cursor = ""
      entries = []
    }
  }
  var entries = [JSON]()
  var loading = false
  var searched = false
  var error = ""
  var cursor = ""
  var statuses: JSON = .null
  var details = [JSON]()
  var checking = false
  var runtimeError = ""
  private var checkedAt: UInt64 = 0
  private var requestID = UUID()
  var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
  var short: Bool { !term.isEmpty && term.unicodeScalars.count < 3 }
  var listings: [McpListing] {
    var seen = Set<String>()
    return entries.compactMap { entry in
      guard !entry["id"].text.isEmpty, let launch = McpLaunch.candidate(entry, statuses: statuses),
        seen.insert(entry["id"].text).inserted
      else { return nil }
      return McpListing(entry: entry, launch: launch)
    }
  }
  func applyStatus(_ summary: JSON, details: JSON, at timestamp: JSON) {
    let date = UInt64(timestamp.text) ?? 0
    guard summary != .null, date >= checkedAt else { return }
    checkedAt = date
    statuses = summary
    self.details = details.list
  }
  func blocked(_ name: String) -> Bool {
    ["missing", "unavailable", "not_running"].contains(statuses[name].text)
  }
  func state(_ name: String) -> String {
    ["ready": "已就绪", "missing": "未安装", "unavailable": "无法运行", "not_running": "服务未启动"][
      statuses[name].text] ?? "未确认"
  }
  func detect(_ runtime: OpsRuntime) async {
    guard !checking else { return }
    checking = true
    runtimeError = ""
    defer { checking = false }
    do {
      let value = try await runtime.call("mcp_runtime_status")
      applyStatus(value["statuses"], details: value["runtimes"], at: value["checkedAt"])
    } catch { runtimeError = error.localizedDescription }
  }
  func search(_ runtime: OpsRuntime, more: Bool = false) async {
    guard !loading, !short else { return }
    let ticket = UUID()
    requestID = ticket
    loading = true
    error = ""
    searched = true
    if !more {
      entries = []
      cursor = ""
    }
    defer { if requestID == ticket { loading = false } }
    do {
      let page = try await runtime.call(
        "mcp_registry_search",
        ["query": .string(term), "cursor": cursor.isEmpty ? .null : .string(cursor), "limit": 20])
      guard ticket == requestID else { return }
      entries += page["servers"].list
      cursor = page["nextCursor"].text
      applyStatus(page["runtimes"], details: page["runtimeDetails"], at: page["runtimeCheckedAt"])
    } catch let cause {
      guard ticket == requestID else { return }
      let reason = cause.localizedDescription
      if reason.contains("429") {
        error = "搜索过于频繁，请稍后重试。"
      } else if reason.workMatches("timeout|timed out|超时") {
        error = "搜索超时，请检查网络后重试。"
      } else if reason.workMatches(#"\b5\d\d\b"#) {
        error = "MCP 市场暂时不可用，请稍后重试。"
      } else {
        error = "暂时无法搜索 MCP 市场，请检查网络后重试。"
      }
    }
  }

  var pending = Set<String>()
  var history = [String]()
  var operationError = ""
  var saving = false

  func connect(_ store: Workspace, server: McpServer, track: Bool = true) {
    guard server.enabled, pending.insert(server.id).inserted else { return }
    if track {
      history.removeAll { $0 == server.id }
      history.insert(server.id, at: 0)
    }
    Task {
      defer { pending.remove(server.id) }
      do {
        _ = try await store.runtime.call("mcp_server_test", ["id": .string(server.id)])
      } catch { operationError = error.localizedDescription }
      await store.reloadMcp()
    }
  }

  func save(_ store: Workspace, draft: McpDraft, refresh: Bool = true) async throws {
    guard !saving else { throw WorkError("正在保存连接，请稍候。") }
    if let current = draft.existing, pending.contains(current.id) {
      throw WorkError("正在测试这个连接，请稍候。")
    }
    saving = true
    defer { saving = false }
    if let listing = draft.catalog, listing.local {
      if checking || blocked(listing.launch.command) { throw WorkError("本地运行环境尚未就绪。") }
      await store.reloadMcp()
      guard store.mcpError == nil else { throw WorkError("请先刷新本地连接。") }
      if store.mcp.contains(where: listing.matches) { throw WorkError("该服务已添加，请在本地连接中管理。") }
    }
    let saved = try await store.runtime.invoke(
      "mcp_server_save", ["request": try draft.request()], as: McpServer.self)
    store.mcp.removeAll { $0.id == saved.id }
    store.mcp.insert(saved, at: 0)
    if saved.enabled && (refresh || saved.status != "connected") { connect(store, server: saved) }
    await store.reloadMcp()
  }
  func remove(_ store: Workspace, server: McpServer) async throws {
    guard pending.insert(server.id).inserted else { return }
    defer { pending.remove(server.id) }
    try await store.runtime.call("mcp_server_delete", ["id": .string(server.id)])
    history.removeAll { $0 == server.id }
    await store.reloadMcp()
  }
}
