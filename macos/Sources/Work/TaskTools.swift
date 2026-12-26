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
      Button("体验对话演示", systemImage: "play.circle") { store.startDemo() }
      Button("体验服务卡片", systemImage: "server.rack") { store.startServiceDemo() }
      Button("导入旧版 Work 对话…", systemImage: "square.and.arrow.down") {
        store.importingHistory = true
      }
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
    case "执行中": return row.current?.status != "waiting" && matches(row, filter: "运行中")
    case "待关注":
      return matches(row, filter: "待确认") || matches(row, filter: "失败") || unread.contains(row.id)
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
  @State private var task = true
  @State private var expanded: Bool?
  var changes: Int {
    var ids = Set((row.current?.steps ?? []).map { $0["changeId"].text }.filter { !$0.isEmpty })
    if let id = store.snapshot?.pendingApproval?["changeId"].text, !id.isEmpty { ids.insert(id) }
    return ids.count
  }
  var body: some View {
    if let current = row.current, !current.planSteps.isEmpty || changes > 0 || !row.queue.isEmpty {
      let show =
        expanded ?? (current.active && !UserDefaults.standard.bool(forKey: "collapsePlans"))
      let showQueue = !row.queue.isEmpty && (!task || current.planSteps.isEmpty)
      VStack(spacing: 0) {
        if showQueue {
          SendQueue(store: store, row: row).padding(.vertical, 8)
        } else if show && !current.planSteps.isEmpty {
          ScrollView {
            VStack(spacing: 0) {
              ForEach(current.planSteps.indices, id: \.self) { i in
                PlanStepRow(store: store, turn: current, step: current.planSteps[i])
              }
            }
          }.frame(height: min(112, CGFloat(current.planSteps.count) * 30)).padding(.horizontal, 17)
            .padding(.vertical, 8)
        }
        if !current.planSteps.isEmpty || changes > 0 {
          if showQueue || (show && !current.planSteps.isEmpty) { Divider() }
          HStack(spacing: 14) {
            if !current.planSteps.isEmpty {
              Button(
                "计划步骤  " + current.planProgress,
                systemImage: show && !showQueue ? "chevron.down" : "chevron.up"
              ) {
                expanded = showQueue || !show
                task = true
              }
            }
            if changes > 0 {
              Button("变更文件  \(changes)", systemImage: "doc.text") {
                store.focusedHistory = nil
                if store.inspector && store.selectedTab == .changes {
                  store.inspector = false
                } else {
                  store.inspect(.changes)
                }
              }
            }
            if !row.queue.isEmpty && !current.planSteps.isEmpty {
              Button("排队消息  \(row.queue.count)") { task.toggle() }
            }
            Spacer(minLength: 0)
            if current.plan != nil {
              Button("计划说明", systemImage: "info.circle") { store.showHistory(current, tab: .plan) }
                .foregroundStyle(.secondary)
            }
          }.buttonStyle(.plain).font(.callout).padding(.horizontal, 14).frame(height: 37)
        }
      }.background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 13))
        .overlay(
          RoundedRectangle(cornerRadius: 13).strokeBorder(
            Color(nsColor: .separatorColor).opacity(0.65), lineWidth: 0.75)
        )
        .padding(.horizontal, 18).padding(.top, 5)
        .onChange(of: row.queue.last?.id) { _, id in task = id == nil }
        .onChange(of: current.id) { _, _ in expanded = nil }
        .onChange(of: current.active) { _, active in if !active { expanded = false } }
    }
  }
}

private struct PlanStepRow: View {
  let store: Workspace
  let turn: Turn
  let step: JSON
  var calls: [Int] {
    turn.steps.indices.filter {
      !step["id"].text.isEmpty && turn.steps[$0]["planStepId"] == step["id"]
    }
  }
  var body: some View {
    let status = step["state"].text
    let done = status == "done" || status == "success"
    let live = status == "running" || status == "waiting"
    Button {
      if let index = calls.first {
        store.turnFocus = "work:step-\(turn.id)-\(index)"
      } else {
        store.showHistory(turn, tab: .plan)
      }
    } label: {
      HStack(spacing: 10) {
        Image(
          systemName: done
            ? "checkmark.circle"
            : live ? "circle.fill" : status == "failed" ? "xmark.circle" : "circle.dotted"
        )
        .foregroundStyle(
          done ? Color.green : live ? .orange : status == "failed" ? .red : .secondary
        )
        .font(live ? .system(size: 8) : .callout).frame(width: 15)
        Text(step["title"].text).lineLimit(1)
        Spacer()
        if !calls.isEmpty { Text("\(calls.count) 次调用").font(.caption).foregroundStyle(.secondary) }
        Text(status == "waiting" ? "等待你的确认" : Turn.stepLabel(status)).font(.caption)
          .foregroundStyle(.secondary)
      }.frame(height: 30).contentShape(Rectangle())
    }.buttonStyle(.plain)
  }
}
