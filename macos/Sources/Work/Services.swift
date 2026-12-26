import SwiftUI

struct Services: View {
  let store: Workspace
  let session: String
  @State var monitor: JSON = .null
  @State var docker: JSON = .null
  @State var verified = [String: JSON]()
  @State private var query = ""
  @State private var activeService: String?
  @State var details: JSON = .null
  @State var result = ""
  @State var verifying = ""
  var titles: [String: String] {
    [
      "detail": "详情", "start": "启动", "stop": "停止", "restart": "重启", "reload": "重载配置",
      "test_config": "校验配置", "view_config": "查看配置", "view_logs": "查看日志",
    ]
  }
  var items: [JSON] {
    (store.inspectedTurn?.services ?? []).filter { row in
      ServiceFacts(verified[row["serviceId"].text] ?? row).matches(query)
    }
  }
  var body: some View {
    List {
      Section("系统监控") {
        if monitor["supported"].flag {
          LabeledContent("CPU", value: percent(monitor["cpu"]["usage_percent"]))
          LabeledContent("内存", value: percent(monitor["memory"]["usage_percent"]))
          ForEach(monitor["disks"].list.indices, id: \.self) { i in
            let disk = monitor["disks"].list[i]
            LabeledContent(disk["mount_point"].text, value: percent(disk["usage_percent"]))
          }
        } else {
          Text(monitor["unsupported_reason"].text)
        }
        Button("刷新") { store.perform { try await refresh() } }
      }
      Section("已发现的服务") {
        if store.inspectedTurn?.services.isEmpty != false {
          Button("在对话中发现服务") { store.appendDraft("请查看所有服务并展示经过核验的服务清单。") }
        } else {
          TextField("搜索服务、端口、路径和核验来源", text: $query)
          let filtered = items
          if filtered.isEmpty { Text("没有匹配的服务").foregroundStyle(.secondary) }
          ForEach(filtered.indices, id: \.self) { i in
            let item = filtered[i]
            service(item).id(item["serviceId"].text)
          }
        }
      }
      if !result.isEmpty { Section("执行结果") { Text(result).textSelection(.enabled) } }
      if !verifying.isEmpty { Section("核验结果") { Text(verifying) } }
      if details != .null {
        Section("服务详情 · " + details["name"].text) {
          ForEach(details["sections"].list.indices, id: \.self) { i in
            let section = details["sections"].list[i]
            DisclosureGroup(section["title"].text) {
              ForEach(section["fields"].list.indices, id: \.self) { j in
                let field = section["fields"].list[j]
                LabeledContent(field["label"].text, value: field["value"].text)
              }
              ForEach(section["items"].list.indices, id: \.self) { k in
                let config = section["items"].list[k]
                VStack(alignment: .leading, spacing: 5) {
                  Text(config["path"].text).font(.caption.monospaced()).textSelection(.enabled)
                  if config["readable"].flag && !config["content"].text.isEmpty {
                    if config["redacted"].flag { Text("已脱敏").foregroundStyle(.secondary) }
                    ScrollView([.horizontal, .vertical]) {
                      Text(config["content"].text).font(.caption.monospaced()).textSelection(
                        .enabled)
                    }.frame(maxHeight: 240)
                  }
                }
              }
              if !section["reason"].text.isEmpty { Text(section["reason"].text) }
            }
          }
        }
      }
      Section("Docker") {
        if !docker["available"].flag { Text(docker["unavailable_reason"].text) }
        ForEach(docker["containers"].list.indices, id: \.self) { i in
          let c = docker["containers"].list[i]
          ContainerCard(store: store, session: session, item: c, refresh: refresh).id(c["id"].text)
        }
      }
    }.scrollContentBackground(.hidden)
      .task {
        do {
          while !Task.isCancelled {
            try await refresh()
            try await Task.sleep(for: .seconds(10))
          }
        } catch is CancellationError {} catch { store.error = error.localizedDescription }
      }
  }
  func percent(_ n: JSON) -> String {
    guard let x = Double(n.text) else { return "—" }
    return String(format: "%.1f%%", x)
  }
  func refresh() async throws {
    let args: Args = ["sessionId": .string(session)]
    monitor = try await store.runtime.call("monitor_snapshot", args)
    docker = try await store.runtime.call("docker_snapshot", args)
  }
  @ViewBuilder func service(_ original: JSON) -> some View {
    let value = verified[original["serviceId"].text] ?? original
    if let s = try? value.decode(ExtremeService.self) {
      let info = ServiceFacts(value)
      let live = info.bound(to: session, server: store.server?.id, workspace: store.selected)
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          VStack(alignment: .leading) {
            Text(s.name)
            Text(s.serverName + " · " + s.statusText).foregroundStyle(.secondary)
          }
          Spacer()
          if activeService == original["serviceId"].text { ProgressView().controlSize(.small) }
          Menu("操作") {
            Button("在对话中追问") { store.appendDraft("请继续检查服务 " + s.name + "，核对当前状态并说明原因。") }
            Button("重新核验") { run(original, value, "verify") }
            ForEach(s.actions.indices, id: \.self) { i in
              let action = s.actions[i]
              Button(titles[action["action"].text] ?? action["action"].text) {
                run(original, value, action["action"].text)
              }.disabled(
                !live || !action["enabled"].flag)
            }
          }.fixedSize().disabled(activeService != nil)
        }
        if !live { Text("历史记录，操作前请重新核验").foregroundStyle(.secondary) }
        if !value["summary"].text.isEmpty { Text(value["summary"].text).font(.callout) }
        if !info.label.isEmpty { Text(info.label).font(.caption).foregroundStyle(.secondary) }
        if !info.ports.isEmpty {
          Text(info.ports.joined(separator: " · ")).font(.caption.monospaced())
        }
        DisclosureGroup("目标与核验来源") {
          VStack(alignment: .leading, spacing: 6) {
            ForEach(info.targets, id: \.self) { key in
              LabeledContent(ServiceFacts.targetLabel(key), value: value["target"][key].text)
            }
            ForEach(info.paths, id: \.self) { path in
              HStack {
                Text(path).font(.caption.monospaced())
                Spacer()
                Button("打开所在目录", systemImage: "folder") {
                  guard store.session == session, live else { return }
                  store.remoteFolder = (session, (path as NSString).deletingLastPathComponent)
                  store.inspect(.files)
                }.labelStyle(.iconOnly).disabled(!live).help("打开所在目录")
              }
            }
            ForEach(info.sources, id: \.self) { Text($0).foregroundStyle(.secondary) }
            ForEach(info.reasons, id: \.self) { Text($0).foregroundStyle(.secondary) }
          }.textSelection(.enabled).font(.callout)
        }
      }
    }
  }
  func run(_ original: JSON, _ service: JSON, _ action: String) {
    guard activeService == nil, store.session == session else { return }
    let id = original["serviceId"].text
    guard service["serverId"].text == store.server?.id else {
      store.error = "服务与当前服务器不匹配"
      return
    }
    let args: Args = [
      "sessionId": .string(session), "service": service, "serviceId": service["serviceId"],
      "workspaceId": .string(store.selected), "serverId": service["serverId"],
      "permissionMode": .string(store.permission), "action": .string(action),
    ]
    activeService = id
    store.perform {
      defer { activeService = nil }
      details = .null
      result = ""
      verifying = ""
      if action == "detail" {
        details = try await store.runtime.call("extreme_service_detail", ["request": .object(args)])
        return
      }
      if action != "verify" {
        let decision = try await store.runtime.call(
          "extreme_service_action_prepare", ["request": .object(args)])
        var execution = args
        switch decision["kind"] {
        case "ready": execution["executionToken"] = decision["executionToken"]
        case "confirm":
          let card = decision["approval"]
          guard let window = NSApp.keyWindow else { return }
          let a = NSAlert()
          a.messageText = card["server"].text + " · " + card["summary"].text
          a.informativeText = card["command"].text + "\n" + card["impact"].text
          a.addButton(withTitle: "取消")
          a.addButton(withTitle: "允许本次")
          guard await a.beginSheetModal(for: window) == .alertSecondButtonReturn else { return }
          execution["approvalId"] = card["approvalId"]
        default: throw WorkError(decision["message"].text)
        }
        guard store.session == session, store.selected == args["workspaceId"]?.text,
          store.permission == args["permissionMode"]?.text
        else {
          throw WorkError("会话或权限已改变，请重新核验")
        }
        execution["approved"] = true
        let response = try await store.runtime.call(
          "extreme_service_action_execute", ["request": .object(execution)])
        result =
          service["name"].text + " · " + response["state"].text + " · " + response["message"].text
      }
      do {
        let item = try await store.runtime.call(
          "extreme_service_reverify", ["request": .object(args)])
        guard
          ServiceFacts(item).bound(to: session, server: store.server?.id, workspace: store.selected)
        else {
          throw WorkError("核验结果与当前服务器或任务不匹配")
        }
        verified[id] = item
        verifying = item["name"].text + " · " + item["statusText"].text
      } catch { verifying = "未核验 · " + error.localizedDescription }
    }
  }
}

