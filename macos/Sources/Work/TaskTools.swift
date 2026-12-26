import SwiftUI

struct OperationHistory: View {
  let store: Workspace
  let turn: Turn
  @State var rows: [JSON] = []
  @State var issue = ""
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if !rows.isEmpty {
        Text("操作记录").font(.headline)
        ForEach(rows.indices, id: \.self) { i in
          let item = rows[i]
          DisclosureGroup(item["targetKey"].text + " · " + item["status"].text) {
            VStack(alignment: .leading, spacing: 5) {
              LabeledContent("账号", value: item["account"].text)
              if !item["backupRef"].text.isEmpty {
                LabeledContent("备份", value: item["backupRef"].text)
              }
              Text(item["id"].text).font(.caption.monospaced()).foregroundStyle(.secondary)
              if !item["evidenceJson"].text.isEmpty {
                Text(item["evidenceJson"].text).font(.caption.monospaced())
              }
            }.textSelection(.enabled)
          }
        }
      }
      if !issue.isEmpty { Text(issue).foregroundStyle(.red) }
    }.task(id: turn.id) {
      guard !store.isDemo, store.chat?.database == nil else { return }
      do {
        rows = try await store.runtime.call("agent_operation_list", ["taskId": .string(turn.id)])
          .list
      } catch { issue = error.localizedDescription }
    }
  }
}

