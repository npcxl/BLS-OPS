import SwiftUI

enum WorkCommand: String, CaseIterable {
  case inspect, logs, diff, permissions, mcp, clear, new
  func label(_ target: DatabaseTarget?) -> String {
    let name: String
    switch self {
    case .inspect:
      name = target == nil ? "巡检这台服务器，给出结论" : target?.engine == "redis" ? "检查键数量和过期时间分布" : "列出数据库和表"
    case .logs: name = "排查最近的错误日志"
    case .diff: name = "查看文件变更"
    case .permissions: name = "管理权限"
    case .mcp: name = "管理 MCP 连接"
    case .clear: name = "清空对话"
    case .new: name = "新建任务"
    }
    return "/" + rawValue + "  " + name
  }
  @MainActor static func suggestions(_ row: ExtremeWorkspace?) -> [String] {
    allCases.filter {
      if row?.database != nil && [.logs, .diff].contains($0) { return false }
      if row?.isDemo == true && [.clear, .diff].contains($0) { return false }
      if row?.current?.active == true && [.clear, .new].contains($0) { return false }
      if $0 == .clear && row?.turns.isEmpty != false { return false }
      return true
    }.map { $0.label(row?.database) }
  }
  @MainActor func apply(_ store: Workspace) -> String {
    switch self {
    case .inspect, .logs:
      return String(label(store.chat?.database).dropFirst(rawValue.count + 3)) + " "
    case .diff: store.inspect(.changes)
    case .permissions: store.page = .permissions
    case .mcp: store.page = .mcp
    case .clear:
      if let row = store.chat, !row.isDemo, row.current?.active != true {
        store.remove([row], clearOnly: true)
      }
    case .new: store.creating = true
    }
    return ""
  }
}
extension Workspace {
  func shouldQueue(_ row: ExtremeWorkspace, option: Bool, hasMedia: Bool = false) -> Bool {
    if queueConstraint(row, hasMedia: hasMedia, hasMaterial: row.context.hasMaterial) != nil {
      return true
    }
    return !option
      && (row.queueWhileBusy ?? UserDefaults.standard.object(forKey: "sendQueue") as? Bool ?? true)
  }
  func queueConstraint(_ row: ExtremeWorkspace, hasMedia: Bool, hasMaterial: Bool) -> String? {
    let state = snapshots[row.current?.id ?? ""]
    if row.current?.status == "waiting" || state?.pendingQuestion != nil
      || state?.pendingApproval != nil
    {
      return "等待确认或回答，暂不能补充"
    }
    if row.database != nil || row.current?.deployment == true { return "当前任务仅支持排队" }
    if !row.isDemo, sessions[row.serverId] == nil,
      servers.contains(where: { $0.id == row.serverId })
    {
      return "服务器连接已断开，请重连后再补充"
    }
    if hasMedia || hasMaterial { return "含附件或已选材料，请排队发送" }
    return nil
  }
  func showHistory(_ turn: Turn, tab: InspectorTab? = nil) {
    guard chat?.turns.contains(where: { $0.id == turn.id }) == true else { return }
    history = false
    focusedHistory = turn.id
    turnFocus = turn.id
    if let tab { inspect(tab) }
  }
  var inspectedTurn: Turn? {
    chat?.turns.first(where: { $0.id == focusedHistory }) ?? chat?.current
  }
  func openHere(_ server: Server) {
    guard connecting.insert(server.id).inserted else { return }
    perform {
      defer { self.connecting.remove(server.id) }
      let original = self.selected
      _ = try await self.connect(server)
      if original == self.selected { self.newChat(server) }
    }
  }
}
