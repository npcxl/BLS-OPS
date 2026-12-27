import SwiftUI

/// A group never spans an independent text, receipt or interactive boundary.
/// Preserve the backend batch identities when several batches serve one objective.
struct ToolPhase: Identifiable {
  let id: String
  let objective: String
  let server: String
  var sections: [[Int]]
  var isolated: Bool
  var indices: [Int] { sections.flatMap { $0 } }

  func heading(_ turn: Turn, after prose: String) -> String {
    let steps = indices.map { turn.steps[$0] }
    let first = steps[0]
    let planId = first["planStepId"].text
    var title = objective.hasPrefix("#") ? "" : objective
    if title.isEmpty, !planId.isEmpty, steps.allSatisfy({ $0["planStepId"].text == planId }),
      let item = turn.planSteps.first(where: { $0["id"].text == planId })
    {
      title = item["title"].text
    }
    if title.isEmpty, prose.isEmpty, !first["groupId"].text.isEmpty,
      steps.allSatisfy({ $0["groupId"] == first["groupId"] })
    {
      title = first.progressNote
    }
    if !title.isEmpty && !prose.contains(title) { return title }
    if steps.count == 1 { return first.actionTitle }
    if objective == "#action" { return "执行变更" }
    if objective == "#probe" || steps.allSatisfy({ $0["risk"] == "read" }) {
      return steps.contains { ["read_file", "list_dir"].contains($0["tool"].text) }
        ? "检查文件与运行环境" : "核对运行状态"
    }
    if turn.planSteps.allSatisfy({ $0["phase"].text.isEmpty }),
      let summary = turn.plan?["summary"].text, !summary.isEmpty, !prose.contains(summary)
    {
      return summary
    }
    return "\(steps.count) 项操作"
  }
  func status(_ turn: Turn) -> String {
    let entries = indices.map { turn.steps[$0] }
    let attempted = entries.filter { !$0.notRun }
    if attempted.isEmpty { return entries.allSatisfy { $0["state"] == "skipped" } ? "已跳过" : "未执行" }
    if entries.contains(where: { $0.liveState == "waiting" }) { return "待确认" }
    if entries.contains(where: { $0.liveState == "running" }) { return "执行中" }
    if attempted.contains(where: { $0["stale"].flag }) { return "待核实" }
    let failures = attempted.enumerated().contains { i, s in
      guard s.liveState == "failed" else { return false }
      return !attempted.dropFirst(i + 1).contains { later in
        guard ["success", "done"].contains(later.liveState), !later["stale"].flag else {
          return false
        }
        if !s["childId"].text.isEmpty { return later["childId"] == s["childId"] }
        if !s["command"].text.isEmpty && later["command"] == s["command"] { return true }
        return s["risk"] == "read" && later["risk"] == "read" && !s["planStepId"].text.isEmpty
          && s["planStepId"] == later["planStepId"]
          && turn.planSteps.contains { $0["id"] == s["planStepId"] && $0["state"] == "done" }
      }
    }
    if failures { return "失败" }
    if attempted.count < entries.count
      || attempted.contains(where: { $0["childRun"]["partial"].flag })
    {
      return "部分完成"
    }
    if attempted.allSatisfy({ ["done", "success", "failed"].contains($0.liveState) }) {
      return ""
    }
    return Turn.stepLabel(attempted.last?.liveState ?? "")
  }
  func elapsed(_ turn: Turn) -> String {
    var ms = 0.0
    for indices in sections {
      var parallel = 0.0
      var dispatch = 0.0
      for i in indices {
        let step = turn.steps[i]
        let duration = Double(step["elapsedMs"].text) ?? 0
        switch step["tool"].text {
        case "parallel_readonly_agents": dispatch = duration
        case "child_agent": parallel = max(parallel, duration)
        default: ms += duration
        }
      }
      ms += dispatch > 0 ? dispatch : parallel
    }
    guard ms > 0 else { return "" }
    let seconds = max(1, Int((ms / 1000).rounded()))
    let minutes = seconds / 60
    if seconds < 60 { return "\(seconds) 秒" }
    if minutes < 60 { return seconds % 60 == 0 ? "\(minutes) 分钟" : "\(minutes) 分 \(seconds%60) 秒" }
    return minutes % 60 == 0 ? "\(minutes/60) 小时" : "\(minutes/60) 小时 \(minutes%60) 分"
  }
}
extension JSON {
  var notRun: Bool {
    self["category"] == "denied" || self["category"] == "internal"
      || ["skipped", "denied", "not_executed"].contains(self["state"].text)
  }
  var liveState: String {
    let status = self["childRun"]["status"].text
    return status.isEmpty ? self["state"].text : status
  }
}
enum TimelineBlock {
  case text(String)
  case service(ServiceList)
  case notes(Int)
  case phase(ToolPhase)
  case result, decision, feedback
}
extension Turn {
  var needsPlan: Bool { planRequired == true || !planSteps.isEmpty }
  func stepKey(_ i: Int) -> String {
    let key = steps[i]["callId"].text
    let identity =
      key.isEmpty
      ? (steps[i]["index"].text.isEmpty ? String(i) : "index-" + steps[i]["index"].text)
      : "call-" + key
    return "work:step-\(id)-\(identity)"
  }
  func blocks(showInternal: Bool = false, decision: Bool = false, result: Bool = false)
    -> [TimelineBlock]
  {
    var items = [TimelineBlock]()
    var objectives = [String: String]()
    for step in planSteps {
      let phase = step["phase"].text.trimmingCharacters(in: .whitespacesAndNewlines)
      let kind = step["kind"].text
      if !phase.isEmpty {
        objectives[step["id"].text] = phase
      } else if ["action", "probe"].contains(kind) {
        objectives[step["id"].text] = "#" + kind
      }
    }
    let lists = Dictionary(grouping: serviceCards, by: \.after)
    let keyed = Set(steps.compactMap { Int($0["index"].text) })
    let texts = Dictionary(
      grouping: preceding ?? [], by: { keyed.contains($0.before) ? $0.before : -1 })
    let notesAt = Set((notes ?? []).map { min(steps.count, $0.position) })
    var seen = Set<String>()
    for i in 0...steps.count {
      let key = i == steps.count ? -1 : Int(steps[i]["index"].text)
      if let key {
        for segment in texts[key] ?? [] where !segment.text.isEmpty {
          items.append(.text(segment.text))
        }
      }
      for list in lists[i] ?? [] { items.append(.service(list)) }
      if notesAt.contains(i) { items.append(.notes(i)) }
      guard i < steps.count else { break }
      let step = steps[i]
      if !showInternal && step["category"] == "internal" { continue }
      guard seen.insert(stepKey(i)).inserted else { continue }
      let objective = objectives[step["planStepId"].text] ?? ""
      let server = step["serverId"].text
      let isolated =
        step["databaseStep"] != .null || step["state"] == "waiting"
        || step["category"] == "internal"
      if !isolated, case .phase(var run) = items.last, !run.isolated,
        objective.isEmpty || objective == run.objective,
        server.isEmpty || run.server.isEmpty || run.server == server
      {
        if !step["groupId"].text.isEmpty, let last = run.sections.last?.last,
          steps[last]["groupId"] == step["groupId"]
        {
          run.sections[run.sections.count - 1].append(i)
        } else {
          run.sections.append([i])
        }
        items[items.count - 1] = .phase(run)
      } else {
        items.append(
          .phase(
            ToolPhase(
              id: "work:step-phase-" + stepKey(i), objective: objective, server: server,
              sections: [[i]], isolated: isolated)))
      }
    }
    if !displayAnswer.isEmpty { items.append(.text(displayAnswer)) }
    if result { items.append(.result) }
    if active && decision { items.append(.decision) }
    if !active { items.append(.feedback) }
    return items
  }
  func waitLabel(decision: Bool = false) -> String? {
    guard active, !decision, status != "waiting", streamingText != true,
      !steps.contains(where: { ["running", "waiting"].contains($0.liveState) })
    else { return nil }
    if batchOpen == true && phase == nil { return nil }
    switch phase {
    case "compacting": return "正在压缩上下文"
    case "model_reconnecting": return "正在重连模型服务…"
    case "ssh_reconnecting": return "服务器连接断开，正在重连…"
    case "queued": return "等待执行…"
    case "executing": return steps.isEmpty ? "正在执行…" : nil
    default: break
    }
    if batchOpen == true { return phase == "model_requesting" ? "正在思考" : "正在处理…" }
    if planSteps.contains(where: {
      ["pending", "waiting", "running", "verifying"].contains($0["state"].text)
    }) {
      return phase == "model_requesting" ? "正在准备执行…" : "正在处理…"
    }
    if (answer.isEmpty && steps.isEmpty && services.isEmpty)
      || (phase == "model_requesting" && planSteps.isEmpty)
    {
      return "正在思考"
    }
    if !answer.isEmpty && phase != "model_requesting" { return nil }
    if phase == "model_requesting" { return steps.isEmpty ? "正在思考" : "正在整理结果" }
    return batchOpen == false && !steps.isEmpty ? "正在整理结果" : nil
  }
}
struct TurnWait: View {
  let label: String
  var turn: Turn? = nil
  var store: Workspace? = nil
  @State private var shown = false

