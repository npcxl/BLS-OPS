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
    let target = service["target"]
    var unique = Set<String>()
    paths = (hostConfigs + info.paths).filter {
      Self.valid($0) && !missing.contains($0) && unique.insert($0).inserted
    }
    var candidates = Set(paths + configs.map { $0["path"].text })
    if let direct = service.directServiceConfig { candidates.insert(direct) }
    for key in info.targets {
      if let path = Self.targetPath(target, field: key) { candidates.insert(path) }
    }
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
    path.hasPrefix("/") && !path.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains)
      && !path.split(separator: "/").contains("..")
  }

  static func targetPath(_ target: JSON, field: String) -> String? {
    // A container's working directory or config is not a location on the SFTP host.
    let path = target[field].text
    guard valid(path) else { return nil }
    switch (target["kind"].text, field) {
    case ("compose", "workingDir"), ("pm2", "cwd"), ("pm2", "execPath"),
      ("cron", "sourcePath"), ("apache", "binary"):
      return path
    case (_, "configPath") where ["nginx_instance", "nginx_site", "supervisor", "caddy",
      "apache", "haproxy", "traefik"].contains(target["kind"].text)
      && target["managedBy"] != "docker":
      return path
    default: return nil
    }
  }
  static func source(_ field: JSON, section: String, kind: String) -> String? {
    let label = field["label"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let value = field["value"].text
    guard field["state"] != "unavailable" else { return nil }
    if section == "mounts" {
      guard ["docker", "compose", "nginx_instance"].contains(kind),
        ["bind", "volume"].contains(where: { label.lowercased().hasPrefix($0) }),
        let split = value.range(of: #"->|→"#, options: .regularExpression),
        !value[split.upperBound...].trimmingCharacters(in: .whitespaces).isEmpty
      else { return nil }
      let host = value[..<split.lowerBound].trimmingCharacters(in: .whitespaces)
      return valid(host) ? host : nil
    }
    if label == "工作目录", ["docker", "podman"].contains(kind) { return nil }
    return ["项目目录", "工作目录", "入口脚本", "主配置"].contains(label) && valid(value) ? value : nil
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
    let canOpen = panel.canBrowse(path, original: original, store: store)
    let prefix = store.session == nil ? "重新连接后" : ""
    HStack(spacing: 6) {
      if canOpen {
        Button {
          panel.openFile(path, original: original, store: store)
        } label: {
          Text(path).font(.callout.monospaced()).multilineTextAlignment(.leading).textSelection(
            .disabled)
        }
        .buttonStyle(.link).workActionCursor()
        .help(prefix + "打开目录或预览文件 · " + path)
        .accessibilityIdentifier("service.path." + path)
        .contextMenu {
          Button("打开", systemImage: "arrow.up.forward.square") {
            panel.openFile(path, original: original, store: store)
          }
          Button("在远程文件中定位", systemImage: "folder") { reveal() }
          Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(path) }
        }
      } else {
        Text(path).font(.callout.monospaced()).textSelection(.enabled)
      }
      Spacer(minLength: 0)
      if canOpen {
        Button("在远程文件中定位", systemImage: "folder") { reveal() }
          .labelStyle(.iconOnly).buttonStyle(.borderless).workActionCursor()
          .help(prefix + "在远程文件中定位 · " + path)
          .accessibilityIdentifier("service.reveal." + path)
      }
      Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(path) }
        .buttonStyle(.borderless).labelStyle(.iconOnly).workActionCursor().help("复制路径")
    }
  }
  private func reveal() {
    panel.openFile(path, original: original, store: store, action: .reveal)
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
