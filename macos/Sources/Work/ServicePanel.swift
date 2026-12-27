import SwiftUI

struct ServiceGroup: Codable, Sendable {
  let id, title, server: String
  var count: Int
  var after: Int
}
struct ServiceList: Identifiable, Sendable, Equatable {
  let id, title, server: String
  let items: [JSON]
  let after: Int
}
extension Turn {
  var serviceCards: [ServiceList] {
    guard let groups = serviceGroups, !groups.isEmpty else {
      return services.isEmpty
        ? []
        : [
          ServiceList(
            id: id, title: "已发现的服务", server: services.first?["serverName"].text ?? "",
            items: services, after: steps.count)
        ]
    }
    var index = 0
    return groups.map { g in
      let count = min(services.count - index, max(0, g.count))
      defer { index += count }
      return ServiceList(
        id: g.id, title: g.title, server: g.server, items: Array(services[index..<(index + count)]),
        after: min(steps.count, g.after))
    }
  }
  mutating func upsertServiceList(_ list: JSON, historical: Bool = false) {
    let key = list["listId"].text
    guard !key.isEmpty, list["taskId"].text.isEmpty || list["taskId"].text == id || historical
    else { return }
    var groups = serviceGroups ?? []
    var seen = Set<String>()
    let items: [JSON] = list["items"].list.compactMap { value in
      let sid = value["serviceId"].text
      guard !sid.isEmpty, !value["name"].text.isEmpty, seen.insert(sid).inserted else { return nil }
      var item = value.object
      if historical {
        item["sessionId"] = ""
        item["fromHistory"] = true
      }
      return .object(item)
    }
    if let i = groups.firstIndex(where: { $0.id == key }) {
      let start = groups.prefix(i).reduce(0) { $0 + $1.count }
      guard start + groups[i].count <= services.count else { return }
      services.replaceSubrange(start..<start + groups[i].count, with: items)
      groups[i].count = items.count
    } else {
      groups.append(
        ServiceGroup(
          id: key, title: list["title"].text.isEmpty ? "已发现的服务" : list["title"].text,
          server: list["serverName"].text, count: items.count, after: steps.count))
      services += items
    }
    serviceGroups = groups
  }
}

