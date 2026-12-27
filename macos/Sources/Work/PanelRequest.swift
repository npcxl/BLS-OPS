import Foundation

/// Legacy Work replies can request one read-only inspector target. Never execute model text.
enum PanelRequest: Equatable {
  case output
  case directory(String)
  case logs(LogChoice)
  private static let pattern = #"\[\[panel:[^\]\n]+\]\]"#
  static func strip(_ text: String) -> String {
    guard text.contains("[[panel:") else { return text }
    return text.replacingOccurrences(of: pattern, with: "", options: .regularExpression)
      .trimmingCharacters(in: .whitespacesAndNewlines)
  }
  static func parse(_ text: String) -> Self? {
    guard let match = text.range(of: pattern, options: .regularExpression) else { return nil }
    let value = text[match].dropFirst(8).dropLast(2).trimmingCharacters(in: .whitespaces)
    if value == "output" { return .output }
    func path(_ input: String) -> String? {
      let p = input.trimmingCharacters(in: .whitespaces)
      guard ServiceDetailFacts.valid(p), p.utf16.count <= 512, !p.contains(where: \.isNewline)
      else { return nil }
      return p
    }
    if value.hasPrefix("files:"), let dir = path(String(value.dropFirst(6))) {
      return .directory(dir)
    }
    guard value.hasPrefix("logs:") else { return nil }
    let rest = value.dropFirst(5).trimmingCharacters(in: .whitespaces)
    var kind = ""
    var name = ""
    var namespace: String?
    var label = ""
    if rest.hasPrefix("{") {
      guard let json = try? JSONDecoder().decode([String: String].self, from: Data(rest.utf8))
      else { return nil }
      kind = json["kind"] ?? ""
      name = json[kind == "file" ? "path" : "name"] ?? ""
      namespace = json["namespace"]
      label = String((json["label"] ?? "").prefix(80))
    } else if rest.hasPrefix("/") {
      kind = "file"
      name = rest
    } else if let colon = rest.firstIndex(of: ":") {
      kind = String(rest[..<colon])
      name = String(rest[rest.index(after: colon)...])
      if ["k8s", "kubernetes"].contains(kind), let split = name.firstIndex(of: "/") {
        namespace = String(name[..<split])
        name = String(name[name.index(after: split)...])
      }
    }
    if kind == "kubernetes" { kind = "k8s" }
    if kind == "file", let file = path(name) {
      return .logs(LogChoice(kind: kind, target: file, description: label))
    }
    func validName(_ s: String) -> Bool {
      s.utf8.count <= 128 && !s.hasPrefix("-") && !s.isEmpty
        && s.range(of: #"[^a-zA-Z0-9._:@/+-]"#, options: .regularExpression) == nil
    }
    name = name.trimmingCharacters(in: .whitespaces)
    if namespace == "" { namespace = nil }
    guard ["docker", "journal", "k8s"].contains(kind), validName(name),
      namespace.map(validName) ?? true
    else { return nil }
    return .logs(
      LogChoice(
        kind: kind, target: name, namespace: kind == "k8s" ? namespace : nil, description: label))
  }

  func exists(runtime: OpsRuntime, session: String) async throws -> Bool {
    let args: Args = ["sessionId": .string(session)]
    switch self {
    case .output: return true
    case .directory(let path):
      return try await Self.fileKind(path, runtime, session) == "directory"
    case .logs(let source):
      switch source.kind {
      case "file": return try await Self.fileKind(source.target, runtime, session) == "file"
      case "docker":
        let snapshot = try await runtime.call("docker_snapshot", args)
        return snapshot["containers"].list.contains { $0["name"].text == source.target }
      case "journal":
        let unit = source.target.hasSuffix(".service") ? source.target : source.target + ".service"
        let units = try await runtime.call("service_list", args)
        return units.list.contains { $0["unit"].text == unit && $0["load"] != "not-found" }
      case "k8s":
        // Match a literal pod name in the namespace, never a command from a reply.
        guard
          [source.target, source.namespace ?? "default"].allSatisfy({
            $0.range(of: #"^[a-z0-9][a-z0-9.-]{0,127}$"#, options: .regularExpression) != nil
          })
        else { return false }
        let ns = source.namespace.map { " -n '" + $0 + "'" } ?? ""
        let command = "kubectl get pod '" + source.target + "'" + ns + " -o name"
        let result = try await runtime.call(
          "ssh_exec",
          [
            "sessionId": .string(session),
            "command": .string(command), "timeoutMs": 8000,
          ])
        return result["stdout"].text.trimmingCharacters(in: .whitespacesAndNewlines) == "pod/"
          + source.target
      default: return false
      }
    }
  }
  private static func fileKind(_ path: String, _ runtime: OpsRuntime, _ session: String)
    async throws -> String
  {
    _ = try await runtime.call("sftp_open", ["sessionId": .string(session)])
    let entry = try await runtime.call(
      "sftp_stat", ["sessionId": .string(session), "path": .string(path)])
    let kind = entry["kind"].text
    return kind == "dir" ? "directory" : kind
  }
}

struct PendingPanel {
  let session, task: String
  let action: PanelRequest
}

extension Workspace {
  func resolvePanel(
    _ request: PanelRequest, for row: ExtremeWorkspace, task: String, session: String
  ) {
    guard sessions[row.serverId] == session, !session.isEmpty,
      chats.contains(where: {
        $0.id == row.id && $0.serverId == row.serverId && $0.current?.id == task
      })
    else { return }
    let owner = row.id
    let generation = UUID()
    panelRequests[owner] = generation
    pendingPanels[owner] = nil
    Task { [weak self, runtime] in
      let result = PendingPanel(session: session, task: task, action: request)
      var failure: String?
      do {
        if try await !request.exists(runtime: runtime, session: session) {
          failure = "服务器上没有找到指定来源，请检查后重试。"
        }
      } catch { failure = error.localizedDescription }
      guard let self, self.panelRequests[owner] == generation,
        self.sessions[row.serverId] == session,
        self.chats.contains(where: {
          $0.id == owner && $0.serverId == row.serverId && $0.current?.id == task
        })
      else { return }
      self.panelRequests[owner] = nil
      if let failure {
        self.panelNote("无法打开右栏", failure, owner: owner, task: task)
        return
      }
      self.pendingPanels[owner] = result
      if self.selected == owner && self.page == .chat { self.consumePanel() }
    }
  }
  private func panelNote(_ title: String, _ detail: String, owner: String, task: String) {
    edit(owner) { row in
      guard let index = row.turns.firstIndex(where: { $0.id == task }) else { return }
      let notice = TurnNote(
        kind: "panel", title: title, detail: detail, position: row.turns[index].steps.count)
      row.turns[index].notes = (row.turns[index].notes ?? []) + [notice]
    }
  }
  func consumePanel() {
    guard let pending = pendingPanels.removeValue(forKey: selected),
      pending.session == session, let turn = chat?.current, turn.id == pending.task
    else { return }
    switch pending.action {
    case .output:
      panelNote("已打开", "命令输出", owner: selected, task: turn.id)
      if let index = turn.steps.indices.last(where: { turn.steps[$0]["category"] != "internal" }) {
        showOutput(turn, turn.stepKey(index))
      } else {
        outputTargets[selected] = nil
        outputMode.insert(selected)
        inspect(.terminal)
      }
    case .directory(let path):
      remoteFolder = (selected, pending.session, path)
      inspect(.files)
    case .logs(let source):
      panelNote("已打开", source.label + " 日志", owner: selected, task: turn.id)
      serviceLog = ServiceLog(source, session: pending.session)
      inspect(.logs)
    }
  }
}
