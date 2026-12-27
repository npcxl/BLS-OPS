import SwiftUI

struct ServiceDetailFacts {
  let configs: [JSON]
  let paths: [String]
  let ports: [String]
  let evidence: [String]
  let links: Set<String>
  let unavailable: Set<String>
  let kind: String

  init(_ service: JSON, _ detail: JSON) {
    let info = ServiceFacts(service)
    let sections = detail["sections"].list
    let kind = detail["kind"].text.isEmpty ? service["kind"].text : detail["kind"].text
    self.kind = kind
    let configs = sections.filter { $0["kind"] == "config-files" }.flatMap { $0["items"].list }
    self.configs = configs
    let missing = Set(configs.filter { $0["state"] == "unavailable" }.map { $0["path"].text })
    unavailable = missing
    let hostConfigs = configs.filter {
      kind == "compose" && $0["label"] == "Compose 配置" && $0["readable"].flag
    }
    .map { $0["path"].text }
    var unique = Set<String>()
    paths = (hostConfigs + info.paths).filter {
      Self.valid($0) && !missing.contains($0) && unique.insert($0).inserted
    }
    var candidates = Set(paths + configs.map { $0["path"].text })
    if let direct = service.directServiceConfig { candidates.insert(direct) }
    var livePorts = [String]()
    var verified = [String]()
    for section in sections {
      for field in section["fields"].list {
        let label = field["label"].text
        let value = field["value"].text
        if section["kind"] == "ports", !label.isEmpty || !value.isEmpty {
          if value.isEmpty {
            livePorts.append(label)
          } else if label.isEmpty || value == label || label.hasPrefix("端口 ") {
            livePorts.append(value)
          } else {
            livePorts.append(value + " → " + label)
          }
        }
        if section["kind"] == "overview", label == "验证来源", !value.isEmpty { verified.append(value) }
        if let path = Self.source(field, section: section["kind"].text, kind: kind) {
          candidates.insert(path)
        }
      }
    }
    links = Set(candidates.filter { Self.valid($0) && !missing.contains($0) })
    ports = livePorts.isEmpty ? info.ports : livePorts
    evidence = verified.isEmpty ? info.sources : verified
  }
  static func valid(_ path: String) -> Bool {
    path.hasPrefix("/") && !path.contains("\0") && !path.split(separator: "/").contains("..")
  }
  static func source(_ field: JSON, section: String, kind: String) -> String? {
    let label = field["label"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let value = field["value"].text
    if section == "mounts" {
      guard ["docker", "compose", "nginx_instance"].contains(kind),
        ["bind", "volume"].contains(where: { label.lowercased().hasPrefix($0) }),
        let split = value.range(of: #"->|→"#, options: .regularExpression),
        !value[split.upperBound...].trimmingCharacters(in: .whitespaces).isEmpty
      else { return nil }
      let host = value[..<split.lowerBound].trimmingCharacters(in: .whitespaces)
      return valid(host) ? host : nil
    }
    return ["项目目录", "工作目录", "入口脚本"].contains(label) && valid(value) ? value : nil
  }
}

extension ServicePanel {
  func facts(_ original: JSON) -> ServiceDetailFacts {
    ServiceDetailFacts(value(original), details[original.serviceKey] ?? .null)
  }
  func logSource(_ original: JSON, store: Workspace) -> ServiceLog? {
    guard list.items.contains(original), live(original, store), let session = store.session else {
      return nil
    }
    let item = value(original)
    if let spec = item["actions"].list.first(where: { $0["action"] == "view_logs" }),
      !spec["enabled"].flag
    {
      return nil
    }
    return ServiceLog(item, session: session)
  }
  func openLogs(_ original: JSON, store: Workspace) {
    guard let source = logSource(original, store: store) else { return }
    store.serviceLog = source
    store.inspect(.logs)
  }
}

struct DetailPath: View {
  let store: Workspace
  let panel: ServicePanel
  let original: JSON
  let path: String
  var body: some View {
    HStack(spacing: 6) {
      if panel.live(original, store), panel.facts(original).links.contains(path) {
        Button {
          panel.openFile(path, original: original, store: store)
        } label: {
          Text(path).font(.callout.monospaced()).multilineTextAlignment(.leading).textSelection(
            .disabled)
        }.buttonStyle(.link).help("在远程文件中打开 " + path)
          .accessibilityIdentifier("service.path." + path)
      } else {
        Text(path).font(.callout.monospaced()).textSelection(.enabled)
      }
      Spacer(minLength: 0)
      Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(path) }
        .buttonStyle(.borderless).labelStyle(.iconOnly).help("复制路径")
    }
  }
}

struct ServiceDetailSection<Content: View>: View {
  let title: String
  @State private var expanded: Bool
  let content: Content
  init(title: String, initiallyOpen: Bool, @ViewBuilder content: () -> Content) {
    self.title = title
    self._expanded = State(initialValue: initiallyOpen)
    self.content = content()
  }
  var body: some View {
    DisclosureGroup(title, isExpanded: $expanded) { content }
  }
}