struct ServiceKey: Hashable {
  let owner, turn, list: String
}
struct ServiceLog: Identifiable {
  let id = UUID()
  let session, kind, target: String
  let namespace: String?
  init(_ source: LogChoice, session: String) {
    self.session = session
    target = source.target
    kind = source.kind
    namespace = source.namespace
  }
  init?(_ service: JSON, session: String) {
    let t = service["target"]
    let k = t["kind"].text
    self.session = session
    func trimmed(_ value: JSON) -> String {
      value.text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
    namespace = k == "k8s" && !trimmed(t["namespace"]).isEmpty ? trimmed(t["namespace"]) : nil
    let name = trimmed(service["name"])
    let container = trimmed(t["containerId"])
    let nginx = ["nginx_instance", "nginx_site"].contains(k)
    if k == "systemd"
      || (t["managedBy"] == "systemd"
        && (nginx || ["caddy", "apache", "haproxy", "traefik"].contains(k)))
    {
      kind = "journal"
      target = trimmed(t["unit"])
    } else if k == "docker" {
      kind = "docker"
      let display = trimmed(t["containerName"])
      target = display.isEmpty ? container : display
    } else if k == "compose" || (nginx && t["managedBy"] == "docker" && !container.isEmpty) {
      kind = "docker"
      target = k == "nginx_site" || name.isEmpty ? container : name
    } else if k == "k8s" && t["resourceKind"].text.lowercased() == "pod" {
      kind = "k8s"
      target = trimmed(t["resourceName"])
    } else {
      return nil
    }
    if target.isEmpty || target.hasPrefix("-") { return nil }
  }
}

enum ServiceFilter: String, CaseIterable {
  case all = "全部"
  case running = "运行中"
  case issue = "异常/停止"
  case restarting = "重启中"
  case unknown = "未知"
  case enabled = "已启用"
  static func group(_ item: JSON) -> Self {
    switch item["status"].text {
    case "running": .running
    case "enabled": .enabled
    case "restarting": .restarting
    case "failed", "degraded", "disabled", "stopped": .issue
    default: .unknown
    }
  }
}
extension Workspace {
  func panel(for list: ServiceList, turn: Turn) -> ServicePanel {
    let key = ServiceKey(owner: selected, turn: turn.id, list: list.id)
    if let panel = servicePanels[key] {
      if panel.list != list { panel.list = list }
      return panel
    }
    let panel = ServicePanel(key: key, list: list)
    servicePanels[key] = panel
    return panel
  }
  func inspectServices(_ panel: ServicePanel, selected: String? = nil, fromCard: Bool = true) {
    guard selectedChatMatches(panel.key),
      let list = chat?.turns.first(where: { $0.id == panel.key.turn })?.serviceCards
        .first(where: { $0.id == panel.key.list }),
      selected == nil || list.items.contains(where: { $0.serviceKey == selected })
    else { return }
    if panel.list != list { panel.list = list }
    if fromCard {
      panel.inspectorFilters = panel.cardFilters
      panel.listRevision += 1
      inspectorExpanded = false
    }
    servicePanel = panel
    panel.selectedID = selected
    focusedHistory = panel.key.turn
    inspect(.services)
  }
  func selectedChatMatches(_ key: ServiceKey) -> Bool {
    selected == key.owner && chat?.turns.contains(where: { $0.id == key.turn }) == true
  }
}

struct ServiceResult {
  var readingDetail = false
  var busy = false
  var phase = ""
  var execution = ""
  var verification = ""
  var error = ""
}

struct ServiceFilters: Equatable {
  var query = ""
  var filter = ServiceFilter.all
}

@MainActor @Observable
final class ServicePanel {
  let key: ServiceKey
  var list: ServiceList {
    didSet {
      // A refreshed list can reuse an ID for a different container or connection.
      for old in oldValue.items where !list.items.contains(old) {
        let id = old.serviceKey
        checked[id] = nil
        results[id] = nil
        details[id] = nil
        requests[id] = nil
      }
      if let selectedID, !list.items.contains(where: { $0.serviceKey == selectedID }) {
        self.selectedID = nil
      }
    }
  }
  @ObservationIgnored private var requests = [String: UUID]()
  var cardFilters = ServiceFilters()
  var inspectorFilters = ServiceFilters()
  var listRevision = 0
  var query: String {
    get { cardFilters.query }
    set { cardFilters.query = newValue }
  }
  var filter: ServiceFilter {
    get { cardFilters.filter }
    set { cardFilters.filter = newValue }
  }
  var expanded = false
  var selectedID: String?
  var results = [String: ServiceResult]()
  var checked = [String: JSON]()
  var details = [String: JSON]()
  init(key: ServiceKey, list: ServiceList) {
    self.key = key
    self.list = list
  }
  func matching(_ query: String) -> [JSON] {
    guard !query.isEmpty else { return list.items }
    return list.items.filter { ServiceFacts(value($0)).matches(query) }
  }
  var matching: [JSON] { matching(query) }
  var visible: [JSON] {
    matching.filter { filter == .all || ServiceFilter.group(value($0)) == filter }
  }
  func value(_ item: JSON) -> JSON { checked[item["serviceId"].text] ?? item }
  func live(_ item: JSON, _ store: Workspace) -> Bool {
    guard store.selectedChatMatches(key), let session = store.session else {
      return false
    }
    let originalID = item["serviceId"].text
    if checked[originalID] == nil,
      store.chat?.turns.first(where: { $0.id == key.turn })?.archived == true
    {
      return false
    }
    return ServiceFacts(value(item)).bound(
      to: session, server: store.server?.id, workspace: key.owner)
  }
  func canVerify(_ item: JSON, _ store: Workspace) -> Bool {
    store.selectedChatMatches(key) && store.session != nil
      && item["serverId"].text == store.server?.id && !item["serverId"].text.isEmpty
      && (item["workspaceId"].text.isEmpty || item["workspaceId"].text == key.owner)
  }
  func enabled(_ action: String, _ item: JSON, _ store: Workspace) -> Bool {
    if action == "verify" { return list.items.contains(item) && canVerify(item, store) }
    guard list.items.contains(item), live(item, store) else { return false }
    if action == "restart" && value(item)["target"]["kind"] == "unknown" { return false }
    let spec = value(item)["actions"].list.first { $0["action"].text == action }
    if store.permission == "readonly"
      && (["stop", "restart", "start", "reload"].contains(action) || spec?["mutating"].flag == true)
    {
      return false
    }
    return spec?["enabled"].flag ?? (action == "detail")
  }
  func requestCheck(_ item: JSON, _ store: Workspace) {
    guard store.selectedChatMatches(key) else { return }
    let name = value(item)["name"].text
    store.inspectorExpanded = false
    store.appendDraft("请只读检查服务「" + name + "」的运行方式、配置文件、监听端口和日志位置，并更新服务卡片。不要修改配置或运行状态。")
  }
  // Browsing a known host path is read-only. It must not unlock service
  // controls or run an operation from an old SSH session.
  func canBrowse(_ path: String, original: JSON, store: Workspace) -> Bool {
    guard store.selectedChatMatches(key), let server = store.server,
      !server.id.isEmpty, list.items.contains(original), original["serverId"].text == server.id,
      value(original)["serverId"].text == server.id, facts(original).links.contains(path)
    else { return false }
    let workspace = original["workspaceId"].text
    return workspace.isEmpty || workspace == key.owner
      || (original["fromHistory"].flag && workspace == store.chat?.legacyID)
  }
  func openFile(
    _ path: String, original: JSON, store: Workspace, action: ServiceFileRequest.Action = .open
  ) {
    guard canBrowse(path, original: original, store: store), let server = store.server else { return }
    if live(original, store), let session = store.session {
      store.browseRemote(path, session: session, action: action)
      return
    }
    let ticket = UUID()
    store.serviceBrowseID = ticket
    let previous = store.session
    let pane = store.activePane
    let shown = store.inspector
    let selection = store.servicePanel?.selectedID
    store.perform {
      @MainActor func current() -> Bool {
        store.serviceBrowseID == ticket && store.page == .chat && store.activePane == pane
          && store.inspector == shown && store.servicePanel?.selectedID == selection
          && store.server?.id == server.id && store.server?.host == server.host
          && store.server?.port == server.port && store.server?.username == server.username
          && self.canBrowse(path, original: original, store: store)
      }
      defer { if store.serviceBrowseID == ticket { store.serviceBrowseID = nil } }
      guard current(), store.session == previous else { return }
      do {
        let session = try await store.connect(server)
        guard current(), store.session == session else { return }
        // Check that a historical path still exists before switching away from details.
        let request = ServiceFileRequest(owner: self.key.owner, session: session, path: path, action: action)
        let location = try await request.locate(in: store.runtime)
        guard current(), store.session == session else { return }
        store.browseRemote(path, session: session, action: action, location: location)
      } catch {
        if current() { throw error }
      }
    }
  }
  func openDetail(_ original: JSON, store: Workspace, fromCard: Bool) {
    guard list.items.contains(original) else { return }
    // Show the known record even when offline, busy, or reading historical data.
    store.inspectServices(self, selected: original.serviceKey, fromCard: fromCard)
    if store.servicePanel === self, selectedID == original.serviceKey {
      run(original, action: "detail", store: store)
    }
  }
  func run(_ original: JSON, action: String, store: Workspace, presenting: NSWindow? = nil) {
    let id = original["serviceId"].text
    guard !id.isEmpty, results[id]?.busy != true, let session = store.session,
      enabled(action, original, store)
    else { return }
    let service = value(original)
    if action == "view_config", let path = service.directServiceConfig {
      openFile(path, original: original, store: store)
      return
    }
    if action == "view_logs" {
      openLogs(original, store: store)
      return
    }
    if ["detail", "view_config"].contains(action),
      store.servicePanel !== self || selectedID != id || store.selectedTab != .services
        || !store.inspector
    {
      store.inspectServices(self, selected: id)
    }
    let mode = store.permission
    let args: Args = [
      "sessionId": .string(session), "service": service, "serviceId": service["serviceId"],
      "workspaceId": .string(key.owner), "serverId": service["serverId"],
      "permissionMode": .string(mode), "autoApproveWrites": .bool(mode == "full"),
      "action": .string(action),
    ]
    // Inspecting an item must not erase its last operation receipt.
    let reading = ["detail", "view_config"].contains(action)
    let receipt = results[id]
    results[id] = ServiceResult(
      readingDetail: reading, busy: true,
      phase: reading ? "读取详情…" : action == "verify" ? "检查中…" : "正在准备…",
      execution: reading || action == "verify" ? (receipt?.execution ?? "") : "",
      verification: reading ? (receipt?.verification ?? "") : "")

    let request = UUID()
    requests[id] = request
    Task { @MainActor in
      defer {
        if requests[id] == request {
          results[id]?.busy = false
          requests[id] = nil
        }
      }
      do {
        @MainActor func matches() -> Bool {
          requests[id] == request && store.selectedChatMatches(key) && store.session == session
            && store.permission == mode
            && store.server?.id == service["serverId"].text && value(original) == service
        }
        @MainActor func checkBinding() throws {
          guard matches() else { throw WorkError("服务器、会话或权限已变化，请重新核验。") }
        }
        try checkBinding()
        if reading {
          let detail = try await store.runtime.call(
            "extreme_service_detail", ["request": .object(args)])
          try checkBinding()
          guard detail["sessionId"].text == session, detail["serviceId"] == service["serviceId"],
            detail["serverId"].text.isEmpty || detail["serverId"] == service["serverId"],
            detail["workspaceId"].text.isEmpty || detail["workspaceId"].text == key.owner
          else {
            throw WorkError("该详情与当前服务不匹配，请重新核验。")
          }
          details[id] = detail
          results[id]?.phase = ""
          return
        }
        if action != "verify" {
          let decision = try await store.runtime.call(
            "extreme_service_action_prepare", ["request": .object(args)])
          try checkBinding()
          var execution = args
          var approved = true
          switch decision["kind"] {
          case "ready": execution["executionToken"] = decision["executionToken"]
          case "confirm":
            let card = decision["approval"]
            guard card["sessionId"].text == session, card["serviceId"] == service["serviceId"],
              card["action"].text == action, !card.expired(at: .now)
            else {
              throw WorkError("审批目标或有效期已变化，请重新检查。")
            }
            results[id]?.phase = "等待确认执行"
            guard let window = presenting ?? NSApp.keyWindow else {
              throw WorkError("没有可以显示确认面板的窗口")
            }
            let sheet = NSAlert()
            sheet.messageText = card["summary"].text
            sheet.informativeText = [
              card["server"].text, card["command"].text, card["impact"].text,
            ].joined(separator: "\n\n")
            sheet.addButton(withTitle: "拒绝")
            sheet.addButton(withTitle: "允许执行")
            approved = await sheet.beginSheetModal(for: window) == .alertSecondButtonReturn
            try checkBinding()
            if card.expired(at: .now) { throw WorkError("审批已过期") }
            execution["approvalId"] = card["approvalId"]
          default: throw WorkError(decision["message"].text)
          }
          try checkBinding()
          execution["approved"] = .bool(approved)
          results[id]?.phase = approved ? (action == "restart" ? "重启中…" : "执行中…") : "正在拒绝…"
          let response = try await store.runtime.call(
            "extreme_service_action_execute", ["request": .object(execution)])
          guard requests[id] == request else { return }
          let state = response["state"].text
          let status =
            ["succeeded": "已执行", "unverified": "结果待核实", "denied": "已拒绝", "failed": "执行失败"][state]
            ?? "结果未知"
          results[id]?.execution = status + " · " + response["message"].text
          results[id]?.phase = ""
          if !approved || state == "denied" { return }
          if response["detailInvalidated"].flag { details[id] = nil }
          try checkBinding()
        }
        results[id]?.phase = "正在核验…"
        let item = try await store.runtime.call(
          "extreme_service_reverify", ["request": .object(args)])
        try checkBinding()
        guard ServiceFacts(item).bound(to: session, server: store.server?.id, workspace: key.owner)
        else {
          throw WorkError("核验结果不属于当前任务")
        }
        if checked[id] != item { details[id] = nil }
        checked[id] = item
        results[id]?.verification = "状态核查 · " + item["statusText"].text
        results[id]?.phase = ""
      } catch {
        guard requests[id] == request else { return }
        results[id]?.error =
          (reading ? "详情读取失败 · " : results[id]?.execution.isEmpty == false ? "状态核查未完成 · " : "")
          + error.localizedDescription
        results[id]?.phase = ""
      }
    }
  }
}
