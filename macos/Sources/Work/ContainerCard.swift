import SwiftUI

struct ContainerCard: View {
  let store: Workspace
  let session: String
  let item: JSON
  let refresh: () async throws -> Void
  @State private var busy = false
  @State private var output = ""
  @State private var attempt = UUID()
  var actions: [String] {
    switch item["state"].text {
    case "running": ["restart", "stop"]
    case "created", "exited": ["start"]
    default: []
    }
  }
  func label(_ action: String) -> String {
    ["start": "启动", "stop": "停止", "restart": "重启"][action] ?? action
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 7) {
      LabeledContent(item["name"].text, value: item["state"].text)
      Text(item["image"].text + " · " + item["short_id"].text).foregroundStyle(.secondary).font(
        .caption)
      if !item["ports"].text.isEmpty { Text(item["ports"].text).font(.caption.monospaced()) }
      HStack {
        Button("配置") { request("config") }
        Button("日志") { request("logs") }
        ForEach(actions, id: \.self) { action in
          Button(label(action)) { request(action) }.disabled(
            store.permission == "readonly" || item["id"].text.isEmpty)
        }
        if busy { ProgressView().controlSize(.mini) }
      }.controlSize(.small).disabled(busy)
      if !output.isEmpty {
        ScrollView([.horizontal, .vertical]) {
          Text(output).font(.caption.monospaced()).textSelection(.enabled)
        }.frame(maxHeight: 170)
        Button("收起") { output = "" }.buttonStyle(.link)
      }
    }.onDisappear {
      attempt = UUID()
      busy = false
    }
  }
  func request(_ action: String) {
    guard !busy, store.session == session else { return }
    let owner = store.selected
    let mode = store.permission
    let target = item["id"]
    let requestID = UUID()
    attempt = requestID
    busy = true
    output = ""
    Task {
      defer { if attempt == requestID { busy = false } }
      @MainActor func valid() -> Bool {
        attempt == requestID && store.selected == owner && store.session == session
          && store.permission == mode && store.selectedTab == .services
      }
      do {
        var args: Args = ["sessionId": .string(session), "container": target]
        if action == "config" || action == "logs" {
          args["lines"] = 100
          let value = try await store.runtime.call(
            action == "logs" ? "docker_logs" : "docker_inspect_container", args)
          guard valid() else { return }
          if action == "logs" {
            output = value.text.isEmpty ? "暂无日志" : value.text
          } else {
            let e = JSONEncoder()
            e.outputFormatting = [.prettyPrinted, .sortedKeys]
            output = String(decoding: try e.encode(value), as: UTF8.self)
          }
          return
        }
        guard mode != "readonly", actions.contains(action), !target.text.isEmpty, valid() else {
          return
        }
        if mode != "full" {
          guard let w = NSApp.keyWindow else { return }
          let a = NSAlert()
          a.messageText = label(action) + "容器？"
          a.informativeText =
            store.displayServer + " · " + item["name"].text + " · " + item["short_id"].text + "\n"
            + (action == "start" ? "将启动该容器的进程。" : "此操作会中断容器提供的服务。")
          a.addButton(withTitle: "取消")
          a.addButton(withTitle: label(action)).hasDestructiveAction = action != "start"
          guard
            await a.beginSheetModal(for: w) == NSApplication.ModalResponse.alertSecondButtonReturn
          else { return }
        }
        guard valid(),
          try await store.runtime.call("ssh_status", ["sessionId": .string(session)]).flag, valid()
        else { return }
        args["action"] = .string(action)
        _ = try await store.runtime.call("docker_container_action", args)
        guard valid() else { return }
        output = label(action) + "命令已完成。"
        try await refresh()
      } catch { if valid() { output = error.localizedDescription } }
    }
  }
}
