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
              Button("在对话中发现服务", systemImage: "magnifyingglass") {
                store.appendDraft("请查看所有服务并展示经过核验的服务清单。")
              }.frame(maxWidth: .infinity).listRowSeparator(.hidden)
            }
          }
          Section {
            if !monitorFailure.isEmpty {
              Text(monitorFailure).foregroundStyle(.secondary).textSelection(.enabled)
            }
            if monitor["supported"].flag {
              MonitorOverview(snapshot: monitor).listRowSeparator(.hidden)
            } else if monitor == .null {
              if monitorFailure.isEmpty {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity)
              }
            } else {
              Text(monitor["unsupported_reason"].text).foregroundStyle(.secondary)
                .multilineTextAlignment(.center).frame(maxWidth: .infinity)
            }
          } header: {
            HStack {
              Text("系统监控")
              Spacer()
              Button("刷新", systemImage: "arrow.clockwise") { store.perform { try await refresh() } }
                .labelStyle(.iconOnly).buttonStyle(.borderless).help("刷新系统监控和 Docker")
            }
          }
          Section("Docker") {
            if !docker["available"].flag && !docker["unavailable_reason"].text.isEmpty {
              Text(docker["unavailable_reason"].text).multilineTextAlignment(.center)
                .foregroundStyle(.secondary).frame(maxWidth: .infinity)
            } else if docker["available"].flag && docker["containers"].list.isEmpty {
              Text("暂无容器").foregroundStyle(.secondary)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .center)
            }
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
  func refresh() async throws {
    let args: Args = ["sessionId": .string(session)]
    monitor = try await store.runtime.call("monitor_snapshot", args)
    try Task.checkCancellation()
    docker = try await store.runtime.call("docker_snapshot", args)
    monitorFailure = ""
  }
}

/// Display each mount independently. A Docker overlay may report the same
/// capacity as its backing filesystem, so the percentages must not be added.
struct MonitorOverview: View {
  let snapshot: JSON
  @State private var expanded = false
  var root: JSON? { snapshot["disks"].list.first { $0["mount_point"] == "/" } }
  var mounts: [JSON] { snapshot["disks"].list.filter { $0["mount_point"] != "/" } }
  static func usage(_ value: JSON) -> Double? {
    guard let number = Double(value["usage_percent"].text), number.isFinite, number >= 0 else {
      return nil
    }
    return number
  }
  static func percent(_ number: Double) -> String {
    String(format: "%.1f%%", number)
  }
  var body: some View {
    let disks = mounts
    VStack(alignment: .leading, spacing: 14) {
      HStack(spacing: 8) {
        meter("CPU", snapshot["cpu"], .blue)
        meter("内存", snapshot["memory"], .purple)
        if let root { meter("根分区", root, .teal) }
      }.padding(.top, 4)
      if !disks.isEmpty {
        Button {
          expanded.toggle()
        } label: {
          HStack {
            Image(systemName: expanded ? "chevron.down" : "chevron.right")
              .imageScale(.small).foregroundStyle(.secondary).frame(width: 11)
              .accessibilityHidden(true)
            Text(root == nil ? "磁盘挂载点" : "其他挂载点")
            Text(String(disks.count)).foregroundStyle(.secondary)
            Spacer(minLength: 0)
            if let highest = disks.compactMap(Self.usage).max() {
              Text("最高 " + Self.percent(highest)).font(.callout).foregroundStyle(.secondary)
            }
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityValue(expanded ? "已展开" : "已收起")
        if expanded {
          VStack(spacing: 9) {
            ForEach(disks.indices, id: \.self) { index in
              let disk = disks[index]
              let path = disk["mount_point"].text
              HStack(spacing: 6) {
                Text(path).lineLimit(1).truncationMode(.middle)
                  .textSelection(.enabled).help(path)
                Spacer(minLength: 0)
                Text(Self.usage(disk).map(Self.percent) ?? "—").monospacedDigit().fixedSize()
                Button("复制路径", systemImage: "doc.on.doc") { copyText(path) }
                  .buttonStyle(.borderless).labelStyle(.iconOnly).help("复制挂载路径")
                  .disabled(path.isEmpty)
              }
            }
          }.font(.callout).padding(.top, 6)
        }
      }
    }.padding(.vertical, 5)
  }

  private func meter(_ title: String, _ item: JSON, _ tint: Color) -> some View {
    let number = Self.usage(item)
    let value = number.map(Self.percent) ?? "—"
    return VStack(spacing: 5) {
      if let number {
        Gauge(value: min(number, 100), in: 0...100) {
          Text(title)
        } currentValueLabel: {
          Text(value).font(.caption.monospacedDigit()).minimumScaleFactor(0.75).lineLimit(1)
        }.gaugeStyle(.accessoryCircularCapacity).tint(tint)
      } else {
        Text("—").foregroundStyle(.secondary).frame(height: 44)
      }
      Text(title).font(.callout)
    }.frame(maxWidth: .infinity)
      .accessibilityElement(children: .ignore).accessibilityLabel(title)
      .accessibilityValue(number == nil ? "暂无数据" : value)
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
          Button {
            panel.selectedID = nil
          } label: {
            Label("返回全部服务", systemImage: "chevron.left")
              .font(.callout)
          }
          .buttonStyle(.borderless)
          .foregroundStyle(.secondary)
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
            if !result.error.isEmpty { WorkIssue(result.error) }
            if !result.verification.isEmpty { Text(result.verification) }
          }
          if !panel.live(original, store) {
            if store.session == nil {
              WorkIssue("目标服务器连接已断开，无法读取实时详情")
            } else {
              Text("历史记录，操作前请重新核验。")
                .foregroundStyle(.secondary)
            }
          }
          HStack {
            if store.session == nil, let server = store.server {
              Button("重新连接") { store.perform { _ = try await store.connect(server) } }
            } else {
              Button("重新核验", systemImage: "arrow.clockwise") {
                panel.run(original, action: "verify", store: store)
              }.disabled(!panel.canVerify(original, store) || panel.results[key]?.busy == true)
            }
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
              Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(path) }.labelStyle(.iconOnly)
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
                        Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(path) }.labelStyle(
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
                            store.copyInChat(config["content"].text)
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