struct ChildRunCard: View {
  let store: Workspace
  let taskID: String
  let step: JSON
  @State var draft = ""
  @State var status = ""
  @State var sending = false
  var run: JSON { step["childRun"] }
  var body: some View {
    GroupBox {
      VStack(alignment: .leading, spacing: 7) {
        HStack {
          Label(run["goal"].text, systemImage: "arrow.triangle.branch").font(.headline)
          Spacer()
          Text(run["partial"].flag ? "部分完成" : Turn.stepLabel(step["state"].text)).foregroundStyle(
            .secondary)
        }
        Text(
          [step["server"].text, run["model"].text].filter { !$0.isEmpty }.joined(separator: " · ")
        ).font(.caption)
        ForEach(run["activity"].list.indices, id: \.self) { n in
          let e = run["activity"].list[n]
          DisclosureGroup(Turn.stepLabel(e["state"].text) + "  " + e["title"].text) {
            Text(e["excerpt"].text).textSelection(.enabled).font(.caption.monospaced())
          }
        }
        if step["state"] == "running" && store.running.contains(taskID) && !run["id"].text.isEmpty {
          HStack {
            TextField("只补充给此子任务", text: $draft)
            Button("补充") { act("steer") }.disabled(
              draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            Button("停止", role: .destructive) { act("stop") }
          }.disabled(sending)
        }
        if !status.isEmpty { Text(status).font(.callout) }
      }.padding(6)
    }
  }
  func act(_ kind: String) {
    let text = draft
    let id = run["id"]
    sending = true
    Task {
      defer { sending = false }
      do {
        let accepted = try await store.runtime.call(
          "agent_child_control",
          ["taskId": .string(taskID), "runId": id, "action": .string(kind), "text": .string(text)])
        status = accepted.flag ? (kind == "stop" ? "已请求停止" : "已提交补充") : "子任务已结束或暂时无法受理"
        if accepted.flag && draft == text { draft = "" }
        await store.sync(taskID)
      } catch { status = error.localizedDescription }
    }
  }
}

struct WorkspaceSettingsMenu: View {
  let store: Workspace
  @Environment(\.openSettings) private var openSettings
  var body: some View {
    Menu {
      Button("设置…", systemImage: "gearshape") { openSettings() }
      Divider()
      ForEach([Destination.memory, .permissions, .mcp, .automation, .security]) { page in
        Button(title(page), systemImage: page.symbol) { store.page = page }
      }
      if store.page != .chat {
        Divider()
        Button("返回对话", systemImage: "chevron.left") { store.page = .chat }
      }
    } label: {
      HStack {
        Label("设置", systemImage: "gearshape")
        Spacer()
        let incidents = store.security["incidents"].list.count
        if incidents > 0 {
          Label("\(incidents)", systemImage: "shield.lefthalf.filled")
            .font(.caption).foregroundStyle(.secondary).help("安全中心")
        }
        Image(systemName: "chevron.up.chevron.down").font(.caption).foregroundStyle(.secondary)
      }.contentShape(Rectangle()).padding(.horizontal, 8).padding(.vertical, 5)
    }.menuStyle(.borderlessButton).menuIndicator(.hidden)
      .accessibilityIdentifier("work.settings").help("设置与工作区管理")
  }
  func title(_ page: Destination) -> String {
    switch page {
    case .security: return "\(page.rawValue) (\(store.security["incidents"].list.count))"
    case .automation: return "\(page.rawValue) (\(store.jobs.count))"
    default: return page.rawValue
    }
  }
}

struct ConversationFilter: View {
  @Binding var value: String
  let store: Workspace
  var body: some View {
    Menu {
      Picker("任务筛选", selection: $value) {
        ForEach(["全部", "运行中", "待确认", "未读", "失败", "已结束"], id: \.self) { Text($0) }
      }.pickerStyle(.inline)
      Divider()
      Button("导入旧版 Work 对话…") { store.importingHistory = true }
      Button("清空已结束的对话", role: .destructive) {
        store.remove(store.chats.filter { !$0.isDemo && $0.current?.active != true })
      }
      .disabled(!store.chats.contains { !$0.isDemo && $0.current?.active != true })
    } label: {
      Label(
        "任务筛选",
        systemImage: value == "全部"
          ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill")
    }.menuStyle(.borderlessButton).menuIndicator(.hidden).labelStyle(.iconOnly)
      .frame(width: 28).help("筛选任务 · " + value)
  }
}
extension Workspace {
  func matches(_ row: ExtremeWorkspace, filter: String) -> Bool {
    switch filter {
    case "运行中": return row.current?.active == true || loading.contains(row.id)
    case "待确认": return row.current?.status == "waiting"
    case "未读": return unread.contains(row.id)
    case "失败": return row.current?.status == "failed" || row.queue.first?.error != nil
    case "已结束": return row.current?.active == false
    default: return true
    }
  }
}

struct ComposerTray: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @State private var task = false
  @State private var expanded = false
  var hasTask: Bool { row.current?.active == true && row.current?.planSteps.isEmpty == false }
  var body: some View {
    if !row.queue.isEmpty || hasTask {
      VStack(spacing: 4) {
        if hasTask, let current = row.current {
          HStack {
            Button {
              if task || row.queue.isEmpty { expanded.toggle() } else { expanded = true }
              task = true
            } label: {
              Label(
                "任务列表 · " + current.planProgress,
                systemImage: task && expanded ? "chevron.down" : "chevron.right")
            }.buttonStyle(.plain).foregroundStyle(
              task || row.queue.isEmpty ? Color.primary : Color.secondary)
            if !row.queue.isEmpty {
              Button("排队消息 · \(row.queue.count)") { task = false }
                .buttonStyle(.plain).foregroundStyle(task ? Color.secondary : Color.accentColor)
            }
            Spacer()
            Button("查看计划") { store.showHistory(current, tab: .plan) }.buttonStyle(.link)
          }.font(.callout).padding(.horizontal, 22)
          if expanded && (task || row.queue.isEmpty) {
            ScrollView {
              VStack(alignment: .leading, spacing: 6) {
                ForEach(current.planSteps.indices, id: \.self) { i in
                  let step = current.planSteps[i]
                  Button {
                    if let index = current.steps.firstIndex(where: {
                      !step["id"].text.isEmpty && $0["planStepId"] == step["id"]
                    }) {
                      store.turnFocus = "work:step-\(current.id)-\(index)"
                    } else {
                      store.showHistory(current, tab: .plan)
                    }
                  } label: {
                    HStack {
                      Image(
                        systemName: step["state"] == "done" ? "checkmark.circle.fill" : "circle")
                      Text(step["title"].text).lineLimit(1)
                      Spacer()
                      Text(Turn.stepLabel(step["state"].text)).foregroundStyle(.secondary)
                    }.contentShape(Rectangle())
                  }.buttonStyle(.plain)
                }
              }
            }.frame(height: min(84, CGFloat(current.planSteps.count) * 22)).padding(.horizontal, 24)
          }
        }
        if !row.queue.isEmpty && (!task || !hasTask) { SendQueue(store: store, row: row) }
      }.padding(.top, 6)
        .onChange(of: row.queue.last?.id) { _, id in
          task = id == nil
          expanded = false
        }
    }
  }
}
