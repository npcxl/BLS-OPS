import SwiftUI

struct Services: View {
  let store: Workspace
  let session: String
  @State var monitor: JSON = .null
  @State var docker: JSON = .null
  @State private var showMonitor = false
  @State private var monitorFailure = ""
  var cards: [ServiceList] {
    store.inspectedTurn?.serviceCards ?? []
  }
  var activePanel: ServicePanel? {
    if let panel = store.servicePanel, panel.key.owner == store.selected,
      panel.key.turn == store.inspectedTurn?.id
    {
      return panel
    }
    return nil
  }
  var body: some View {
    VStack(spacing: 0) {
      if let panel = activePanel, !showMonitor {
        HStack {
          Button("返回", systemImage: "chevron.left") {
            if panel.selectedID != nil { panel.selectedID = nil } else { store.servicePanel = nil }
          }.buttonStyle(.plain)
          Spacer()
          Button("系统监控", systemImage: "waveform.path.ecg") { showMonitor = true }
        }.padding(10)
        Divider()
        ServiceInspector(store: store, panel: panel)
      } else {
        List {
          if showMonitor, activePanel != nil {
            Button("返回服务", systemImage: "chevron.left") { showMonitor = false }
          }
          Section("已发现的服务") {
            if let turn = store.inspectedTurn, !cards.isEmpty {
              ForEach(cards) { list in
                let panel = store.panel(for: list, turn: turn)
                Button {
                  panel.selectedID = nil
                  showMonitor = false
                  store.servicePanel = panel
                } label: {
                  Label(list.title + "  " + String(list.items.count), systemImage: "server.rack")
                }
              }
            } else {
              Button("在对话中发现服务") { store.appendDraft("请查看所有服务并展示经过核验的服务清单。") }
            }
          }
          Section("系统监控") {
            if !monitorFailure.isEmpty {
              Text(monitorFailure).foregroundStyle(.secondary).textSelection(.enabled)
            }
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
          Section("Docker") {
            if !docker["available"].flag { Text(docker["unavailable_reason"].text) }
            ForEach(docker["containers"].list.indices, id: \.self) { i in
              let c = docker["containers"].list[i]
              ContainerCard(store: store, session: session, item: c, refresh: refresh).id(
                c["id"].text)
            }
          }
        }.scrollContentBackground(.hidden)
      }
    }
    .onChange(of: activePanel?.selectedID) { _, id in if id != nil { showMonitor = false } }
    .task(id: activePanel == nil || showMonitor) {
      guard activePanel == nil || showMonitor else { return }
      while !Task.isCancelled {
        do { try await refresh() } catch is CancellationError { return } catch {
          if !Task.isCancelled { monitorFailure = error.localizedDescription }
        }
        try? await Task.sleep(for: .seconds(10))
      }
    }
  }
  func percent(_ n: JSON) -> String {
    guard let x = Double(n.text) else { return "—" }
    return String(format: "%.1f%%", x)
  }
  func refresh() async throws {
    let args: Args = ["sessionId": .string(session)]
    monitor = try await store.runtime.call("monitor_snapshot", args)
    try Task.checkCancellation()
    docker = try await store.runtime.call("docker_snapshot", args)
    monitorFailure = ""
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

struct ServiceInspector: View {
  let store: Workspace
  @Bindable var panel: ServicePanel
  var body: some View {
    ScrollView {
      if let key = panel.selectedID,
        let original = panel.list.items.first(where: { $0.serviceKey == key })
      {
        let value = panel.value(original)
        let info = ServiceFacts(value)
        let details = panel.details[key] ?? .null
        VStack(alignment: .leading, spacing: 12) {
          Label(value["name"].text, systemImage: "server.rack").font(.headline)
          Text(
            value["serverName"].text + " · "
              + (details["statusText"].text.isEmpty
                ? value["statusText"].text : details["statusText"].text)
          ).foregroundStyle(
            .secondary)
          if panel.checked[key] == nil && !value["summary"].text.isEmpty {
            Text(value["summary"].text)
          }
          if let result = panel.results[key] {
            if result.busy {
              HStack {
                ProgressView().controlSize(.small)
                Text(result.phase).foregroundStyle(.secondary)
              }
            }
            if !result.execution.isEmpty { Text(result.execution) }
            if !result.error.isEmpty { Text(result.error).foregroundStyle(.red) }
            if !result.verification.isEmpty { Text(result.verification) }
          }
          if !panel.live(original, store) {
            Text(
              store.isDemo
                ? "本地演示，仅展示样例数据。" : store.session == nil ? "历史记录，连接后可重新核验。" : "历史记录，操作前请重新核验。"
            ).foregroundStyle(.secondary)
          }
          HStack {
            Button("重新核验", systemImage: "arrow.clockwise") {
              panel.run(original, action: "verify", store: store)
            }.disabled(!panel.canVerify(original, store) || panel.results[key]?.busy == true)
            if panel.live(original, store) {
              Button("刷新详情") { panel.run(original, action: "detail", store: store) }
                .disabled(
                  !panel.enabled("detail", original, store) || panel.results[key]?.busy == true)
            }
          }.controlSize(.small)
          if panel.live(original, store) {
            let specs = value["actions"].list.filter {
              ["start", "stop", "restart", "reload", "test_config", "view_logs"].contains(
                $0["action"].text)
            }
            LazyVGrid(
              columns: [GridItem(.adaptive(minimum: 94), alignment: .leading)], alignment: .leading
            ) {
              ForEach(specs.indices, id: \.self) { i in
                ServiceActionButton(store: store, panel: panel, original: original, spec: specs[i])
              }
              if value["target"]["kind"] == "unknown" {
                Button("检查", systemImage: "magnifyingglass") { panel.requestCheck(original, store) }
              }
            }.controlSize(.small)
          }
          Divider()
          Text("目标与核验来源").font(.headline)
          if !info.label.isEmpty { LabeledContent("管理方式", value: info.label) }
          ForEach(info.targets, id: \.self) { field in
            LabeledContent(ServiceFacts.targetLabel(field), value: value["target"][field].text)
          }
          ForEach(info.paths, id: \.self) { path in
            HStack {
              Text(path).font(.callout.monospaced())
              Spacer()
              if panel.live(original, store), let session = store.session {
                Button("打开所在目录", systemImage: "folder") {
                  guard store.session == session, panel.live(original, store) else { return }
                  store.remoteFolder = (session, (path as NSString).deletingLastPathComponent)
                  store.inspect(.files)
                }.labelStyle(.iconOnly).help("打开所在目录")
              }
              Button("复制路径", systemImage: "doc.on.doc") { copyText(path) }.labelStyle(.iconOnly)
                .help("复制路径")
            }
          }
          if !info.ports.isEmpty { LabeledContent("端口", value: info.ports.joined(separator: ", ")) }
          ForEach(info.sources, id: \.self) { Text($0).foregroundStyle(.secondary) }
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
                      let path = config["path"].text
                      HStack {
                        Text(path).font(.caption.monospaced()).textSelection(.enabled)
                        Spacer()
                        if path.hasPrefix("/"), config["state"] != "unavailable",
                          panel.live(original, store), let session = store.session
                        {
                          Button("打开所在目录", systemImage: "folder") {
                            guard store.session == session, panel.live(original, store) else {
                              return
                            }
                            store.remoteFolder = (
                              session, (path as NSString).deletingLastPathComponent
                            )
                            store.inspect(.files)
                          }.labelStyle(.iconOnly).help("打开所在目录")
                        }
                        Button("复制路径", systemImage: "doc.on.doc") { copyText(path) }.labelStyle(
                          .iconOnly
                        ).help("复制路径")
                      }
                      if !config["source"].text.isEmpty {
                        Text(config["source"].text).foregroundStyle(.secondary)
                      }
                      if config["readable"].flag && !config["content"].text.isEmpty {
                        HStack {
                          if config["redacted"].flag { Text("已脱敏").foregroundStyle(.secondary) }
                          Spacer()
                          Button("复制内容", systemImage: "doc.on.doc") {
                            copyText(config["content"].text)
                          }.controlSize(.small)
                        }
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
        }.textSelection(.enabled).padding(14).frame(maxWidth: .infinity, alignment: .leading)
      } else {
        ServiceCard(store: store, panel: panel, compact: true, preview: false)
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}
