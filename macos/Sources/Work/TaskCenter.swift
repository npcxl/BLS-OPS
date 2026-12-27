import SwiftUI

struct WorkTaskCenter: View {
  @Bindable var store: Workspace
  @Environment(\.dismiss) var dismiss
  @State private var query = ""
  @State private var section = 0
  @State private var reportTarget = ""
  @State private var template = ""
  @State private var scheduled = ""
  @AppStorage("workTemplates") private var encoded = Data()
  let tabs = [
    ("总览", "checklist"), ("报告", "doc.text.magnifyingglass"), ("模板与定时", "clock"),
    ("分支", "arrow.triangle.branch"), ("用量", "waveform.path.ecg"),
  ]
  var templates: [String] {
    get { (try? JSONDecoder().decode([String].self, from: encoded)) ?? [] }
    nonmutating set { if let data = try? JSONEncoder().encode(newValue) { encoded = data } }
  }
  var turns: [Turn] {
    (store.chat?.turns ?? []).reversed().filter {
      query.isEmpty || $0.prompt.localizedCaseInsensitiveContains(query)
        || $0.answer.localizedCaseInsensitiveContains(query)
    }
  }
  var body: some View {
    let tasks = store.loadedTasks
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 12) {
        Text("任务工具").font(.headline)
        Picker("工具", selection: $section) {
          ForEach(tabs.indices, id: \.self) { i in
            Text(tabs[i].0).tag(i)
          }
        }
        .labelsHidden()
        .pickerStyle(.segmented)
        .onChange(of: section) { _, page in
          query = ""
          if page != 1 { reportTarget = "" }
        }
        Spacer(minLength: 8)
        Button("关闭", systemImage: "xmark") { dismiss() }
          .labelStyle(.iconOnly)
          .buttonStyle(.borderless)
          .help("关闭")
          .keyboardShortcut(.cancelAction)
      }
      .padding(.horizontal, 18)
      .padding(.vertical, 12)

      Divider()

