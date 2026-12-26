import SwiftUI

/// The popover and the compact reading use the same budget as the request.
/// Older snapshots can omit the report, in which case only used is available.
struct ContextReading {
  let budget, total, before, after: Int
  let historyOnly: Bool
  let trimmed: Bool
  let parts: [(label: String, count: Int)]
  init(_ source: JSON) {
    func amount(_ value: JSON) -> Int { max(0, Int(value.text) ?? 0) }
    let report = source["report"]
    let breakdown = source["breakdown"]
    let history = source["source"].text == "database-history"
    let compacted = source["compaction"] != .null
    let sent = amount(report["afterTokens"] == .null ? source["used"] : report["afterTokens"])
    let original = report["beforeTokens"] == .null ? sent : amount(report["beforeTokens"])
    let counted = compacted || history || source["source"].text == "database" ? sent : original
    budget = amount(source["budget"])
    historyOnly = history
    total = counted
    before = original
    after = sent
    trimmed =
      !compacted && ["slimmed", "folded", "droppedUnits"].contains { amount(report[$0]) > 0 }
    var rows = [("会话历史", amount(breakdown["history"]))]
    if !history { rows.append(("系统提示", amount(breakdown["system"]))) }
    rows.append((history ? "结果摘要" : "工具调用与结果", amount(breakdown["tools"])))
    if counted > sent { rows.append(("本轮未发送", counted - sent)) }
    parts =
      breakdown != .null && rows.reduce(0.0, { $0 + Double($1.1) }) == Double(counted) ? rows : []
  }
  var ratio: Double { budget > 0 ? Double(total) / Double(budget) : 0 }
  var symbol: String {
    let level = ratio <= 0 ? 0 : ratio < 0.42 ? 33 : ratio < 0.58 ? 50 : ratio < 0.92 ? 67 : 100
    return "gauge.with.dots.needle.\(level)percent"
  }
  var tint: Color { ratio >= 0.92 ? .red : (ratio >= 0.75 || trimmed ? .orange : .accentColor) }
  var percent: String {
    if ratio > 0 && ratio < 0.01 { return "<1%" }
    let value = (ratio * 100).rounded()
    return value > 999 ? "999%+" : "\(Int(value))%"
  }
  var summary: String {
    guard budget > 0 else { return "暂无上下文用量" }
    let pct = ratio > 0 && ratio < 0.001 ? "<0.1" : String(format: "%.1f", ratio * 100)
    return (historyOnly ? "历史消息" : "当前上下文")
      + "约 \(total.formatted()) / \(budget.formatted()) Token（\(pct)%）"
  }
}

enum ContextBudget {
  static func label(_ n: Int) -> String {
    if n <= 0 { return "0" }
    if n % 1_000_000 == 0 { return "\(n/1_000_000)M" }
    if n >= 1_048_576 { return "\(Int((Double(n)/1_048_576).rounded()))M" }
    return n < 1024 ? "\(n)" : "\(Int((Double(n)/1024).rounded()))K"
  }
  static func options(_ values: [Int]) -> [Int] {
    var seen = Set<String>()
    return values.sorted().filter { $0 >= 16384 && seen.insert(label($0)).inserted }
  }
  static func match(_ value: Int?, in options: [Int]) -> Int? {
    guard let value else { return nil }
    return options.first { label($0) == label(value) }
  }
}

extension Workspace {
  /// Clear the current workspace only. Deleting archived tasks belongs to
  /// explicit task deletion, never to clearing the model's context.
  func clearConversation(_ id: String) {
    guard let row = chats.first(where: { $0.id == id }), !row.isDemo, !deletionBlocked(row) else {
      return
    }
    if selected == id {
      focusedHistory = nil
      turnFocus = nil
      review = nil
    }
    autoQueue.remove(id)
    servicePanels = servicePanels.filter { $0.key.owner != id }
    trayStates[id] = nil
    readingPositions[id] = nil
    expandedRows[id] = nil
    pendingChange[id] = nil
    media[id] = nil
    uploads[id] = nil
    composeProjects[id] = nil
    for turn in row.turns {
      snapshots[turn.id] = nil
      dbReplies[turn.id] = nil
    }
    edit(id) {
      $0.turns = []
      if $0.customTitle != true { $0.title = "新任务" }
      $0.draftContext?.references = []
    }
  }
}
