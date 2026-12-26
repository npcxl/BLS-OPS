import Foundation

extension JSON {
  var operationPath: String {
    self["path"].text.isEmpty ? self["remotePath"].text : self["path"].text
  }
  var actionTitle: String {
    let tool = self["tool"].text
    let summary =
      [self["childGoal"], self["summary"], self["title"]].map {
        $0.text.trimmingCharacters(in: .whitespacesAndNewlines)
      }.first { !$0.isEmpty && $0 != tool } ?? ""
    let command = self["command"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    if ["run_shell", "shell", ""].contains(tool), !command.isEmpty {
      let executable =
        command.firstMatch(of: /^([a-zA-Z][\w.-]{0,30})(?:\s|$)/).map { String($0.1) } ?? ""
      let prefix = summary.replacingOccurrences(
        of: #"(?:…|\.\.\.)$"#, with: "", options: .regularExpression)
      if summary.isEmpty || command.hasPrefix(prefix) || summary.hasPrefix("无法判断这条命令会做什么：")
        || summary.hasPrefix("Cannot tell what this command does:") || summary == "执行 " + executable
        || summary == "Run " + executable
      {
        guard !executable.isEmpty else { return "执行命令" }
        let simple = command.firstMatch(of: /[;&|\x60\n]|\$\(/) == nil
        let description = simple ? CommandNames.descriptions[executable] : nil
        let hint =
          command.wholeMatch(of: /[\w.-]+(?:\s+--?[a-zA-Z]{1,6})?/) != nil ? command : executable
        return (description ?? "执行命令") + " · " + hint
      }
    }
    if !summary.isEmpty { return String(summary.prefix(while: { !$0.isNewline })) }
    let path = (operationPath as NSString).lastPathComponent
    let file = path.isEmpty ? "" : " " + path
    switch tool {
    case "read_file": return "读取文件" + file
    case "write_file": return "更新文件" + file
    case "list_dir": return "查看目录" + file
    case "search_files": return "搜索文件" + file
    case "parallel_readonly_agents": return "并行检查"
    case "child_agent": return "子任务"
    case "run_shell", "shell": return "执行命令"
    default: return self["databaseStep"] == .null ? "工具调用" : "数据库操作"
    }
  }
  var progressNote: String {
    let note = self["note"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let cmd = self["command"].text
    guard !note.isEmpty, note.utf16.count <= 120, note != actionTitle, note != "先" + actionTitle,
      cmd.isEmpty || (!note.contains(cmd) && !cmd.hasPrefix(note)),
      note.firstMatch(
        of:
          /[\r\n\x60<>]|&&|\|\||\$\(|\b(?:intent|taskId|stepIndex|callId)\b|^(?:先执行|先无法判断|Running .* first$|This step:|这一步要做|内部调整)/
      ) == nil
    else { return "" }
    return note
  }
  var stepIcon: String {
    switch self["tool"].text {
    case "read_file": return "doc.text"
    case "list_dir": return "folder"
    case "write_file": return "pencil"
    case "child_agent", "parallel_readonly_agents": return "person.2"
    default:
      return self["databaseStep"] != .null
        ? "cylinder" : self["command"].text.isEmpty ? "wrench" : "terminal"
    }
  }
}

struct StepActivity {
  let label, detail, icon: String
  let rows: [JSON]
  init(_ steps: [JSON]) {
    let children = steps.filter { $0["tool"] == "child_agent" }
    rows = children.isEmpty ? steps : steps.filter { $0["tool"] != "parallel_readonly_agents" }
    var paths = Set<[String]>()
    var commands = 0
    var reads = 0
    var tasks = 0
    var other = 0
    var liveTasks = 0
    var count = 0
    var editing = false
    var executing = false
    var reading = false
    var working = false
    for row in rows
    where !row.notRun && !row["stale"].flag
      && ["running", "success", "done", "failed"].contains(row.liveState)
    {
      let live = row.liveState == "running"
      let tool = row["tool"].text
      count += 1
      if ["run_shell", "shell"].contains(tool) || (tool.isEmpty && !row["command"].text.isEmpty) {
        commands += 1
        executing = executing || live
      } else if tool == "write_file" && !row.operationPath.isEmpty && row.liveState != "failed" {
        let host =
          ["serverId", "sessionId", "server"].map { row[$0].text }.first { !$0.isEmpty } ?? ""
        paths.insert([host, row.operationPath])
        editing = editing || live
      } else if tool == "read_file" && row.liveState != "failed" {
        reads += 1
        reading = reading || live
      } else if tool == "child_agent" {
        tasks += 1
        if live { liveTasks += 1 }
      } else if row["databaseStep"] == .null {
        other += 1
        working = working || live
      }
    }
    var parts = [String]()
    if !paths.isEmpty { parts.append((editing ? "正在编辑" : "编辑了") + " \(paths.count) 个文件") }
    if commands > 0 { parts.append((executing ? "正在执行" : "执行了") + " \(commands) 条命令") }
    if reads > 0 { parts.append((reading ? "正在读取文件" : "读取文件") + " \(reads) 次") }
    if tasks > 0 { parts.append(liveTasks > 0 ? "\(liveTasks) 个子任务执行中" : "\(tasks) 个子任务") }
    if other > 0 { parts.append(working ? "正在执行 \(other) 个操作" : "执行了 \(other) 项操作") }
    detail = parts.joined(separator: " · ")
    let live = editing || executing || reading || working || liveTasks > 0
    label = parts.count <= 2 ? detail : live ? "正在执行 \(count) 个操作" : "累计 \(count) 项操作"
    icon =
      !paths.isEmpty
      ? "pencil"
      : commands > 0 ? "terminal" : reads > 0 ? "doc.text" : rows.first?.stepIcon ?? "wrench"
  }

  var distribution: String {
    var success = 0
    var failed = 0
    var skipped = 0
    var uncertain = 0
    for row in rows {
      if row.notRun {
        skipped += 1
      } else if row["stale"].flag {
        uncertain += 1
      } else if ["success", "done"].contains(row.liveState) {
        success += 1
      } else if row.liveState == "failed" {
        failed += 1
      }
    }
    if rows.count == 1 {
      if success == 1 { return "已完成" }
      if failed == 1 { return "失败" }
      if skipped == 1 { return "未执行" }
      if uncertain == 1 { return "结果待核实" }
      return ""
    }
    return [(success, "成功"), (failed, "失败"), (skipped, "未执行"), (uncertain, "结果待核实")]
      .compactMap { $0.0 > 0 ? "\($0.0) 项\($0.1)" : nil }.joined(separator: " · ")
  }
}

extension ToolPhase {
  func batchTitle(_ turn: Turn) -> String {
    let steps = indices.map { turn.steps[$0] }
    guard let first = steps.first else { return "" }
    let planID = first["planStepId"].text
    let continued =
      indices.first.map { i in i > 0 && turn.steps[i - 1]["planStepId"].text == planID } ?? false
    if !continued, !planID.isEmpty, steps.allSatisfy({ $0["planStepId"].text == planID }),
      let item = turn.planSteps.first(where: { $0["id"].text == planID }),
      !item["title"].text.isEmpty
    {
      return item["title"].text
    }
    if !first.progressNote.isEmpty { return first.progressNote }
    var titles = [String]()
    for row in steps.prefix(2) where !titles.contains(row.actionTitle) {
      titles.append(row.actionTitle)
    }
    return titles.joined(separator: " · ")
  }
  func caption(_ turn: Turn, after prose: String, open: Bool, nested: Bool = false) -> (
    title: String, meta: String, icon: String, tip: String
  ) {
    let activity = StepActivity(indices.map { turn.steps[$0] })
    let state = nested && status(turn) == "失败" && !open ? "" : status(turn)
    let hasObjective = !objective.isEmpty && !objective.hasPrefix("#")
    let plan = turn.planSteps.contains {
      $0["id"] == activity.rows.first?["planStepId"] && !$0["title"].text.isEmpty
    }
    let compact =
      !nested && !isolated
      && activity.rows.contains { !$0["tool"].text.isEmpty || !$0["command"].text.isEmpty }
      && !activity.label.isEmpty && state != "待确认"
      && (sections.count > 1 || !prose.isEmpty
        || (!plan && activity.rows.count > 1 && activity.rows.first?.progressNote == ""))
    let title =
      nested
      ? batchTitle(turn) : compact && !hasObjective ? activity.label : heading(turn, after: prose)
    var meta = [String]()
    if open {
      if compact && hasObjective { meta.append(activity.label) }
      if !activity.distribution.isEmpty { meta.append(activity.distribution) }
    } else if nested && activity.rows.count > 1 {
      meta.append("\(activity.rows.count) 次调用")
    }
    if !state.isEmpty
      && !(open && !activity.distribution.isEmpty && ["失败", "未执行", "待核实"].contains(state))
      && !(state == "执行中" && title == activity.label)
    {
      meta.append(state)
    }
    let tip = [title, activity.detail, activity.distribution].filter { !$0.isEmpty && $0 != title }
    return (
      title, meta.joined(separator: " · "), activity.icon, ([title] + tip).joined(separator: " · ")
    )
  }
}

extension TurnNote {
  func approvalLabel(in turn: Turn) -> String {
    guard kind == "approve", title == "已允许本次操作", let callID, !callID.isEmpty,
      let row = turn.steps.first(where: { $0["callId"].text == callID })
    else { return title }
    if row.notRun { return "已允许 · 未执行" }
    if row["stale"].flag { return "已允许 · 结果待核实" }
    switch row.liveState {
    case "failed": return "已允许 · 执行失败"
    case "done", "success": return "已允许 · 已完成"
    case "running": return "已允许 · 执行中"
    default: return title
    }
  }
}

extension JSON {
  var livePreviewLine: String {
    let raw = [self["stderr"].text, self["stdout"].text].first { !$0.isEmpty } ?? ""
    if let tail = raw.split(whereSeparator: \.isNewline)
      .reversed()
      .map({ $0.trimmingCharacters(in: .whitespacesAndNewlines) })
      .first(where: { !$0.isEmpty })
    {
      return String(tail.prefix(120))
    }
    let cmd = self["command"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    if !cmd.isEmpty {
      return String(cmd.split(whereSeparator: \.isNewline).first?.prefix(100) ?? "")
    }
    return self["path"].text
  }

  var childSummaryLines: [String] {
    guard self["childRun"] != .null else { return [] }
    return self["childRun"]["activity"].list.compactMap { entry in
      let title = entry["title"].text.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !title.isEmpty else { return nil }
      let state = Turn.stepLabel(entry["state"].text)
      let excerpt =
        entry["excerpt"].text.split(whereSeparator: \.isNewline)
        .map { $0.trimmingCharacters(in: .whitespaces) }
        .first { !$0.isEmpty } ?? ""
      let suffix = excerpt.isEmpty ? "" : " — " + String(excerpt.prefix(80))
      return state + " · " + title + suffix
    }
  }
}

extension Turn {
  func evidenceStepKey(from line: String) -> String? {
    guard line.hasPrefix("#") else { return nil }
    let digits = line.dropFirst().prefix(while: \.isNumber)
    guard let oneBased = Int(digits), oneBased > 0 else { return nil }
    let target = oneBased - 1
    if let matched = steps.firstIndex(where: { Int($0["index"].text) == target }) {
      return stepKey(matched)
    }
    return steps.indices.contains(target) ? stepKey(target) : nil
  }

  func outcomeDisplay() -> (verified: Bool, headline: String, evidence: [String])? {
    guard let outcome, !outcome["reason"].text.isEmpty else { return nil }
    let verified = outcome["level"] == "verified"
    let evidence = outcome["evidence"].list.map(\.text).filter { !$0.isEmpty }
    let headline =
      verified
      ? (evidence.isEmpty ? "结论已通过实测核验" : "已通过实测核验 · \(evidence.count) 项证据")
      : outcome["reason"].text
    return (verified, headline, evidence)
  }
}

extension String {
  func clippedStepPreview(maxLines: Int = 14, maxChars: Int = 1400) -> (
    preview: String, hiddenLines: Int, truncated: Bool
  ) {
    let lines = split(separator: "\n", omittingEmptySubsequences: false)
    if lines.count <= maxLines && count <= maxChars {
      return (self, 0, false)
    }
    let tail = lines.suffix(maxLines).joined(separator: "\n")
    let hidden = max(0, lines.count - maxLines)
    if tail.count <= maxChars {
      return (tail, hidden, true)
    }
    return (String(tail.suffix(maxChars)), hidden, true)
  }
}
