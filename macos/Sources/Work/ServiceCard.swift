import SwiftUI

struct ServiceCard: View {
  let store: Workspace
  @Bindable var panel: ServicePanel
  var compact = false
  var preview = true
  static let previewCount = 6
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var searchFocus = false
  @FocusState private var focusedRow: String?
  @State private var restoreFocus: String?

  private var filters: Binding<ServiceFilters> {
    preview ? $panel.cardFilters : $panel.inspectorFilters
  }

  var body: some View {
    let state = filters.wrappedValue
    let matches = panel.matching(state.query)
    let rows = matches.filter {
      state.filter == .all || ServiceFilter.group(panel.value($0)) == state.filter
    }
    let all = panel.list.items.count
    let filtered = !state.query.isEmpty || state.filter != .all
    VStack(alignment: .leading, spacing: 6) {
      if preview {
        Button {
          store.inspectServices(panel)
        } label: {
          header(count: rows.count, total: all)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).workActionCursor()
        .help("在右侧查看完整服务列表")
        .accessibilityIdentifier("service.openList")
      } else {
        header(count: rows.count, total: all)
      }
      if all >= Self.previewCount || filtered {
        let layout = compact
          ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
          : AnyLayout(HStackLayout(alignment: .center, spacing: 8))
        layout {
          WorkSearchField("搜索服务名或摘要", text: filters.query, focus: $searchFocus)
            .controlSize(.large)
            .frame(minWidth: 90, maxWidth: .infinity)
            .accessibilityIdentifier("service.search")
          let options = statusOptions(matches)
          ViewThatFits(in: .horizontal) {
            picker(options).pickerStyle(.segmented).controlSize(.large).fixedSize()
            picker(options).pickerStyle(.menu).fixedSize()
          }
        }
        .padding(.horizontal, 6)
      }
      if rows.isEmpty {
        HStack(spacing: 8) {
          Text(filtered ? "没有匹配当前筛选条件的服务" : "本次未返回服务记录")
            .foregroundStyle(.secondary)
          if filtered {
            Button("清除筛选") {
              filters.wrappedValue = ServiceFilters()
              searchFocus = true
            }.buttonStyle(.borderless).workActionCursor()
          }
        }.frame(maxWidth: .infinity).padding(.vertical, 14)
      } else {
        let limit = preview && !panel.expanded ? Self.previewCount : rows.count
        VStack(alignment: .leading, spacing: 2) {
          ForEach(rows.prefix(limit), id: \.serviceKey) { item in
            ServiceItem(
              store: store, panel: panel, original: item,
              compact: compact, preview: preview, focusedRow: $focusedRow)
          }
        }
        if preview && rows.count > Self.previewCount {
          Button {
            withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.18)) {
              panel.expanded.toggle()
            }
          } label: {
            Label(
              panel.expanded ? "收起服务" : "展开全部 \(rows.count) 个服务",
              systemImage: panel.expanded ? "chevron.up" : "chevron.down"
            )
            .frame(maxWidth: .infinity, minHeight: 28)
            .contentShape(Rectangle())
          }.buttonStyle(.plain).workActionCursor().foregroundStyle(.secondary).font(.callout)
            .accessibilityIdentifier("service.expand")
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .background {
      if preview {
        Color.clear.contentShape(Rectangle()).onTapGesture { store.inspectServices(panel) }
          .workActionCursor()
      }
    }
    .modifier(CardGrouping(enabled: preview))
    .onChange(of: panel.selectedID) { _, selected in
      guard !preview else { return }
      if let selected {
        restoreFocus = focusedRow == selected ? selected : nil
      } else if let id = restoreFocus {
        focusedRow = id
        restoreFocus = nil
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier(preview ? "service-list-card" : "service.inspectorList")
  }

  private func header(count: Int, total: Int) -> some View {
    HStack(alignment: .center, spacing: 7) {
      Image(systemName: "server.rack")
      Text(panel.list.title).font(.body.weight(.semibold)).truncationMode(.middle)
      Text(count == total ? String(total) : "\(count)/\(total)")
        .monospacedDigit().foregroundStyle(.secondary).fixedSize()
      Spacer(minLength: 0)
      if !panel.list.server.isEmpty {
        Text(panel.list.server).foregroundStyle(.secondary).truncationMode(.middle)
          .help(panel.list.server)
      }
      if store.permission == "readonly" {
        Text("只读模式").foregroundStyle(.secondary).fixedSize()
      }
      if preview {
        Text("在右侧查看").foregroundStyle(.secondary).fixedSize()
      }
    }
    .font(.callout).lineLimit(1)
    .padding(.horizontal, 6).frame(maxWidth: .infinity, minHeight: 26)
  }

  func statusOptions(_ rows: [JSON]) -> [(filter: ServiceFilter, label: String)] {
    let counts = Dictionary(grouping: rows, by: { ServiceFilter.group(panel.value($0)) })
    let keys = ServiceFilter.allCases.filter { key in
      counts[key] != nil || [.running, .issue, .all, filters.wrappedValue.filter].contains(key)
    }
    return keys.map { key in
      let count = key == .all ? rows.count : (counts[key]?.count ?? 0)
      return (key, "\(key.rawValue) \(count)")
    }
  }

  private func picker(_ options: [(filter: ServiceFilter, label: String)]) -> some View {
    Picker("服务状态", selection: filters.filter) {
      ForEach(options, id: \.filter) { option in
        Text(option.label).monospacedDigit().tag(option.filter)
      }
    }.labelsHidden().accessibilityIdentifier("service.filter")
  }
}

private struct CardGrouping: ViewModifier {
  let enabled: Bool
  @ViewBuilder func body(content: Content) -> some View {
    if enabled { GroupBox { content } } else { content }
  }
}

extension JSON {
  var serviceKey: String { self["serviceId"].text }
  var isContainerService: Bool { ["docker", "compose", "podman"].contains(self["kind"].text) }
  var serviceKindLabel: String {
    let kind = self["kind"].text
    if kind == "k8s" {
      let resource = self["target"]["resourceKind"].text
      return resource.isEmpty ? "Kubernetes" : "K8s · " + resource
    }
    let custom = self["managedLabel"].text
    return [
      "docker": "Docker", "compose": "Compose", "podman": "Podman", "swarm": "Swarm",
      "systemd": "systemd", "systemd_timer": "定时器", "openrc": "OpenRC", "helm": "Helm",
      "nginx_instance": "Nginx 实例", "nginx_site": "Nginx 站点", "caddy": "Caddy",
      "apache": "Apache", "haproxy": "HAProxy", "traefik": "Traefik",
      "supervisor": "Supervisor", "pm2": "PM2", "cron": "定时任务",
    ][kind] ?? (custom.isEmpty ? "其他服务" : custom)
  }
  var serviceStatusLabel: String {
    let text = self["statusText"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let status = self["status"].text
    if text == "待确认" || text == "未确认" { return "运行状态待确认" }
    if text.lowercased().hasPrefix("managed by ") { return "由 " + text.dropFirst(11) + " 管理" }
    guard text.isEmpty || text.lowercased() == status else { return text }
    return [
      "running": "运行中", "enabled": "已启用", "stopped": "已停止", "failed": "失败",
      "restarting": "重启中", "degraded": "降级", "disabled": "未启用",
    ][status] ?? "未知"
  }
  var serviceTone: Color {
    switch self["status"].text {
    case "running", "enabled": .green
    case "failed": .red
    case "restarting", "degraded": .orange
    default: .secondary
    }
  }
  var directServiceConfig: String? {
    let target = self["target"]
    let path: String
    switch target["kind"].text {
    case "nginx_instance" where target["managedBy"] == "docker": return nil
    case "nginx_site", "nginx_instance", "supervisor", "caddy", "apache", "haproxy", "traefik":
      path = target["configPath"].text
    case "cron": path = target["sourcePath"].text
    default: return nil
    }
    guard path.hasPrefix("/"), !path.contains("\0"), !path.split(separator: "/").contains("..")
    else { return nil }
    return path
  }
  var serviceEvidence: [String] {
    ServiceFacts(self).sources.filter {
      !(["docker", "compose"].contains(self["kind"].text)
        && ["docker ps -a", "docker inspect"].contains($0))
    }
  }
}

private struct ServiceItem: View {
  let store: Workspace
  let panel: ServicePanel
  let original: JSON
  let compact: Bool
  let preview: Bool
  let focusedRow: FocusState<String?>.Binding
  @State private var hovering = false
  var item: JSON { panel.value(original) }
  var live: Bool { panel.live(original, store) }
  var name: String { item["name"].text }
  var result: ServiceResult { panel.results[original.serviceKey] ?? ServiceResult() }
  var selected: Bool {
    preview && store.inspector && store.selectedTab == .services && store.servicePanel === panel
      && panel.selectedID == original.serviceKey
  }
  var body: some View {
    HStack(alignment: .center, spacing: 10) {
      VStack(alignment: .leading, spacing: 7) {
        Button {
          detail()
        } label: {
          VStack(alignment: .leading, spacing: 6) {
            title
            if !item["summary"].text.isEmpty {
              Text(item["summary"].text).lineLimit(1).truncationMode(.tail)
                .help(item["summary"].text).font(.callout).foregroundStyle(.secondary)
                .padding(.leading, 12)
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain).workActionCursor()
        .accessibilityIdentifier("service.info." + original.serviceKey)
        VStack(alignment: .leading, spacing: 3) {
          if item["target"]["kind"] == "unknown" {
            Text("重启目标待确认，请先检查").font(.subheadline)
          }
          FlowChipLayout(spacing: 12, rowSpacing: 7) { metadata }
          if !result.execution.isEmpty { Text(result.execution).textSelection(.enabled) }
          if !result.verification.isEmpty { Text(result.verification) }
          if !result.readingDetail && !result.error.isEmpty {
            WorkIssue(result.error).textSelection(.enabled)
          }
        }
        .font(.callout).foregroundStyle(.secondary).padding(.leading, 12)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .background {
        Color.clear.contentShape(Rectangle()).onTapGesture { detail() }.workActionCursor()
      }

      controls.fixedSize()
    }
    .padding(.horizontal, 6).padding(.vertical, 10)
    .background(
      Color.primary.opacity(selected ? 0.085 : hovering ? 0.045 : 0), in: .rect(cornerRadius: 8)
    )
    .contentShape(Rectangle())
    .onHover { hovering = $0 }
    .contextMenu { actions }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("service.row." + original.serviceKey)
  }
  private var title: some View {
    ViewThatFits(in: .horizontal) {
      HStack(alignment: .firstTextBaseline, spacing: 8) {
        serviceName
        kindLabel
        statusLabels
      }.fixedSize(horizontal: true, vertical: false)
      VStack(alignment: .leading, spacing: 4) {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          serviceName
          kindLabel
        }
        HStack(alignment: .firstTextBaseline, spacing: 8) { statusLabels }
      }
    }
  }
  private var serviceName: some View {
    Text(name).font(.body.monospaced().weight(.semibold))
      .lineLimit(1).truncationMode(.middle).help(name)
  }
  private var kindLabel: some View {
    Text(item.serviceKindLabel).font(.callout).foregroundStyle(.secondary)
      .lineLimit(1).help(item.serviceKindLabel)
  }
  @ViewBuilder private var statusLabels: some View {
    Text(item.serviceStatusLabel).font(.callout.weight(.medium))
      .foregroundStyle(item.serviceTone).lineLimit(1).help(item.serviceStatusLabel).layoutPriority(
        1)
    if !item["serverName"].text.isEmpty && item["serverName"].text != panel.list.server {
      Text(item["serverName"].text).font(.callout).foregroundStyle(.secondary).lineLimit(1)
    }
    if result.busy && !result.readingDetail {
      Text(result.phase).font(.callout).foregroundStyle(.secondary).lineLimit(1)
    }
  }
  @ViewBuilder private var metadata: some View {
    let info = ServiceFacts(item)
    let ports = info.ports.filter { !item["summary"].text.contains($0) }
    let sources = item.serviceEvidence
    if !info.paths.isEmpty {
      HStack(spacing: 6) {
        Image(systemName: "doc.text").imageScale(.small)
        ForEach(info.paths.prefix(2), id: \.self) { path in
          let label = info.paths.count > 1 ? (path as NSString).lastPathComponent : path
          if panel.canBrowse(path, original: original, store: store) {
            Button {
              panel.openFile(path, original: original, store: store)
            } label: {
              Text(label).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle)
            }
            .buttonStyle(.plain).workActionCursor()
            .foregroundStyle(!preview || hovering ? Color.accentColor : .primary)
            .help((store.session == nil ? "重新连接后" : "") + "打开目录或预览文件 · " + path)
            .accessibilityIdentifier("service.config." + path)
            if !preview {
              Button("在远程文件中定位", systemImage: "folder") {
                panel.openFile(path, original: original, store: store, action: .reveal)
              }.labelStyle(.iconOnly).buttonStyle(.borderless).workActionCursor()
                .help("在远程文件中定位 · " + path)
            }
          } else {
            Text(path).font(.callout.monospaced()).lineLimit(1)
              .truncationMode(.middle).textSelection(.enabled).help(path)
          }
        }
        if info.paths.count > 2 {
          Text("+\(info.paths.count - 2)").help(info.paths.dropFirst(2).joined(separator: "\n"))
        }
      }
    }
    if !ports.isEmpty {
      let rest = ports.count > 3 ? " +\(ports.count - 3)" : ""
      Text("端口  " + ports.prefix(3).joined(separator: ", ") + rest)
        .font(.callout.monospaced()).lineLimit(1).textSelection(.enabled)
        .help(ports.joined(separator: ", "))
    }
    if !sources.isEmpty {
      Text("验证来源  " + sources.prefix(2).joined(separator: " · "))
        .lineLimit(1).textSelection(.enabled).help(sources.joined(separator: " · "))
    }
  }
  private func detail() {
    panel.openDetail(original, store: store, fromCard: preview)
  }
  var specs: [JSON] {
    item["actions"].list.filter { spec in
      switch spec["action"].text {
      case "detail": false
      case "restart" where needsCheck: false
      case "view_config": item.directServiceConfig != nil
      case "view_logs":
        !item.isContainerService && ServiceLog(item, session: store.session ?? "") != nil
      default: true
      }
    }
  }
  var inlineCount: Int { compact ? 0 : item.isContainerService ? 2 : 1 }
  var needsCheck: Bool { item["target"]["kind"] == "unknown" }
  var controls: some View {
    let available = specs
    return HStack(alignment: .center, spacing: 5) {
      if result.busy && !result.readingDetail { ProgressView().controlSize(.small) }
      Button("详情") { detail() }.help("查看服务详情").workActionCursor()
        .focused(focusedRow, equals: original.serviceKey)
        .accessibilityLabel("查看 " + name + " 详情")
        .accessibilityIdentifier("service.detail." + original.serviceKey)
      if !live && store.session != nil {
        Button("重新核验", systemImage: "arrow.clockwise") {
          panel.run(original, action: "verify", store: store)
        }.workActionCursor().disabled(!panel.canVerify(original, store) || result.busy)
      }
      if live {
        actionButtons(Array(available.prefix(inlineCount)))
        if needsCheck && !compact { checkButtons }
      }
      if available.count > (live ? inlineCount : 0) || (needsCheck && (compact || !live)) {
        Menu {
          actionButtons(Array(available.dropFirst(live ? inlineCount : 0)))
          if needsCheck && (compact || !live) { checkButtons }
        } label: {
          Image(systemName: "ellipsis").frame(width: 20, height: 16)
        }
        .menuStyle(.button).menuIndicator(.hidden).fixedSize()
        .workActionCursor().accessibilityLabel("更多操作").help("更多操作")
      }
    }.controlSize(.regular)
  }
  @ViewBuilder var actions: some View {
    Button("在对话中追问", systemImage: "bubble.left") { panel.requestCheck(original, store) }
    Button("复制服务名", systemImage: "doc.on.doc") { store.copyInChat(name) }
    if !item["summary"].text.isEmpty {
      Button("复制摘要", systemImage: "doc.on.doc") { store.copyInChat(item["summary"].text) }
    }
    ForEach(panel.facts(original).paths, id: \.self) { path in
      if panel.canBrowse(path, original: original, store: store) {
        Button("在远程文件中定位 · " + (path as NSString).lastPathComponent, systemImage: "folder") {
          panel.openFile(path, original: original, store: store, action: .reveal)
        }
      }
      Button("复制路径 · " + (path as NSString).lastPathComponent, systemImage: "doc.on.doc") {
        store.copyInChat(path)
      }
    }
    Button("重新核验", systemImage: "arrow.clockwise") {
      panel.run(original, action: "verify", store: store)
    }.workActionCursor().disabled(!panel.canVerify(original, store) || result.busy)
    Divider()
    actionButtons(specs)
    if needsCheck { checkButtons }
  }
  @ViewBuilder private var checkButtons: some View {
    Button("检查", systemImage: "magnifyingglass") { panel.requestCheck(original, store) }
      .workActionCursor().disabled(!live || result.busy)
    Button("重启", systemImage: "arrow.clockwise") {
      panel.run(original, action: "restart", store: store)
    }.workActionCursor().disabled(true).help("重启目标待确认，请先检查")
  }
  @ViewBuilder private func actionButtons(_ options: [JSON]) -> some View {
    ForEach(options.indices, id: \.self) { i in
      let spec = options[i]
      ServiceActionButton(store: store, panel: panel, original: original, spec: spec)
    }
  }
}

// Both entry points use the same backend capabilities and approval state.
struct ServiceActionButton: View {
  let store: Workspace
  let panel: ServicePanel
  let original, spec: JSON
  var body: some View {
    let key = spec["action"].text
    let name =
      [
        "start": "启动", "stop": "停止", "restart": "重启", "reload": "重载", "test_config": "校验配置",
        "view_config": "查看配置", "view_logs": "实时日志",
      ][key] ?? key
    let icon =
      [
        "start": "play", "stop": "stop", "restart": "arrow.clockwise",
        "reload": "arrow.triangle.2.circlepath", "test_config": "checkmark.circle",
        "view_logs": "text.alignleft", "view_config": "doc.text",
      ][key] ?? "gearshape"
    Button(name, systemImage: icon, role: key == "stop" ? .destructive : nil) {
      panel.run(original, action: key, store: store)
    }.workActionCursor().disabled(
      panel.results[original.serviceKey]?.busy == true || !panel.enabled(key, original, store)
    )
    .accessibilityIdentifier("service.action." + key)
    .help(
      store.permission == "readonly" && ["start", "stop", "restart", "reload"].contains(key)
        ? "只读模式受限" : spec["disabledReason"].text.isEmpty ? name : spec["disabledReason"].text)
  }
}
