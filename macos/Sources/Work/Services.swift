import SwiftUI

struct Services: View {
  let store: Workspace
  let session: String
  @State var monitor: JSON = .null
  @State var docker: JSON = .null
  @State var verified = [String: JSON]()
  @State var details: JSON = .null
  @State var result = ""
  @State var verifying = ""
  var titles: [String: String] {
    [
      "detail": "详情", "start": "启动", "stop": "停止", "restart": "重启", "reload": "重载配置",
      "test_config": "校验配置", "view_config": "查看配置", "view_logs": "查看日志",
    ]
  }
  var items: [JSON] { store.inspectedTurn?.services ?? [] }
  var body: some View {
    List {
      Section("系统监控") {
        if monitor["supported"].flag {
          LabeledContent("CPU", value: percent(monitor["cpu"]["usage_percent"]))
          LabeledContent("内存", value: percent(monitor["memory"]["usage_percent"]))
          ForEach(monitor["disks"].list.indices, id: \.self) { i in
            let disk = monitor["disks"].list[i]
            LabeledContent(disk["mount_point"].text, value: percent(disk["usage_percent"]))
          }
        } else {
          Text(monitor["unsupported_reason"].text)
        }
        Button("刷新") { store.perform { try await refresh() } }
      }
      Section("已发现的服务") {
        if items.isEmpty { Button("在对话中发现服务") { store.draft = "请查看所有服务并展示经过核验的服务清单。" } }
        ForEach(items.indices, id: \.self) { i in
          let item = items[i]
          VStack(alignment: .leading, spacing: 5) {
            service(item)
            if !item["summary"].text.isEmpty {
              Text(item["summary"].text).font(.caption).foregroundStyle(.secondary)
            }
            if !item["ports"].list.isEmpty {
              Text(item["ports"].list.map(\.text).joined(separator: "  ")).font(
                .caption.monospaced())
            }
          }
        }
      }
      if !result.isEmpty { Section("执行结果") { Text(result).textSelection(.enabled) } }
      if !verifying.isEmpty { Section("核验结果") { Text(verifying) } }
      if details != .null {
        Section("服务详情") {
          ForEach(details["sections"].list.indices, id: \.self) { i in
            let section = details["sections"].list[i]
            DisclosureGroup(section["title"].text) {
              ForEach(section["fields"].list.indices, id: \.self) { j in
                let field = section["fields"].list[j]
                LabeledContent(field["label"].text, value: field["value"].text)
              }
              Text(section["reason"].text)
            }
          }
        }
      }
      Section("Docker") {
        if !docker["available"].flag { Text(docker["unavailable_reason"].text) }
        ForEach(docker["containers"].list.indices, id: \.self) { i in
          let c = docker["containers"].list[i]
          ContainerCard(store: store, session: session, item: c, refresh: refresh).id(c["id"].text)
        }
      }
    }.scrollContentBackground(.hidden)
      .task {
        do {
          while !Task.isCancelled {
            try await refresh()
            try await Task.sleep(for: .seconds(10))
          }
        } catch is CancellationError {} catch { store.error = error.localizedDescription }
      }
  }
  func percent(_ n: JSON) -> String {
    guard let x = Double(n.text) else { return "—" }
    return String(format: "%.1f%%", x)
  }
  func refresh() async throws {
    let args: Args = ["sessionId": .string(session)]
    monitor = try await store.runtime.call("monitor_snapshot", args)
    docker = try await store.runtime.call("docker_snapshot", args)
  }
  @ViewBuilder func service(_ original: JSON) -> some View {
    let value = verified[original["serviceId"].text] ?? original
    if let s = try? value.decode(ExtremeService.self) {
      HStack {
        VStack(alignment: .leading) {
          Text(s.name)
          Text(s.serverName + " · " + s.statusText).foregroundStyle(.secondary)
        }
        Spacer()
        Menu("操作") {
          Button("在对话中追问") { store.appendDraft("请继续检查服务 " + s.name + "，核对当前状态并说明原因。") }
          Button("重新核验") { run(original, value, "verify") }
          ForEach(s.actions.indices, id: \.self) { i in
            let action = s.actions[i]
            Button(titles[action["action"].text] ?? action["action"].text) {
              run(original, value, action["action"].text)
            }.disabled(
              !action["enabled"].flag)
          }
        }.fixedSize()
      }
    }
  }
  func run(_ original: JSON, _ service: JSON, _ action: String) {
    let id = original["serviceId"].text
    guard service["serverId"].text == store.server?.id else {
      store.error = "服务与当前服务器不匹配"
      return
    }
    let args: Args = [
      "sessionId": .string(session), "service": service, "serviceId": service["serviceId"],
      "workspaceId": .string(store.selected), "serverId": service["serverId"],
      "permissionMode": .string(store.permission), "action": .string(action),
    ]
    store.perform {
      result = ""
      verifying = ""
      if action == "detail" {
        details = try await store.runtime.call("extreme_service_detail", ["request": .object(args)])
        return
      }
      if action != "verify" {
        let decision = try await store.runtime.call(
          "extreme_service_action_prepare", ["request": .object(args)])
        var execution = args
        switch decision["kind"] {
        case "ready": execution["executionToken"] = decision["executionToken"]
        case "confirm":
          let card = decision["approval"]
          guard let window = NSApp.keyWindow else { return }
          let a = NSAlert()
          a.messageText = card["server"].text + " · " + card["summary"].text
          a.informativeText = card["command"].text + "\n" + card["impact"].text
          a.addButton(withTitle: "取消")
          a.addButton(withTitle: "允许本次")
          guard await a.beginSheetModal(for: window) == .alertSecondButtonReturn else { return }
          execution["approvalId"] = card["approvalId"]
        default: throw WorkError(decision["message"].text)
        }
        guard store.session == session, store.selected == args["workspaceId"]?.text,
          store.permission == args["permissionMode"]?.text
        else {
          throw WorkError("会话或权限已改变，请重新核验")
        }
        execution["approved"] = true
        let response = try await store.runtime.call(
          "extreme_service_action_execute", ["request": .object(execution)])
        result = response["state"].text + " · " + response["message"].text
      }
      do {
        let item = try await store.runtime.call(
          "extreme_service_reverify", ["request": .object(args)])
        verified[id] = item
        verifying = item["statusText"].text
      } catch { verifying = "未核验 · " + error.localizedDescription }
    }
  }
}