      Group {
        switch section {
        case 0:
          if tasks.isEmpty {
            ContentUnavailableView(
              "当前没有运行中的任务", systemImage: "checklist",
              description: Text("发起对话巡检或安排定时任务后，可在此实时查看并切换。"))
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            overview(tasks)
          }
        case 1: CallReport(store: store, target: $reportTarget).padding(16)
        case 2: templatesPanel
        default: timeline.padding(16)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
    .frame(width: 780, height: 500, alignment: .topLeading)
  }
  func overview(_ tasks: [LoadedTask]) -> some View {
    let groups = Dictionary(grouping: tasks, by: \.group)
    let order = tasks.map(\.group).reduce(into: [String]()) {
      if !$0.contains($1) { $0.append($1) }
    }
    return List {
      ForEach(order, id: \.self) { key in
        let rows = groups[key] ?? []
        Section {
          ForEach(rows) { row in
            Button {
              if store.selected == row.owner {
                reportTarget = row.id
                section = 1
              } else {
                store.choose(row.owner)
                dismiss()
              }
            } label: {
              HStack {
                Text(row.goal).lineLimit(1)
                Spacer()
                Text(row.progress).foregroundStyle(.secondary).monospacedDigit()
              }.contentShape(Rectangle()).padding(.vertical, 5)
            }.buttonStyle(.plain)
          }
        } header: {
          HStack {
            Text(rows.first?.name ?? key)
            Spacer()
            Text(
              "进行中 \(rows.filter(\.active).count)  ·  失败 \(rows.filter(\.failed).count)  ·  总计 \(rows.count)"
            )
          }
        }
      }
    }
  }
  var timeline: some View {
    VStack {
      WorkSearchField("搜索当前对话", text: $query)
      List(turns) { turn in
        VStack(alignment: .leading, spacing: 7) {
          HStack {
            Text(turn.prompt).lineLimit(1).fontWeight(.medium)
            Spacer()
            Text(turn.statusTitle).foregroundStyle(.secondary)
            Button("定位") {
              store.showHistory(turn)
              dismiss()
            }
            if section == 3 {
              Button("从此处分支") {
                store.branch(at: turn)
                dismiss()
              }.disabled(turn.active)
            }
          }
          if section == 3 {
            ForEach([turn.prompt, turn.answer].indices, id: \.self) { index in
              let text = index == 0 ? turn.prompt : turn.answer
              if !text.isEmpty {
                HStack {
                  Text(index == 0 ? "我" : turn.model ?? "助手").foregroundStyle(.secondary).frame(
                    width: 102, alignment: .leading)
                  Text(text).lineLimit(3).textSelection(.enabled)
                  Spacer()
                  Button("插入草稿") {
                    store.appendDraft(text)
                    dismiss()
                  }
                  Button(templates.contains(text) ? "已收藏" : "收藏为模板") {
                    templates.insert(text, at: 0)
                  }.disabled(templates.contains(text))
                }
              }
            }
          } else {
            Text(turn.model ?? "未记录模型").font(.caption)
            if let usage = turn.usage {
              UsageDetails(context: usage)
            } else {
              Text("未记录用量").foregroundStyle(.secondary)
            }
          }
        }.padding(.vertical, 5)
      }.overlay {
        if turns.isEmpty {
          if query.isEmpty {
            ContentUnavailableView("当前没有对话记录", systemImage: "text.bubble")
          } else {
            ContentUnavailableView.search(text: query)
          }
        }
      }
    }
  }
  var templatesPanel: some View {
    HStack(alignment: .top, spacing: 0) {
      VStack(alignment: .leading, spacing: 10) {
        VStack(alignment: .leading, spacing: 2) {
          Text("常用提示词").font(.title3.weight(.semibold))
          Text("仅保存在本机，请勿填写密钥。").font(.caption).foregroundStyle(.secondary)
        }
        TextField("输入可复用指令…", text: $template, axis: .vertical)
          .textFieldStyle(.plain)
          .multilineTextAlignment(.leading)
          .lineLimit(2...4)
          .padding(8)
          .background(RoundedRectangle(cornerRadius: 8).fill(Color(nsColor: .controlBackgroundColor)))
          .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.10), lineWidth: 1))
        Button("保存为模板", systemImage: "plus") {
          let trimmed = template.trimmingCharacters(in: .whitespacesAndNewlines)
          guard !trimmed.isEmpty, !templates.contains(trimmed) else { return }
          templates.insert(trimmed, at: 0)
          template = ""
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        .disabled(
          template.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || templates.contains(template.trimmingCharacters(in: .whitespacesAndNewlines)))
        List {
          ForEach(templates, id: \.self) { text in
            HStack(spacing: 6) {
              Button {
                store.appendDraft(text)
                dismiss()
                store.focusInput()
              } label: {
                Text(text).font(.callout).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
              }
              .buttonStyle(.plain)
              Button("用于定时", systemImage: "clock") { scheduled = text }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("用于定时")
              Button("删除模板", systemImage: "trash", role: .destructive) {
                templates.removeAll { $0 == text }
              }
              .labelStyle(.iconOnly)
              .buttonStyle(.borderless)
            }
            .padding(.vertical, 2)
          }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .overlay {
          if templates.isEmpty {
            Text("暂无模板，上方可快速收藏常用巡检词。")
              .font(.caption)
              .foregroundStyle(.secondary)
              .multilineTextAlignment(.center)
              .padding()
          }
        }
      }
      .padding(14)
      .frame(width: 268, alignment: .leading)
      .frame(maxHeight: .infinity, alignment: .top)

      Divider()

      Automations(store: store, embedded: true)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .environment(\.scheduledTemplate, scheduled)
        .onChange(of: store.creating) { _, creating in if creating { dismiss() } }
    }
  }
}
extension Workspace {
  func branch(at turn: Turn) {
    guard let chat, !turn.active,
      let index = chat.turns.firstIndex(where: { $0.id == turn.id })
    else { return }
    let previous = chat.turns[...index].map { entry in
      var copy = entry
      copy.id = UUID().uuidString
      copy.archived = true
      if copy.active { copy.status = "interrupted" }
      return copy
    }
    let branch = ExtremeWorkspace(
      title: chat.title + " · 分支", serverId: chat.serverId, turns: previous,
      database: chat.database, preference: chat.preference, modelChoice: chat.modelChoice)
    chats.insert(branch, at: 0)
    choose(branch.id)
    save(branch.id)
  }
}

extension EnvironmentValues {
  @Entry var scheduledTemplate: String = ""
}

struct ReportEntry: Identifiable {
  let id: String
  let step: JSON
  var name: String { step["tool"].text.isEmpty ? step["sourceTool"].text : step["tool"].text }
  var mcp: Bool {
    name.hasPrefix("mcp__") || step["sourceTool"].text.hasPrefix("mcp__")
      || step["command"].text.hasPrefix("mcp://")
  }
  var title: String { step["summary"].text.isEmpty ? name : step["summary"].text }
  var state: String { step["state"].text }
  var output: String {
    [step["stdout"].text, step["stderr"].text].filter { !$0.isEmpty }.joined(separator: "\n")
  }
  var time: Int? { Int(step["elapsedMs"].text) }
}
struct CallSummary {
  let entries: [ReportEntry]
  init(turns: [Turn], target: String, filter: String, mcp: Bool) {
    var selected = [ReportEntry]()
    for turn in turns where target.isEmpty || turn.id == target {
      for (i, step) in turn.steps.enumerated() where step["category"] != "internal" {
        let entry = ReportEntry(id: turn.id + "-" + String(i), step: step)
        guard !mcp || entry.mcp else { continue }
        let text = [entry.name, entry.title, step["command"].text, step["server"].text].joined(
          separator: " ")
        if filter.isEmpty || text.localizedCaseInsensitiveContains(filter) {
          selected.append(entry)
        }
      }
    }
    entries = selected
  }
  var known: [ReportEntry] { entries.filter { ["success", "failed", "done"].contains($0.state) } }
  var rate: String {
    guard !known.isEmpty else { return "—" }
    return String(
      format: "%.1f%%",
      Double(known.filter { $0.state != "failed" }.count) * 100 / Double(known.count))
  }
  var mean: String {
    let times = known.compactMap(\.time)
    return times.isEmpty ? "—" : "\(times.reduce(0,+)/times.count) ms"
  }
  var markdown: String {
    let header = ["# BLS Work · 调用报告", "仅包含工具、结果和耗时，省略参数和输出。", "成功率 " + rate + " · 平均耗时 " + mean]
    return
      (header
      + entries.map { entry in
        let tool = String(
          entry.name.filter { $0.isLetter || $0.isNumber || "_-.".contains($0) }.prefix(120))
        return "- " + tool + " · " + Turn.stepLabel(entry.state) + " · "
          + (entry.time.map { String($0) + " ms" } ?? "—")
      }).joined(separator: "\n\n")
  }
}

