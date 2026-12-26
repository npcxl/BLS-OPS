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
      if !issue.isEmpty { WorkIssue(issue) }
    }.task(id: turn.id) {
      guard store.chat?.database == nil else { return }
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
              .textFieldStyle(.roundedBorder)
              .multilineTextAlignment(.leading)
              .onSubmit {
                if !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { act("steer") }
              }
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

extension Workspace {
  func matches(_ row: ExtremeWorkspace, filter: String) -> Bool {
    switch filter {
    case "执行中": return row.current?.status != "waiting" && matches(row, filter: "运行中")
    case "待关注":
      return taskAttention(row) != nil || unread.contains(row.id)
    case "运行中": return row.current?.active == true || loading.contains(row.id)
    case "待确认": return row.current?.status == "waiting"
    case "未读": return unread.contains(row.id)
    case "失败":
      return row.current?.status == "failed" || row.queue.contains(where: { $0.error != nil })
    case "已结束": return row.current?.active == false
    default: return true
    }
  }
}

struct PlanStepRow: View {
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
        store.turnFocus = turn.stepKey(index)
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
      }.padding(.horizontal, 6).frame(height: 30)
    }
    .buttonStyle(
      WorkHoverCardButtonStyle(
        cornerRadius: 6, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
        hoverBorderOpacity: 0))
    .help(calls.isEmpty ? "在计划视图中查看" : "定位到执行步骤")
  }
}