// Render only the identity, observations and paths the Rust service registry
// returned. An unrecognized process still has useful evidence to inspect.
struct ServiceFacts {
  private let value: JSON
  let targets, sources, ports, paths, reasons: [String]
  let label: String
  init(_ service: JSON) {
    value = service
    func unique(_ entries: [JSON]) -> [String] {
      var seen = Set<String>()
      return entries.map(\.text).filter { !$0.isEmpty && seen.insert($0).inserted }
    }
    let target = service["target"]
    targets = target.object.keys.filter { $0 != "kind" && !target[$0].text.isEmpty }.sorted()
    ports = unique(service["ports"].list)
    sources = unique(service["evidence"].list)
    reasons = unique(
      service["actions"].list.compactMap { $0["enabled"].flag ? nil : $0["disabledReason"] })
    paths = unique(service["configPaths"].list).filter { path in
      path.hasPrefix("/") && !path.contains("\0") && !path.split(separator: "/").contains("..")
    }
    label = unique([service["managedLabel"], service["kind"]]).joined(separator: " · ")
  }
  static func targetLabel(_ key: String) -> String {
    [
      "unit": "服务单元", "containerName": "容器", "containerId": "容器 ID", "image": "镜像", "service": "服务",
      "project": "项目", "appName": "应用", "resourceName": "资源名", "resourceKind": "资源类型",
      "namespace": "命名空间", "workingDir": "工作目录", "configPath": "配置文件", "siteName": "站点",
      "program": "程序", "managedBy": "管理方式",
    ][key] ?? key
  }
  func bound(to session: String, server: String?, workspace: String) -> Bool {
    guard let server, !server.isEmpty, !session.isEmpty else { return false }
    return !value["fromHistory"].flag && value["sessionId"].text == session
      && value["serverId"].text == server
      && (value["workspaceId"].text.isEmpty || value["workspaceId"].text == workspace)
  }
  func matches(_ text: String) -> Bool {
    let query = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if query.isEmpty { return true }
    var terms = [label, value["name"].text, value["summary"].text, value["statusText"].text]
    terms += targets.map { value["target"][$0].text }
    terms += paths + ports + sources
    return terms.contains { $0.localizedCaseInsensitiveContains(query) }
  }
}
