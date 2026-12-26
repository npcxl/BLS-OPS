import SwiftUI

extension Turn {
  var statusTitle: String {
    if status == "running" {
      return [
        "model_requesting": "正在思考", "queued": "已排队", "executing": "正在执行工具", "waiting": "等待确认",
      ][phase ?? ""] ?? "运行中"
    }
    if status == "waiting" { return "等待确认" }
    if status == "success" {
      return ["verified": "已验证", "partial": "部分完成", "needs_info": "需要补充信息"][
        outcome?["level"].text ?? ""] ?? "已完成"
    }
    return ["failed": "执行失败", "cancelled": "已停止", "interrupted": "运行中断"][status] ?? status
  }
  var planSteps: [JSON] { plan?["steps"].list.filter { !$0["superseded"].flag } ?? [] }
  var planProgress: String {
    "\(planSteps.filter{$0["state"]=="done"}.count) / \(planSteps.count)"
  }
  var paths: [String] {
    Array(Set(steps.flatMap { [$0["path"].text, $0["backupPath"].text] }.filter { !$0.isEmpty }))
      .sorted()
  }
  var elapsed: String {
    guard let started, let finished, finished >= started else { return "" }
    return String(format: "%.1f 秒", Double(finished - started) / 1000)
  }
  static func stepLabel(_ state: String) -> String {
    [
      "success": "已完成", "running": "执行中", "done": "已完成", "failed": "失败", "waiting": "待确认",
      "pending": "待开始", "skipped": "已跳过", "paused": "已暂停", "verifying": "核验中",
      "not_executed": "未执行", "superseded": "已替代",
    ][state] ?? state
  }
}
struct UsageDetails: View {
  let context: JSON
  var body: some View {
    VStack(alignment: .leading, spacing: 9) {
      Text("上下文用量").font(.headline)
      let reading = ContextReading(context)
      if reading.budget > 0 {
        ProgressView(value: min(1, reading.ratio))
        Text(reading.summary).foregroundStyle(.secondary)
        LabeledContent(
          reading.total > reading.budget ? "超出输入预算" : "剩余输入预算",
          value: abs(reading.budget - reading.total).formatted())
        ForEach(reading.parts, id: \.label) { item in
          LabeledContent(item.label, value: item.count.formatted())
        }
        if reading.before > reading.after {
          Text("本轮压缩节省约 \((reading.before-reading.after).formatted()) Token").foregroundStyle(
            .secondary)
        }
        let compactedCount = Int(context["compaction"]["count"].text) ?? 0
        if compactedCount > 0 {
          LabeledContent("自动压缩上下文", value: "\(compactedCount) 次")
        }
      }
      if !context["goal"].text.isEmpty {
        Text("用户目标").fontWeight(.medium)
        Text(context["goal"].text).lineLimit(2).help(context["goal"].text)
      }
      if context["toolCalls"] != .null { LabeledContent("工具调用", value: context["toolCalls"].text) }
      let totals = context["cumulative"]
      if totals != .null {
        LabeledContent("请求次数", value: totals["requests"].text)
        LabeledContent("累计输入", value: totals["inputTokens"].text)
        LabeledContent("累计输出", value: totals["outputTokens"].text)
      }
    }.font(.callout).monospacedDigit()
  }
}
struct PlanCard: View {
  let turn: Turn
  var body: some View {
    if let plan = turn.plan, !turn.planSteps.isEmpty {
      GroupBox {
        VStack(alignment: .leading, spacing: 10) {
          HStack {
            Text("执行计划 · 第 " + plan["revision"].text + " 版").font(.headline)
            Spacer()
            Text(turn.planProgress).monospacedDigit()
          }
          Text(plan["summary"].text).foregroundStyle(.secondary)
          ProgressView(
            value: Double(turn.planSteps.filter { $0["state"] == "done" }.count),
            total: Double(turn.planSteps.count))
          ForEach(plan["prerequisites"].list.indices, id: \.self) { n in
            Text(plan["prerequisites"].list[n].text).font(.callout)
          }
          ForEach(turn.planSteps.indices, id: \.self) { i in
            let step = turn.planSteps[i]
            let state = step["state"].text
            let iconName =
              state == "done" || state == "success"
              ? "checkmark.circle.fill"
              : state == "failed"
                ? "xmark.circle.fill"
                : state == "verifying"
                  ? "checkmark.shield"
                  : state == "running" ? "play.circle.fill" : "circle"
            let iconTint: Color =
              state == "done" || state == "success"
              ? .green
              : state == "failed"
                ? .red
                : state == "verifying"
                  ? .accentColor
                  : state == "running" ? .orange : .secondary
            HStack(alignment: .top) {
              Image(systemName: iconName).foregroundStyle(iconTint)
              VStack(alignment: .leading, spacing: 3) {
                Text(step["title"].text)
                if !step["action"].text.isEmpty { Text(step["action"].text).font(.callout) }
                if !step["verify"].text.isEmpty {
                  Text("验证条件 · " + step["verify"].text).font(.caption).foregroundStyle(.secondary)
                }
                if !step["evidence"].text.isEmpty {
                  Text(step["evidence"].text).font(.caption.monospaced())
                }
              }
              Spacer()
              Text(Turn.stepLabel(step["state"].text)).font(.caption).foregroundStyle(.secondary)
            }
          }
        }.padding(6)
      }
    }
  }
}
struct TurnDetails: View {
  let turn: Turn
  var body: some View {
    VStack(alignment: .leading, spacing: 13) {
      Text(turn.prompt).font(.headline)
      Label(
        [turn.statusTitle, turn.model ?? "", turn.elapsed].filter { !$0.isEmpty }.joined(
          separator: " · "), systemImage: "list.bullet.rectangle"
      ).foregroundStyle(.secondary)
      PlanCard(turn: turn)
      ForEach(turn.notes ?? []) { note in
        VStack(alignment: .leading) {
          Text(note.title).fontWeight(.medium)
          Text(note.detail).foregroundStyle(.secondary)
        }
      }
      if let outcome = turn.outcome {
        GroupBox {
          VStack(alignment: .leading, spacing: 6) {
            Label(
              outcome["reason"].text,
              systemImage: outcome["level"] == "verified" ? "checkmark.seal" : "info.circle")
            ForEach(outcome["evidence"].list.indices, id: \.self) { n in
              Text(outcome["evidence"].list[n].text).font(.caption.monospaced())
            }
          }.frame(maxWidth: .infinity, alignment: .leading).padding(5)
        }
      }
      if !turn.steps.isEmpty { Text("工具执行 · \(turn.steps.count)").font(.headline) }
      ForEach(turn.steps.indices, id: \.self) { i in
        let step = turn.steps[i]
        DisclosureGroup(
          Turn.stepLabel(step["state"].text) + "  "
            + (step["summary"].text.isEmpty ? step["tool"].text : step["summary"].text)
        ) {
          VStack(alignment: .leading) {
            ForEach(
              ["command", "stdout", "stderr", "exitCode", "elapsedMs", "backupPath", "rollback"],
              id: \.self
            ) { k in
              if !step[k].text.isEmpty { Text(k + "  " + step[k].text).font(.caption.monospaced()) }
            }
            let stepOut = [step["stdout"].text, step["stderr"].text].filter { !$0.isEmpty }.joined(
              separator: "\n")
            if !stepOut.isEmpty {
              Button("复制输出") { copyText(stepOut) }
                .buttonStyle(.link)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }
      }
      if !turn.paths.isEmpty {
        Text("文件与备份").font(.headline)
        ForEach(turn.paths, id: \.self) { path in
          Button(path, systemImage: "doc.on.doc") { copyText(path) }.buttonStyle(.link)
        }
      }
      if let usage = turn.usage { UsageDetails(context: usage) }
    }.textSelection(.enabled)
  }
}

extension Turn {
  var receiptMarkdown: String {
    var lines = ["# 执行回执"]
    lines.append("- **目标**：" + prompt.replacingOccurrences(of: "\n", with: " "))
    let meta = [statusTitle, model ?? "", elapsed].filter { !$0.isEmpty }.joined(separator: " · ")
    if !meta.isEmpty { lines.append("- **状态**：" + meta) }
    if let outcome, !outcome["reason"].text.isEmpty {
      lines.append("- **核验结论**：" + outcome["reason"].text)
      for ev in outcome["evidence"].list where !ev.text.isEmpty {
        lines.append("  - " + ev.text)
      }
    }
    if !planSteps.isEmpty {
      lines.append("\n## 计划步骤 (\(planProgress))")
      for s in planSteps {
        lines.append("- [\(Turn.stepLabel(s["state"].text))] \(s["title"].text)")
      }
    }
    if !steps.isEmpty {
      lines.append("\n## 工具执行 (\(steps.count))")
      for (i, s) in steps.enumerated() {
        let title = s["summary"].text.isEmpty ? s["tool"].text : s["summary"].text
        let state = Turn.stepLabel(s["state"].text)
        let cmd = s["command"].text.isEmpty ? "" : " · `\(s["command"].text)`"
        lines.append("\(i + 1). [\(state)] \(title)\(cmd)")
      }
    }
    if !paths.isEmpty {
      lines.append("\n## 涉及路径")
      for p in paths { lines.append("- `" + p + "`") }
    }
    return lines.joined(separator: "\n")
  }
}
struct HistoryPanel: View {
  @Bindable var store: Workspace
  @State var focus = false
  var body: some View {
    VStack(alignment: .leading, spacing: 13) {
      HStack {
        Text("历史与产物").font(.title2.bold())
        Spacer()
        Button("完成") { store.history = false }.keyboardShortcut(.cancelAction)
      }
      WorkSearchField(
        "查找消息、命令、输出和文件", text: $store.filter, focus: $focus, cancel: { store.history = false }
      ).onAppear { focus = true }
      let matched = (store.chat?.turns ?? []).reversed().filter(matches)
      List {
        ForEach(matched) { turn in
          VStack(alignment: .leading, spacing: 6) {
            HStack {
              Button(turn.prompt) {
                store.history = false
                store.showHistory(turn)
              }.lineLimit(1).buttonStyle(.plain).fontWeight(.medium)
              Spacer()
              Text(turn.statusTitle).foregroundStyle(.secondary).font(.caption)
            }
            Text(turn.answer).lineLimit(2).foregroundStyle(.secondary)
            DisclosureGroup("执行回执 · \(turn.steps.count) 步 · \(turn.paths.count) 个文件") {
              TurnDetails(turn: turn).padding(.vertical, 9)
            }
          }.padding(.vertical, 6)
        }
      }
      .scrollContentBackground(.hidden)
      .overlay {
        if matched.isEmpty {
          Group {
            if store.filter.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
              ContentUnavailableView("当前对话暂无历史记录", systemImage: "clock")
            } else {
              ContentUnavailableView.search(text: store.filter)
            }
          }
          .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
    }.padding(20).frame(width: 570, height: 490)
  }
  func matches(_ t: Turn) -> Bool {
    let key = store.filter
    return key.isEmpty
      || ([t.prompt, t.answer] + t.paths
        + t.steps.flatMap { [$0["command"].text, $0["stdout"].text, $0["stderr"].text] }).contains {
          $0.localizedCaseInsensitiveContains(key)
        }
  }
}