  var body: some View {
    TimelineView(.periodic(from: .now, by: 1)) { context in
      let startedSec = turn?.started.map { max(0, Int((context.date.timeIntervalSince1970 * 1000 - Double($0)) / 1000)) }
      let stepCount = turn?.steps.count ?? 0
      HStack(spacing: 8) {
        if shown {
          ProgressView().controlSize(.small)
          Text(label)
            .font(.callout)
            .foregroundStyle(.secondary)
          if stepCount > 0 {
            Text("· 第 \(stepCount) 步")
              .font(.caption.monospacedDigit())
              .foregroundStyle(.tertiary)
          }
          if let startedSec, startedSec >= 2 {
            Text("· \(startedSec)s")
              .font(.caption.monospacedDigit())
              .foregroundStyle(.tertiary)
          }
          if let store, let turn, let startedSec, startedSec >= 2,
            !store.deciding.contains(turn.id), store.chat?.current?.id == turn.id
          {
            Button("停止") { store.decide("cancel") }
              .buttonStyle(.borderless).workActionCursor()
              .controlSize(.small)
              .font(.caption)
              .foregroundStyle(.secondary)
              .help("停止当前任务")
          }
        }
        Spacer(minLength: 0)
      }
      .frame(minHeight: 20)
    }
    .task(id: label) {
      shown = false
      do {
        try await Task.sleep(for: .milliseconds(200))
        shown = true
      } catch {}
    }
  }
}
struct EndFeedback: View {
  let store: Workspace
  let turn: Turn
  @State private var details = false

