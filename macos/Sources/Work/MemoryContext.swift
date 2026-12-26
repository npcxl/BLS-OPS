import CryptoKit
import Foundation

/// Matches the Work recovery-v1 identity. Never recall a general "last fix"
/// for a server. The request, target and expiry must all match.
enum MemoryContext {
  static let source = "observed:recovery-v1"
  static let lifetime: Int64 = 30 * 86_400_000

  static func key(server: String, prompt: String) -> String? {
    guard !server.isEmpty, prompt.utf16.count <= 4096 else { return nil }
    let goal = prompt.precomposedStringWithCanonicalMapping
      .trimmingCharacters(in: .whitespacesAndNewlines)
      .replacingOccurrences(
        of: #"^(?:麻烦|请)?你?(?:帮我|给我|替我)?\s*"#, with: "", options: .regularExpression
      )
      .replacingOccurrences(
        of: #"^(?:查看|看看|查询|查一下|看一下|检查)(?:一下)?\s*"#, with: "查看", options: .regularExpression
      )
      .replacingOccurrences(of: #"(?i)^please\s+"#, with: "", options: .regularExpression)
      .replacingOccurrences(of: #"[。！？?!]+$"#, with: "", options: .regularExpression)
      .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
      .trimmingCharacters(in: .whitespaces)
    guard goal.utf16.count >= 3,
      !["继续执行", "再来一次", "重试一下", "再试一次", "try again", "continue", "retry"].contains(
        goal.lowercased())
    else { return nil }
    let encoder = JSONEncoder()
    encoder.outputFormatting = .withoutEscapingSlashes
    guard let data = try? encoder.encode([server, goal]) else { return nil }
    return "recovery:" + SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
  }

  static func load(_ runtime: OpsRuntime, server: String, workspace: String, prompt: String)
    async throws -> String
  {
    guard !UserDefaults.standard.bool(forKey: "work.memoryOff") else { return "" }
    let id =
      UserDefaults.standard.bool(forKey: "work.recoveryOff")
      ? nil : key(server: server, prompt: prompt)
    let matches = try await runtime.invoke(
      "extreme_memory_context",
      [
        "serverId": .string(server), "workspaceId": .string(workspace),
        "recoveryId": id.map(JSON.string) ?? .null,
      ], as: [ExtremeMemory].self)
    let local = try await runtime.invoke("extreme_memory_list", as: [ExtremeMemory].self)
      .filter {
        $0.scope == "server" && $0.serverId == server && $0.workspaceId == nil
          && $0.source == "user"
      }
    let global = matches.filter { $0.scope == "global" && !$0.source.hasPrefix("observed:") }
    var lines = (local + global).prefix(20).map(\.content)
    let now = Int64(Date.now.timeIntervalSince1970 * 1000)
    if let m = matches.first(where: {
      $0.id == id && $0.source == source && $0.serverId == server && $0.scope == "server"
        && $0.workspaceId == nil
    }),
      m.updatedAt > now - lifetime, m.updatedAt <= now,
      m.content.range(
        of: #"^[a-zA-Z0-9_. <>…-]{1,180} → [a-zA-Z0-9_. <>…-]{1,180}$"#, options: .regularExpression
      ) != nil,
      !sensitive(m.content)
    {
      lines.append("本机操作经验（失败 → 成功）\(m.content)。仅供参考，省略的参数须重新核实，仍须检查目标、权限和审批。")
    }
    return lines.joined(separator: "\n")
  }

  private static func sensitive(_ text: String) -> Bool {
    text.range(
      of:
        #"(?i)secret|passwd|password|token|authorization|bearer|credential|api[-_]?key|private[-_]?key|cookie|login|auth|identity|ssh|sudo|doas|\bsu\b"#,
      options: .regularExpression) != nil
  }

  // Learn a conservative subset of verified corrections. Keep only the tool,
  // known verbs and option names. Never store arguments or stdout in a hint.
  private static func method(_ step: JSON, server: String) -> (String, [String])? {
    let command = step["command"].text
    guard step["tool"] == "run_shell", step["category"] == "executed", step["childId"] == .null,
      !step["stale"].flag, step["blocked"] == .null, step["risk"] == "read",
      step["serverId"] == .null || step["serverId"].text == server,
      command.utf8.count <= 160, !sensitive(command),
      command.range(
        of: #"^[a-z][a-z0-9._-]{0,31}(?: +[a-zA-Z0-9_.-]{1,40})*$"#, options: .regularExpression)
        != nil
    else { return nil }
    let words = command.split(separator: " ").map(String.init)
    guard let tool = words.first else { return nil }
    var labels = [tool]
    var targets = [String]()
    for word in words.dropFirst() {
      if [
        "status", "list", "ls", "show", "get", "describe", "inspect", "info", "stats", "ps", "logs",
        "top", "version", "help", "check", "test", "config", "validate",
      ].contains(word)
        || word.range(
          of: #"^(--[a-z][a-z-]{0,26}|-[a-zA-Z0-9]{1,6})$"#, options: .regularExpression) != nil
      {
        labels.append(word)
      } else {
        labels.append("<…>")
        targets.append(word)
      }
    }
    return (labels.joined(separator: " "), targets)
  }
  static func learn(_ snapshot: AgentSnapshot, server: String, prompt: String) -> ExtremeMemory? {
    guard snapshot.status == "success", snapshot.outcome?["level"] == "verified",
      let id = key(server: server, prompt: prompt), snapshot.steps.count > 1
    else { return nil }
    let steps = snapshot.steps
    for i in (1..<steps.count).reversed() {
      let from = steps[i - 1]
      let to = steps[i]
      guard from["state"] == "failed", to["state"] == "success",
        let code = Int(from["exitCode"].text), code != 0, to["exitCode"] == 0,
        from["cwd"] == to["cwd"], from["sessionId"] == to["sessionId"],
        from["planStepId"] == to["planStepId"],
        let oldIndex = Int(from["index"].text), Int(to["index"].text) == oldIndex + 1,
        let a = method(from, server: server), let b = method(to, server: server),
        a.1 == b.1, a.0 != b.0, a.0.split(separator: " ").first == b.0.split(separator: " ").first,
        !steps.dropFirst(i + 1).contains(where: {
          $0["state"] == "failed" && $0["command"] == to["command"]
        })
      else { continue }
      let summary = a.0 + " → " + b.0
      return ExtremeMemory(
        id: id, title: String(summary.prefix(120)), content: summary, scope: "server",
        source: source, serverId: server, updatedAt: snapshot.updatedAt)
    }
    return nil
  }
}