struct CallReport: View {
  let store: Workspace
  @State private var query = ""
  @Binding var target: String
  @State private var mcp = false
  @State private var notice = ""
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    let turns = store.chat?.turns ?? []
    let report = CallSummary(turns: turns, target: target, filter: query, mcp: mcp)
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Picker("任务", selection: $target) {
          Text("当前对话全部任务").tag("")
          ForEach(turns) { turn in Text(String(turn.prompt.prefix(34))).tag(turn.id) }
        }.labelsHidden().frame(maxWidth: 220)
        WorkSearchField("查找工具或操作", text: $query)
        Toggle("仅 MCP", isOn: $mcp)
        Button("导出报告", systemImage: "square.and.arrow.up") {
          Task {
            do {
              let saved = try await store.runtime.call(
                "extreme_export_report", ["content": .string(report.markdown)])
              notice = saved.flag ? "已导出" : ""
            } catch { notice = error.localizedDescription }
          }
        }.disabled(report.entries.isEmpty)
      }
      HStack {
        Text("已知结果  " + String(report.known.count))
        Divider().frame(height: 14)
        Text("成功率  " + report.rate)
        Divider().frame(height: 14)
        Text("平均耗时  " + report.mean)
        Spacer()
        Text(notice)
      }.font(.callout).foregroundStyle(.secondary)
      List(report.entries) { entry in
        DisclosureGroup {
          VStack(alignment: .leading, spacing: 6) {
            Text(entry.step["command"].text).font(.body.monospaced())
            Text(entry.output).font(.callout.monospaced())
            if entry.step["truncated"].flag { Text("输出已截断") }
            if !entry.output.isEmpty {
              Button("引用结果到草稿", systemImage: "text.quote") {
                store.appendDraft(
                  "> " + entry.output.replacingOccurrences(of: "\n", with: "\n> ") + "\n")
                dismiss()
              }
            }
          }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
        } label: {
          HStack {
            Text(entry.title).lineLimit(1)
            Spacer()
            Text(Turn.stepLabel(entry.state)).foregroundStyle(.secondary)
            if let time = entry.time { Text("\(time) ms").monospacedDigit() }
          }
        }
      }.overlay {
        if report.entries.isEmpty {
          ContentUnavailableView("暂无匹配的操作记录", systemImage: "doc.text.magnifyingglass")
        }
      }
    }
  }
}

struct LoadedTask: Identifiable {
  let id, group, owner, name, goal, progress: String
  let active, failed: Bool
  let updated: Int64
}

extension Workspace {
  // The overview indexes runtime tasks. A persisted conversation by itself is not a live task.
  var loadedTasks: [LoadedTask] {
    chats.flatMap { row in
      row.turns.compactMap { turn -> LoadedTask? in
        let snapshot = snapshots[turn.id]
        guard snapshot != nil || turn.active else { return nil }
        let name =
          servers.first { $0.id == row.serverId }?.name ?? row.database?.name ?? snapshot?.server
          ?? row.serverId
        let group =
          row.serverId.isEmpty
          ? (snapshot.flatMap { $0.sessionId.isEmpty ? nil : $0.sessionId } ?? turn.id)
          : row.serverId
        let done = turn.steps.filter {
          ["success", "failed", "done", "skipped"].contains($0.liveState)
        }.count
        let progress = "\(turn.statusTitle) · \(done)/\(turn.steps.count)"
        return LoadedTask(
          id: turn.id, group: group, owner: row.id, name: name,
          goal: turn.prompt.isEmpty ? row.title : turn.prompt, progress: progress,
          active: turn.active, failed: turn.status == "failed",
          updated: snapshot?.updatedAt ?? row.updatedAt)
      }
    }.sorted { $0.active != $1.active ? $0.active : $0.updated > $1.updated }
  }
}