  private var needsModelCheck: Bool {
    let lower = (turn.failureReason ?? "").lowercased()
    return ["api key", "apikey", "unauthorized", "401", "403", "429", "rate", "quota", "密钥", "余额", "模型", "超时"]
      .contains { lower.contains($0) }
  }

  private var statusIcon: String {
    switch turn.status {
    case "failed": return "xmark.octagon.fill"
    case "interrupted": return "pause.circle.fill"
    default: return "stop.circle"
    }
  }

  private var statusTint: Color {
    switch turn.status {
    case "failed": return .red
    case "interrupted": return .orange
    default: return .secondary
    }
  }

  var body: some View {
    let reason = turn.outcome?["reason"].text ?? ""
    let failure = turn.failureReason ?? (turn.status == "failed" && turn.displayAnswer.isEmpty
      ? ReplyRecovery.label(turn.answer) : "")
    let offline = store.session == nil && store.chat?.database == nil
    let resumable = turn.canResume && store.chat?.database == nil
    GroupBox {
      VStack(alignment: .leading, spacing: 8) {
        HStack(spacing: 8) {
          Image(systemName: statusIcon).foregroundStyle(statusTint)
          Text(turn.status == "failed" ? "回复中断" : turn.statusTitle).font(.callout.weight(.semibold))
          if !turn.elapsed.isEmpty {
            Text("· " + turn.elapsed).font(.caption).foregroundStyle(.secondary)
          }
          Spacer(minLength: 0)
          if failure.count > 120 || failure.contains("\n") {
            Button(details ? "收起详情" : "完整详情") { details.toggle() }
              .buttonStyle(.borderless).workActionCursor()
              .font(.caption)
          }
        }
        if !failure.isEmpty && failure != "回复中断" && failure != turn.displayAnswer {
          Text(failure)
            .font(.callout)
            .foregroundStyle(.primary)
            .lineLimit(details ? nil : 3)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
        }
        if !reason.isEmpty && reason != turn.answer && reason != failure {
          Text(ReplyRecovery.label(reason))
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
        if turn.filenames?.isEmpty == false {
          Text("继续前请重新选择媒体附件。").font(.caption).foregroundStyle(.secondary)
        }
        if store.chat?.current?.id == turn.id {
          HStack(spacing: 8) {
            if offline, let server = store.server {
              Button("重新连接") { store.perform { _ = try await store.connect(server) } }
                .workActionCursor()
              if resumable {
                Button("重连并继续") {
                  let owner = store.selected
                  store.perform {
                    _ = try await store.connect(server)
                    guard store.selected == owner, store.chat?.current?.id == turn.id else { return }
                    store.submit(resume: true)
                  }
                }
                .buttonStyle(.borderedProminent).workActionCursor()
              }
            } else if resumable {
              Button("从断点继续") { store.submit(resume: true) }
                .buttonStyle(.borderedProminent).workActionCursor()
            } else if turn.deployment != true && turn.filenames?.isEmpty != false && turn.steps.isEmpty {
              Button("重试") { store.submit(override: turn.prompt) }
                .buttonStyle(.borderedProminent).workActionCursor()
            }
            Button("编辑重发") { store.editPrompt(turn.prompt) }
            .workActionCursor()
            if needsModelCheck {
              Button("模型设置") { store.openSettings(.models) }.workActionCursor()
            }
            Spacer(minLength: 0)
          }
          .disabled(store.loading.contains(store.selected))
        }
      }
      .padding(4)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .controlSize(.small)
  }
}
