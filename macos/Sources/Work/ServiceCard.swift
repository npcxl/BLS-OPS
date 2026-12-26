import SwiftUI

struct ServiceCard: View {
  let store: Workspace
  @Bindable var panel: ServicePanel
  var compact = false
  var preview = true
  static let previewCount = 6
  var body: some View {
    let matches = panel.matching
    let rows = panel.visible
    let all = panel.list.items.count
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 8) {
        Image(systemName: "server.rack")
          .font(.callout.weight(.medium))
          .foregroundStyle(.secondary)
          .frame(width: 24, height: 24)
          .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
        Text(panel.list.title).font(.headline).lineLimit(1)
        Text(rows.count == all ? String(all) : "\(rows.count)/\(all)")
          .font(.caption.monospacedDigit().weight(.medium))
          .foregroundStyle(.secondary)
          .padding(.horizontal, 7)
          .padding(.vertical, 2)
          .background(Color.primary.opacity(0.06), in: Capsule())
        Spacer(minLength: 0)
        if !panel.list.server.isEmpty {
          Text(panel.list.server)
            .font(.caption.weight(.medium))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(Color.primary.opacity(0.045), in: Capsule())
            .lineLimit(1)
        }
        if store.permission == "readonly" {
          Text("只读模式")
            .font(.caption)
            .foregroundStyle(.orange)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(Color.orange.opacity(0.10), in: Capsule())
        }
        if preview {
          Button("在右侧查看", systemImage: "sidebar.right") { store.inspectServices(panel) }
            .labelStyle(.iconOnly)
            .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
            .foregroundStyle(.secondary)
            .help("在右侧查看")
        }
      }.font(.callout).padding(.horizontal, 6).padding(.top, 4).padding(.bottom, 2)
      if all >= Self.previewCount || !panel.query.isEmpty || panel.filter != .all {
        HStack(spacing: 8) {
          search
          filters(matches)
        }
      }
      if rows.isEmpty {
        VStack(spacing: 8) {
          Text(all == 0 ? "本次未返回服务记录" : "没有匹配当前筛选条件的服务").foregroundStyle(.secondary)
          if all > 0 {
            Button("清除筛选") {
              panel.query = ""
              panel.filter = .all
            }
          }
        }.multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 16)
      } else {
        VStack(alignment: .leading, spacing: 6) {
          let shown = Array(
            rows.prefix(preview && !panel.expanded ? Self.previewCount : rows.count))
          ForEach(Array(shown.enumerated()), id: \.element.serviceKey) { idx, item in
            if idx > 0 { Divider().padding(.horizontal, 4) }
            ServiceItem(store: store, panel: panel, original: item, compact: compact)
          }
        }
        if preview && rows.count > Self.previewCount {
          Button(panel.expanded ? "收起服务" : "展开全部 \(rows.count) 个服务") {
            panel.expanded.toggle()
          }.buttonStyle(.borderless).font(.callout).foregroundStyle(.secondary).frame(
            maxWidth: .infinity
          ).padding(.bottom, 4)
        }
      }
    }.padding(4).frame(maxWidth: .infinity, alignment: .leading)
      .modifier(CardGrouping(enabled: preview))
      .accessibilityElement(children: .contain).accessibilityIdentifier("service-list-card")
  }
  var search: some View {
    WorkSearchField("搜索服务名或摘要", text: $panel.query).controlSize(.large)
      .accessibilityIdentifier("service.search")
  }
  func statusOptions(_ rows: [JSON]) -> [(filter: ServiceFilter, label: String)] {
    let counts = Dictionary(grouping: rows, by: { ServiceFilter.group(panel.value($0)) })
    let keys = ServiceFilter.allCases.filter { key in
      counts[key] != nil || [.running, .issue, .all, panel.filter].contains(key)
    }
    return keys.map { key in
      let count = key == .all ? rows.count : (counts[key]?.count ?? 0)
      return (key, "\(key.rawValue) \(count)")
    }
  }
  func filters(_ rows: [JSON]) -> some View {
    Picker("服务状态", selection: $panel.filter) {
      ForEach(statusOptions(rows), id: \.filter) { option in
        Text(option.label).tag(option.filter)
      }
    }.pickerStyle(.menu).labelsHidden().fixedSize()
      .accessibilityIdentifier("service.filter")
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
}
private struct ServiceItem: View {
  let store: Workspace
  let panel: ServicePanel
  let original: JSON
  let compact: Bool
  @State private var showSources = false
  var item: JSON { panel.value(original) }
  var info: ServiceFacts { ServiceFacts(item) }
  var live: Bool { panel.live(original, store) }
  var name: String { item["name"].text }
  var result: ServiceResult { panel.results[original.serviceKey] ?? ServiceResult() }
  var statusSymbol: String {
    switch item["status"].text {
    case "running", "enabled": "checkmark.circle.fill"
    case "failed": "xmark.circle.fill"
    case "restarting", "degraded": "exclamationmark.triangle.fill"
    default: "minus.circle"
    }
  }
  var tone: Color {
    switch item["status"].text {
    case "running", "enabled": .green
    case "failed": .red
    case "restarting", "degraded": .orange
    default: .secondary
    }
  }
  var title: String {
    let raw = item["statusText"].text
    return raw.isEmpty ? (item["status"].text.isEmpty ? "未知" : item["status"].text) : raw
  }
  var management: String {
    let custom = item["managedLabel"].text
    return custom.isEmpty ? item["kind"].text : custom
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if compact {
        contentHeader
        controls
      } else {
        HStack(alignment: .top, spacing: 12) {
          contentHeader.layoutPriority(1)
          Spacer(minLength: 0)
          controls.fixedSize()
        }
      }
      if !item["summary"].text.isEmpty && panel.checked[original.serviceKey] == nil {
        Text(item["summary"].text)
          .font(.callout)
          .foregroundStyle(.primary.opacity(0.9))
          .lineLimit(compact ? 3 : 2)
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
          .contentShape(Rectangle())
          .onTapGesture { detail() }
      }
      if !info.paths.isEmpty || !info.ports.isEmpty || !info.sources.isEmpty {
        metadataBox
      }
      if !live && store.session != nil && result.phase.isEmpty {
        HStack(spacing: 5) {
          Image(systemName: "clock.arrow.circlepath").imageScale(.small)
          Text("历史快照 · 点击「重新核验」确认当前状态并解锁操作")
        }
        .font(.caption)
        .foregroundStyle(.secondary)
      }
      if !result.phase.isEmpty {
        Label(result.phase, systemImage: "clock").foregroundStyle(.secondary)
      }
      if !result.execution.isEmpty { Text(result.execution).textSelection(.enabled) }
      if !result.verification.isEmpty { Text(result.verification).foregroundStyle(.secondary) }
      if !result.error.isEmpty { WorkIssue(result.error).textSelection(.enabled) }
    }
    .font(.callout)
    .padding(.horizontal, 10)
    .padding(.vertical, 10)
    .contentShape(Rectangle())
    .contextMenu { actions }
  }
  private var serviceName: some View {
    Text(name)
      .font(.body.monospaced().weight(.semibold))
      .foregroundStyle(Color(nsColor: WorkChatColor.body))
      .lineLimit(1)
      .truncationMode(.middle)
      .textSelection(.enabled)
      .help(name)
  }
  @ViewBuilder private var statusLabels: some View {
    if !management.isEmpty {
      Text(management)
        .font(.caption.weight(.medium))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 5))
        .lineLimit(1)
    }
    HStack(spacing: 4) {
      Image(systemName: statusSymbol)
        .font(.system(size: 11))
        .foregroundStyle(tone)
      Text(title)
        .font(.caption.weight(.medium))
        .foregroundStyle(tone == .secondary ? Color.secondary : Color.primary)
    }
    .padding(.horizontal, 7)
    .padding(.vertical, 2)
    .background(tone.opacity(0.11), in: Capsule())
    .lineLimit(1)
    .help(title)
    .layoutPriority(1)
    if !item["serverName"].text.isEmpty && item["serverName"].text != panel.list.server {
      Text(item["serverName"].text).font(.caption).foregroundStyle(.secondary).lineLimit(1)
    }
  }
  private var contentHeader: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 7) {
        serviceName
        statusLabels
      }.fixedSize(horizontal: true, vertical: false)
      VStack(alignment: .leading, spacing: 5) {
        serviceName
        HStack(spacing: 6) { statusLabels }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .contentShape(Rectangle())
    .onTapGesture { detail() }
  }
  private var metadataBox: some View {
    VStack(alignment: .leading, spacing: 6) {
      if !info.paths.isEmpty {
        ForEach(info.paths.prefix(2), id: \.self) { path in
          factRow("配置") {
            HStack(spacing: 6) {
              if live {
                Button {
                  guard let session = store.session, live else { return }
                  store.remoteFolder = (session, (path as NSString).deletingLastPathComponent)
                  store.inspect(.files)
                } label: {
                  Label(path, systemImage: "folder").font(.caption.monospaced())
                    .lineLimit(1).truncationMode(.middle)
                }.buttonStyle(.borderless).help("在文件面板中打开：" + path)
              } else {
                Label(path, systemImage: "doc.text").font(.caption.monospaced())
                  .foregroundStyle(.primary.opacity(0.85))
                  .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
              }
              Spacer(minLength: 4)
              Button("复制路径", systemImage: "doc.on.doc") { copyText(path) }
                .labelStyle(.iconOnly)
                .buttonStyle(WorkHoverIconButtonStyle(width: 20, height: 20))
                .foregroundStyle(.secondary)
                .help("复制配置路径")
            }
          }
        }
      }
      if !info.ports.isEmpty {
        factRow("端口") {
          HStack(spacing: 6) {
            ForEach(info.ports.prefix(4), id: \.self) { port in
              Text(port)
                .font(.caption.monospaced().weight(.medium))
                .foregroundStyle(.primary.opacity(0.88))
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 5))
            }
          }
        }
      }
      if !info.sources.isEmpty {
        factRow("依据") {
          VStack(alignment: .leading, spacing: 3) {
            let shown = showSources ? info.sources : Array(info.sources.prefix(1))
            ForEach(shown, id: \.self) { src in
              HStack(alignment: .top, spacing: 5) {
                Image(systemName: "checkmark.circle")
                  .font(.system(size: 10))
                  .foregroundStyle(.secondary)
                  .padding(.top, 2)
                Text(src)
                  .font(.caption)
                  .foregroundStyle(.secondary)
                  .lineLimit(showSources ? nil : 1)
                  .truncationMode(.tail)
                  .textSelection(.enabled)
              }
            }
            if info.sources.count > 1 {
              Button(showSources ? "收起依据" : "查看全部 \(info.sources.count) 项依据") {
                showSources.toggle()
              }
              .buttonStyle(.borderless)
              .font(.caption)
              .foregroundStyle(Color.accentColor)
            }
          }
        }
      }
    }
    .padding(.horizontal, 10)
    .padding(.vertical, 8)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(
      RoundedRectangle(cornerRadius: 8, style: .continuous)
        .fill(Color.primary.opacity(0.028))
    )
    .overlay(
      RoundedRectangle(cornerRadius: 8, style: .continuous)
        .stroke(Color.primary.opacity(0.065), lineWidth: 1)
    )
  }
  @ViewBuilder private func factRow<Content: View>(
    _ label: String, @ViewBuilder content: () -> Content
  ) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      Text(label)
        .font(.caption.weight(.medium))
        .foregroundStyle(.secondary)
        .frame(width: 34, alignment: .leading)
      content()
        .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
  func detail() {
    if panel.enabled("detail", original, store) {
      panel.run(original, action: "detail", store: store)
    } else {
      store.inspectServices(panel, selected: original.serviceKey)
    }
  }
  var controls: some View {
    HStack(spacing: 5) {
      if result.busy { ProgressView().controlSize(.small) }
      Button("详情") { detail() }.help("查看服务详情").accessibilityLabel(
        "查看 " + name + " 详情")
      if store.session != nil {
        if !live {
          Button("重新核验", systemImage: "arrow.clockwise") {
            panel.run(original, action: "verify", store: store)
          }
          .disabled(!panel.canVerify(original, store)).help(
            store.session == nil ? "请先连接服务器" : "重新核验当前服务")
        } else if item["actions"].list.contains(where: { $0["action"] == "restart" }) {
          Button("重启", systemImage: "arrow.clockwise") {
            panel.run(original, action: "restart", store: store)
          }
          .disabled(!panel.enabled("restart", original, store)).help(
            store.permission == "readonly" ? "只读模式受限" : "重启 " + name)
        } else {
          Button("检查", systemImage: "magnifyingglass") { panel.requestCheck(original, store) }
        }
        Menu {
          actions
        } label: {
          Image(systemName: "ellipsis")
            .foregroundStyle(.secondary)
        }
        .menuStyle(.button)
        .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
        .menuIndicator(.hidden)
        .fixedSize()
        .help("更多操作")
        .accessibilityLabel("更多操作")
      }
    }.disabled(result.busy).controlSize(.small)
  }
  @ViewBuilder var actions: some View {
    Button("在对话中追问", systemImage: "bubble.left") { panel.requestCheck(original, store) }
    Button("复制服务名", systemImage: "doc.on.doc") { copyText(name) }
    Button("重新核验", systemImage: "arrow.clockwise") {
      panel.run(original, action: "verify", store: store)
    }
    .disabled(!panel.canVerify(original, store) || result.busy)
    Divider()
    if !live && store.session != nil {
      Section("需先「重新核验」才可执行操作") {
        actionButtons
      }
    } else {
      actionButtons
    }
  }
  @ViewBuilder private var actionButtons: some View {
    ForEach(item["actions"].list.indices, id: \.self) { n in
      let spec = item["actions"].list[n]
      let key = spec["action"].text
      if key != "detail" {
        ServiceActionButton(store: store, panel: panel, original: original, spec: spec)
      }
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
    Button(name, systemImage: icon) {
      panel.run(original, action: key, store: store)
    }.disabled(
      panel.results[original.serviceKey]?.busy == true || !panel.enabled(key, original, store)
    )
    .accessibilityIdentifier("service.action." + key)
    .help(spec["disabledReason"].text.isEmpty ? name : spec["disabledReason"].text)
  }
}
