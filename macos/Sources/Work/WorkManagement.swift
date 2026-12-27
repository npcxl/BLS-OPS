import SwiftUI

extension Workspace {
  func automationPolicy(_ row: ExtremeWorkspace) -> JSON {
    .object(["mode": .string(effectiveMode(row)), "protectedPaths": protectedPaths])
  }
}
struct Automations: View {
  @Environment(\.scheduledTemplate) private var scheduledTemplate
  let store: Workspace
  var embedded = false
  @State private var selected = ""
  @State private var editing: JSON?
  @State private var deleting = false
  @State private var busy = false
  var selectedJob: JSON? { store.jobs.first { $0["id"].text == selected } ?? store.jobs.first }
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      HStack {
        Text("自动化任务").font(.title3.weight(.semibold))
        Spacer()
        Button("刷新", systemImage: "arrow.clockwise") { store.perform { try await store.counts() } }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle())
          .help("刷新")
        Button("新建自动化任务", systemImage: "plus") { editing = .object([:]) }
      }
      if store.jobs.isEmpty {
        ContentUnavailableView(
          "安排一次巡检或发布", systemImage: "calendar.badge.clock",
          description: Text("也可以在对话里附上 ZIP 或 Git 地址，安排发布。\n调度以本地电脑时间为准。")
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        HSplitView {
          List(selection: $selected) {
            ForEach(store.jobs.indices, id: \.self) { i in
              let job = store.jobs[i]
              VStack(alignment: .leading, spacing: 5) {
                Text(job["spec"]["title"].text).fontWeight(.medium)
                Text(status(job)).font(.caption).foregroundStyle(.secondary)
              }.tag(job["id"].text)
            }
          }.listStyle(.plain).frame(minWidth: 155, idealWidth: 220, maxWidth: 280)
          if let job = selectedJob {
            let spec = job["spec"]
            let row = store.chats.first {
              $0.id == spec["workspaceId"].text && $0.serverId == spec["serverId"].text
            }
            Form {
              Section("任务详情") {
                LabeledContent("任务", value: spec["title"].text)
                LabeledContent("状态", value: status(job))
                if let due = Double(job["dueAt"].text), due > 0 {
                  LabeledContent(
                    "本地电脑时间", value: Date(timeIntervalSince1970: due / 1000).formatted())
                }
                Text(spec["prompt"].text).textSelection(.enabled)
                if let row { Button("打开对话") { store.choose(row.id) } }
              }
              Section("执行记录") {
                Text(job["result"].text.isEmpty ? "暂无执行记录" : job["result"].text).textSelection(
                  .enabled)
              }
              HStack {
                if job["status"] == "scheduled" { Button("暂停") { change(job, "pause") } }
                if ["draft", "scheduled", "paused"].contains(job["status"].text)
                {
                  Button(job["status"] == "paused" ? "编辑并恢复" : "编辑") { editing = job }
                }
                if job["status"] == "failed" {
                  Button("重新安排") { editing = .object(["spec": spec]) }
                }
                Spacer()
                Button("删除", role: .destructive) { deleting = true }.disabled(
                  job["status"] == "running")
              }.disabled(busy)
            }.formStyle(.grouped).frame(minWidth: 260)
          }
        }
      }
    }.padding(embedded ? 14 : 20)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      .onChange(of: scheduledTemplate, initial: true) { _, value in
        if !value.isEmpty { editing = .object([:]) }
      }
      .sheet(isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } })) {
        if let editing { AutomationEditor(store: store, job: editing, template: scheduledTemplate) }
      }
      .alert("删除这项自动化任务？", isPresented: $deleting, presenting: selectedJob) { job in
        Button("取消", role: .cancel) {}
        Button("删除", role: .destructive) { change(job, "delete") }
      } message: {
        Text($0["spec"]["title"].text)
      }
  }
  func status(_ job: JSON) -> String {
    let code = job["status"].text
    return [
      "draft": "草稿", "scheduled": "已安排", "running": "执行中", "paused": "已暂停", "failed": "失败",
      "success": "已完成",
    ][code] ?? code
  }
  func change(_ job: JSON, _ action: String) {
    busy = true
    store.perform {
      defer { busy = false }
      try await store.runtime.call(
        "work_automation_change",
        ["id": job["id"], "revision": job["revision"], "action": .string(action)])
      try await store.counts()
    }
  }
}
struct AutomationEditor: View {
  let store: Workspace
  let job: JSON
  let template: String
  var request: AutomationRequest? = nil
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  @State private var prompt = ""
  @State private var owner = ""
  @State private var options = ScheduleOptions()
  @State private var source = "git"
  @State private var zip: URL?
  @State private var html = ""
  @State private var progress: Int?
  @State private var prepared: ReleasePackage?
  @State private var deploy = false
  @State private var repo = ""
  @State private var branch = "main"
  @State private var target = ""
  @State private var output = "."
  @State private var health = ""
  @State private var confirmRelease = false
  @State private var dateChosen = true
  private var previousName: String {
    job["spec"]["workspaceId"].text == owner && job["spec"]["source"] == "file"
      ? job["spec"]["fileName"].text : ""
  }
  private var ready: Bool {
    if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || date <= Date.now || !dateChosen { return false }
    if options.notify != "off" && options.channels.isEmpty { return false }
    if !deploy {
      return !prompt.isEmpty && options.validInterval && (options.end(.current) ?? .distantFuture) >= date
    }
    guard !target.isEmpty else { return false }
    switch source {
    case "html": return !html.isEmpty
    case "file": return zip != nil || !previousName.isEmpty
    default: return !repo.isEmpty && !branch.isEmpty
    }
  }
  @State private var date = Date.now.addingTimeInterval(3600)
  @State private var busy = false
  @State private var issue = ""
  var candidates: [ExtremeWorkspace] {
    store.chats.filter { row in
      row.database == nil && store.servers.contains { $0.id == row.serverId }
    }
  }
  var body: some View {
    VStack(alignment: .leading) {
      Text(job["id"] == .null ? "新建自动化任务" : "编辑自动化任务").font(.title3.weight(.semibold))
      Form {
        if candidates.isEmpty {
          Button("先新建服务器对话") {
            dismiss()
            store.creating = true
          }
        } else {
          Picker("服务器对话", selection: $owner) {
            ForEach(candidates) { row in
              Text((store.servers.first { $0.id == row.serverId }?.name ?? "") + " / " + row.title)
                .tag(row.id)
            }
          }.disabled(job["id"] != .null || request != nil)
            .onChange(of: owner) { old, _ in
              guard !old.isEmpty else { return }
              options.additional = []
              zip = nil
              prepared = nil
              target = ""
              health = ""
            }
          WorkFormField("任务名称", text: $name)
          Picker("任务类型", selection: $deploy) {
            Text("只读巡检").tag(false)
            Text("发布").tag(true)
          }.pickerStyle(.segmented).disabled(job["id"] != .null)
            .onChange(of: deploy) { _, _ in options.additional = [] }
          if deploy {
            ReleaseFields(source: $source, repo: $repo, branch: $branch, file: $zip, html: $html, previousName: previousName)
              .onChange(of: zip) { _, _ in prepared = nil }
              .onChange(of: html) { _, _ in prepared = nil }
              .onChange(of: source) { _, _ in prepared = nil }
            if source != "html" { WorkFormField("产物目录", text: $output) }
            WorkFormField("发布目录", text: $target)
            WorkFormField("健康检查 URL（可选）", text: $health)
          } else {
            WorkFormTextArea("只读巡检内容", text: $prompt, lines: 2...6)
          }
          DatePicker("首次运行", selection: $date, in: Date.now...)
            .onChange(of: date) { _, _ in dateChosen = true }
          if !dateChosen { Text("请核对并选择首次运行时间。").foregroundStyle(.secondary) }
          if let row = candidates.first(where: { $0.id == owner }) {
            ScheduleFields(store: store, row: row, candidates: candidates, deploy: deploy,
              creating: job["id"] == .null, date: dateChosen ? date : nil, options: $options)
          }
          if deploy {
            Text("验证通过后再替换。只发布已构建的静态文件，切换后复检失败会尝试恢复原目录。")
            if source != "git" {
              Text("确认时暂存文件，到点重新校验 SHA-256。请保留暂存副本。")
            }
          } else { Text("使用默认 AI 模型，只读执行。") }
          Text("调度以本地电脑时间为准。到期时需要保持应用运行和服务器在线。").foregroundStyle(.secondary)
        }
      }.formStyle(.grouped).disabled(busy)
      if let progress { ProgressView("正在暂存部署包 · \(progress)%", value: Double(progress), total: 100) }
      if !issue.isEmpty { WorkIssue(issue).textSelection(.enabled) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        if let row = candidates.first(where: { $0.id == owner }) {
          Button("保存草稿") { save(row, false) }
          Button("确认安排") {
            if deploy || !options.additional.isEmpty || options.notify != "off" || options.ending {
              confirmRelease = true
            } else { save(row, true) }
          }.disabled(!ready)
          .alert(deploy ? "确认安排发布？" : "确认安排巡检？", isPresented: $confirmRelease) {
            Button("取消", role: .cancel) {}
            Button(deploy ? "确认发布" : "确认安排") { save(row, true) }
          } message: {
            Text(confirmation(row))
          }
        }
      }.disabled(busy)
    }.padding(20).frame(width: 560, height: 620).interactiveDismissDisabled(busy)
      .onAppear {
        let spec = job["spec"]
        deploy = spec["kind"] == "deploy"
        repo = spec["repo"].text
        branch = spec["gitRef"].text.isEmpty ? "main" : spec["gitRef"].text
        target = spec["target"].text
        output = spec["output"].text.isEmpty ? "." : spec["output"].text
        health = spec["health"].text
        options = ScheduleOptions(spec)
        source = spec["source"] == "file" ? "file" : "git"
        dateChosen = request == nil
        owner =
          spec["workspaceId"].text.isEmpty
          ? (candidates.first { $0.id == store.selected } ?? candidates.first)?.id ?? ""
          : spec["workspaceId"].text
        name = spec["title"].text.isEmpty ? String(template.prefix(24)) : spec["title"].text
        prompt = spec["prompt"].text.isEmpty ? template : spec["prompt"].text
        if let due = Double(job["dueAt"].text), due / 1000 > Date.now.timeIntervalSince1970 {
          date = Date(timeIntervalSince1970: due / 1000)
          dateChosen = true
        }
      }
  }
  private func confirmation(_ row: ExtremeWorkspace) -> String {
    let all = [row] + options.choices(candidates, row: row).filter { options.additional.contains($0.id) }
    let hosts = all.map { chat in store.servers.first { $0.id == chat.serverId }?.name ?? chat.title }
    var lines = [hosts.joined(separator: "、"), date.formatted()]
    if deploy {
      lines.append(source == "git" ? repo + " · " + branch : source == "html" ? "index.html" : zip?.lastPathComponent ?? previousName)
      lines.append("到期后将替换整个目录 " + target)
    }
    if options.notify != "off" { lines.append("结果通知 · \(options.channels.count) 个渠道") }
    return lines.joined(separator: "\n")
  }
  private func bindPackage(_ input: Args, row: ExtremeWorkspace, schedule: Bool) async throws -> Args {
    guard let directory = store.dataDirectory else { throw WorkError("尚未打开应用数据目录。") }
    if schedule && store.effectiveMode(row) == "readonly" { throw WorkError("只读模式下不能发布") }
    var result = input
    let package: ReleasePackage
    if let prepared {
      package = prepared
    } else if zip != nil || source == "html" {
      let local = source == "file" ? zip : nil
      let page = source == "html" ? html : nil
      package = try await Task.detached {
        try ReleasePackage.prepare(at: directory, owner: row.id, file: local, html: page)
      }.value
      prepared = package
    } else {
      guard !previousName.isEmpty else { return result }
      let original = job["spec"]
      for key in ["attachmentId","fileName","path","sha256"] { result[key] = original[key] }
      if !schedule || !original["path"].text.isEmpty { return result }
      let id = original["attachmentId"].text
      let file = try ReleasePackage.location(directory, owner: row.id, id: id)
      package = ReleasePackage(id: id, name: previousName, file: file)
    }
    result["attachmentId"] = .string(package.id)
    result["fileName"] = .string(package.name)
    if schedule {
      guard let session = store.sessions[row.serverId],
        let current = store.chats.first(where: { $0.id == row.id }),
        current.serverId == row.serverId, store.effectiveMode(current) != "readonly"
      else { throw WorkError("请连接目标服务器并核对发布权限。") }
      progress = 0
      let staged = try await package.stage(runtime: store.runtime, session: session, owner: row.id) {
        progress = $0
      }
      guard store.sessions[row.serverId] == session else { throw WorkError("目标连接已变化，请重新确认。") }
      result["path"] = .string(staged.0)
      result["sha256"] = .string(staged.1)
    }
    return result
  }
  func save(_ row: ExtremeWorkspace, _ schedule: Bool) {
    guard !busy, row.id == owner, request == nil || (request?.owner == row.id && row.serverId == job["spec"]["serverId"].text)
    else { return }
    var spec = job["spec"].object
    if deploy && source == "file" && previousName.isEmpty && zip == nil && schedule { return }
    for key in ["source", "repo", "gitRef", "attachmentId", "fileName", "path", "sha256", "target", "output", "health"] {
      spec[key] = ""
    }
    if deploy {
      spec["source"] = source == "git" ? "git" : "file"
      if source == "git" {
        spec["repo"] = .string(repo)
        spec["gitRef"] = .string(branch)
      }
      spec["target"] = .string(target)
      spec["output"] = source == "html" ? "." : .string(output)
      spec["health"] = .string(health)
    }
    spec.merge([
      "serverId": .string(row.serverId), "workspaceId": .string(row.id), "kind": deploy ? "deploy" : "check",
      "title": .string(name), "prompt": .string(prompt),
      "locale": .string(Workspace.interfaceLocale),
    ]) { _, new in new }
    busy = true
    issue = ""
    Task {
      defer {
        busy = false
        progress = nil
      }
      do {
        spec = try options.applying(to: spec, row: row, candidates: candidates, creating: job["id"] == .null)
        if deploy && source != "git" {
          spec = try await bindPackage(spec, row: row, schedule: schedule)
        }
        guard let live = store.chats.first(where: { $0.id == row.id }), live.serverId == row.serverId,
          store.automationPolicy(live) == store.automationPolicy(row)
        else { throw WorkError("对话或权限已变化，请重新确认。") }
        let saved = try await store.runtime.call(
          "work_automation_save",
          [
            "spec": .object(spec), "id": job["id"],
            "revision": job["revision"] == .null ? 0 : job["revision"], "schedule": .bool(schedule),
            "policy": store.automationPolicy(row),
            "dueAt": .int(Int64(date.timeIntervalSince1970 * 1000)),
          ])
        if let request {
          let state = saved["status"] == "scheduled" ? "已安排" : "已保存草稿"
          store.finishLocalRequest(request.owner, text: request.text, reply: state + " · " + name)
        }
        dismiss()
        try await store.counts()
      } catch { issue = error.localizedDescription }
    }
  }
}

struct SecurityView: View {
  let store: Workspace
  @State private var tab = 0
  @State private var scope = "全部类型"
  @State private var query = ""
  @State private var editing: JSON?
  @State private var removing: JSON?
  var rows: [JSON] {
    store.security[["watches", "incidents", "channels", "history"][tab]].list.filter { row in
      let db =
        row["source"] == "database" || row["database"] != .null
        || store.security["watches"].list.contains {
          $0["id"] == row["watchId"] && $0["source"] == "database"
        }
      return (tab >= 2 || scope == "全部类型" || (scope == "数据库") == db)
        && (query.isEmpty || row.serialized.localizedCaseInsensitiveContains(query))
    }
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      HStack {
        Text("安全中心").font(.title3.weight(.semibold))
        Spacer()
        Button("刷新", systemImage: "arrow.clockwise") { store.perform { try await store.counts() } }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle())
          .help("刷新")
        if tab != 2 { Button("新建值守", systemImage: "plus") { editing = .object([:]) } }
      }
      HStack {
        Picker("分类", selection: $tab) {
          Text("值守任务").tag(0)
          Text("安全事件").tag(1)
          Text("通知渠道").tag(2)
          Text("操作记录").tag(3)
        }.pickerStyle(.menu).labelsHidden().fixedSize().onChange(of: tab) { _, _ in
          query = ""
        }
        if tab < 2 {
          Picker("类型", selection: $scope) {
            ForEach(["全部类型", "服务器", "数据库"], id: \.self) { Text($0) }
          }.labelsHidden().fixedSize()
        }
        if tab != 2 {
          WorkSearchField(["搜索值守任务", "搜索安全事件", "", "搜索操作记录"][tab], text: $query)
        }
      }
      if tab == 2 {
        NotificationChannels(store: store)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
      } else if rows.isEmpty && (!query.isEmpty || (tab < 2 && scope != "全部类型")) {
        ContentUnavailableView {
          Label("没有符合条件的记录", systemImage: "magnifyingglass")
        } actions: {
          Button("清除筛选") {
            query = ""
            scope = "全部类型"
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if rows.isEmpty {
        ContentUnavailableView(
          ["暂无值守任务", "暂无安全事件", "暂无通知渠道", "暂无操作记录"][tab], systemImage: "shield"
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        List {
          ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
            HStack {
              if tab == 0 {
                watch(row)
              } else if tab == 1 {
                incident(row)
              } else {
                LabeledContent(row["action"].text, value: row["detail"].text)
              }
            }.padding(.vertical, 6)
          }
        }.listStyle(.plain)
      }
    }.padding(20)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      .sheet(isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } })) {
        if let editing { WatchEditor(store: store, item: editing) }
      }
      .onAppear {
        switch store.pendingSurface {
        case .security(let index): tab = index
        case .watch:
          if let row = store.chat {
            editing = .object(["serverId": .string(row.serverId), "requestOwner": .string(row.id),
              "request": .string(row.draft)])
          }
        default: return
        }
        store.pendingSurface = nil
      }
      .alert(
        "移除此值守任务？",
        isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
        presenting: removing
      ) { w in
        Button("取消", role: .cancel) {}
        Button("移除", role: .destructive) { act(w, "remove") }
      } message: {
        Text($0["path"].text)
      }
  }
  @ViewBuilder func watch(_ row: JSON) -> some View {
    let coverage = WatchCoverage(row)
    VStack(alignment: .leading) {
      Text(row["path"].text).textSelection(.enabled)
      Text(
        (store.servers.first { $0.id == row["serverId"].text }?.name ?? row["serverId"].text)
          + " · " + SecurityLabel.text(row["source"].text)
      ).foregroundStyle(.secondary)
      if !row["issue"].text.isEmpty {
        WorkIssue(row["issue"].text).textSelection(.enabled)
      } else if !coverage.gap.isEmpty {
        Text(coverage.gap).foregroundStyle(.orange)
      }
    }
    Spacer()
    if let task = store.chats.first(where: { $0.serverId == row["serverId"].text }) {
      Button("对话") { store.choose(task.id) }
    }
    if row["source"] != "database" { Button("编辑") { editing = row } }
    if coverage.enabled {
      if coverage.eligible {
        Button("重试采集") { act(row, "retry") }.disabled(row["revision"].text.isEmpty)
      }
      Button("暂停") { act(row, "pause") }
    } else {
      Button("重试") { act(row, "retry") }
    }
    Button("移除", role: .destructive) { removing = row }
  }
  @ViewBuilder func incident(_ row: JSON) -> some View {
    VStack(alignment: .leading) {
      Text(SecurityLabel.text(row["signal"].text) + " · " + row["severity"].text)
      Text(row["basis"].text)
      Text(row["assessment"].text).foregroundStyle(.secondary)
    }
    Spacer()
    Menu {
      Button("确认收到") { act(row, "ack") }
      Button("静音一小时") { act(row, "mute") }
      Button("标记为误报") { act(row, "false_positive") }
      Button("关闭事件") { act(row, "closed") }
      Button("重新打开") { act(row, "open") }
    } label: {
      HStack(spacing: 4) {
        Text(incidentStatus(row["status"].text))
          .font(.callout)
        Image(systemName: "chevron.down")
          .font(.system(size: 9, weight: .semibold))
          .foregroundStyle(.secondary)
      }
      .padding(.horizontal, 8)
      .padding(.vertical, 4)
    }
    .menuStyle(.button)
    .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 6, fillOpacity: 0.045, hoverFillOpacity: 0.085))
    .menuIndicator(.hidden)
    .fixedSize()
  }
  func incidentStatus(_ raw: String) -> String {
    [
      "open": "未处理", "ack": "已确认", "muted": "已静音",
      "false_positive": "误报", "closed": "已关闭", "recovered": "已恢复",
    ][raw] ?? raw
  }
  func act(_ row: JSON, _ action: String) {
    store.perform {
      try await store.runtime.call(
        "security_action",
        ["id": row["id"], "action": .string(action), "revision": row["revision"]])
      try await store.counts()
    }
  }
}
private struct WatchCandidate: Identifiable, Hashable {
  let id: String
  let target: String
  let detail: String
  let badge: String
}

struct WatchEditor: View {
  let store: Workspace
  let item: JSON
  @Environment(\.dismiss) private var dismiss
  @State private var server = ""
  @State private var path = ""
  @State private var source = "access"
  @State private var threshold = 10
  @State private var level = 0
  @State private var routes = Set<String>()
  @State private var managing = false
  @State private var inspectOnce = false
  @State private var sample: JSON?
  @State private var ai = false
  @State private var issue = ""
  @State private var busy = false
  @State private var confirm = false
  @State private var probing = false
  @State private var probedLogs = [String]()
  @State private var probedUnits = [String]()
  @State private var probedContainers = [String]()
  @State private var autoMatchedValue = ""

  private var isCreate: Bool { item["id"] == .null }
  private var isServiceSource: Bool {
    ["nginx", "systemd", "docker", "kubernetes", "nodes"].contains(source)
  }

  private var chatPaths: [String] {
    var result = [String]()
    for row in store.chats where row.serverId == server {
      for turn in row.turns {
        for svc in turn.services {
          for key in ["logPaths", "configPaths"] {
            for p in svc[key].list where p.text.hasPrefix("/") {
              if !result.contains(p.text) { result.append(p.text) }
            }
          }
        }
        for step in turn.steps {
          let p = step["path"].text
          if p.hasPrefix("/") && !result.contains(p) { result.append(p) }
        }
      }
    }
    return result
  }

  private var chatServices: [(kind: String, name: String)] {
    var seen = Set<String>()
    var list = [(kind: String, name: String)]()
    for row in store.chats where row.serverId == server {
      for turn in row.turns {
        for svc in turn.services {
          let t = svc["target"]
          let kind = t["kind"].text
          if !t["unit"].text.isEmpty, seen.insert("systemd:" + t["unit"].text).inserted {
            list.append(("systemd", t["unit"].text))
          } else if !t["containerName"].text.isEmpty,
            seen.insert("docker:" + t["containerName"].text).inserted
          {
            list.append(("docker", t["containerName"].text))
          } else if !kind.isEmpty, !svc["name"].text.isEmpty,
            seen.insert(kind + ":" + svc["name"].text).inserted
          {
            list.append((kind, svc["name"].text))
          }
        }
      }
    }
    return list
  }

  private static let allowedLogPrefixes = [
    "/var/log/", "/usr/local/openresty/nginx/logs/", "/usr/local/nginx/logs/", "/www/wwwlogs/",
  ]

  private var allCandidates: [WatchCandidate] {
    var items = [WatchCandidate]()
    var seen = Set<String>()
    func add(_ target: String, detail: String, badge: String) {
      guard !target.isEmpty, seen.insert(target).inserted else { return }
      items.append(WatchCandidate(id: target, target: target, detail: detail, badge: badge))
    }

    switch source {
    case "nginx":
      for unit in probedUnits where ["nginx.service", "openresty.service"].contains(unit) {
        add("nginx:" + unit, detail: "已发现的服务单元", badge: "在线")
      }
      add("nginx:nginx.service", detail: "Nginx 主服务", badge: "推荐")
      add("nginx:openresty.service", detail: "OpenResty 网关服务", badge: "推荐")
    case "systemd":
      for unit in probedUnits where unit.hasSuffix(".service") {
        add("systemd:" + unit, detail: "systemd 单元", badge: "在线")
      }
      for entry in chatServices where entry.kind == "systemd" && entry.name.hasSuffix(".service") {
        add("systemd:" + entry.name, detail: "对话中发现", badge: "历史")
      }
      for unit in ["nginx.service", "sshd.service", "docker.service"] {
        add("systemd:" + unit, detail: "常见系统服务", badge: "预设")
      }
    case "docker":
      add("docker:*", detail: "监控全部容器状态", badge: "推荐")
      for c in probedContainers where c.first?.isLetter == true || c.first?.isNumber == true {
        add("docker:" + c, detail: "运行中容器", badge: "在线")
      }
      for entry in chatServices where ["docker", "compose"].contains(entry.kind) {
        add("docker:" + entry.name, detail: "对话中发现", badge: "历史")
      }
    case "kubernetes":
      add("kubernetes:*", detail: "全部命名空间与 Pod", badge: "推荐")
    case "nodes":
      add("nodes:*", detail: "服务器节点健康与负载", badge: "推荐")
    default:
      let discovered = (probedLogs + chatPaths).filter { candidate in
        Self.allowedLogPrefixes.contains { candidate.hasPrefix($0) }
      }
      let keywordMap: [String: [String]] = [
        "access": ["access", "nginx", "openresty", "wwwlogs"],
        "waf": ["error", "waf", "modsec", "nginx", "openresty"],
        "lua": ["error", "lua", "openresty", "nginx"],
        "auth": ["auth", "secure", "ssh"],
        "audit": ["audit"],
        "firewall": ["ufw", "firewall", "kern", "iptables"],
        "service": ["syslog", "messages", "daemon", "error"],
      ]
      let keys = keywordMap[source] ?? []
      let prioritized = discovered.sorted { a, b in
        let hitA = keys.contains { a.localizedCaseInsensitiveContains($0) }
        let hitB = keys.contains { b.localizedCaseInsensitiveContains($0) }
        if hitA != hitB { return hitA }
        return a < b
      }
      for p in prioritized {
        let matched = keys.contains { p.localizedCaseInsensitiveContains($0) }
        add(p, detail: matched ? "匹配当前日志来源" : "服务器可用日志", badge: probedLogs.contains(p) ? "在线" : "历史")
      }
      let presets: [String: [String]] = [
        "access": ["/var/log/nginx/access.log", "/usr/local/openresty/nginx/logs/access.log"],
        "waf": ["/var/log/nginx/error.log", "/usr/local/openresty/nginx/logs/error.log"],
        "lua": ["/usr/local/openresty/nginx/logs/error.log", "/var/log/nginx/error.log"],
        "auth": ["/var/log/auth.log", "/var/log/secure"],
        "audit": ["/var/log/audit/audit.log"],
        "firewall": ["/var/log/ufw.log", "/var/log/messages"],
        "service": ["/var/log/syslog", "/var/log/messages"],
      ]
      for p in presets[source] ?? [] {
        add(p, detail: "默认路径", badge: "预设")
      }
    }
    return items
  }

  private var visibleCandidates: [WatchCandidate] {
    let trimmed = path.trimmingCharacters(in: .whitespacesAndNewlines)
    let all = allCandidates
    if trimmed.isEmpty || trimmed == autoMatchedValue {
      return Array(all.prefix(8))
    }
    let filtered = all.filter {
      $0.target.localizedCaseInsensitiveContains(trimmed)
        || $0.detail.localizedCaseInsensitiveContains(trimmed)
    }
    return Array((filtered.isEmpty ? all : filtered).prefix(8))
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text(isCreate ? "新建值守" : "编辑值守").font(.title3.weight(.semibold))
        Spacer()
        if probing {
          ProgressView().controlSize(.small)
          Text("自动探测目标…").font(.caption).foregroundStyle(.secondary)
        }
      }
      Form {
        Group {
          Picker("服务器", selection: $server) { ForEach(store.servers) { Text($0.name).tag($0.id) } }
          Picker("日志来源", selection: $source) {
            ForEach(
              [
                "access", "lua", "auth", "service", "waf", "audit", "firewall", "systemd", "docker",
                "nginx", "kubernetes", "nodes",
              ], id: \.self
            ) { Text($0) }
          }
          LabeledContent("日志路径或服务目标") {
            HStack(spacing: 6) {
              TextField(
                isServiceSource ? "例如 \(source):..." : "/var/log/...",
                text: $path,
                prompt: Text(allCandidates.first?.target ?? (isServiceSource ? "\(source):*" : "/var/log/..."))
              )
              .labelsHidden()
              .textFieldStyle(.roundedBorder)
              .multilineTextAlignment(.leading)
              .frame(maxWidth: 215, alignment: .leading)
              Button("自动匹配") {
                applyBestMatch(force: true)
              }
              .controlSize(.small)
              .disabled(allCandidates.isEmpty)
              .help("自动匹配当前来源的最佳路径或服务目标")
            }
          }
        }.disabled(!isCreate)

        if isCreate && !visibleCandidates.isEmpty {
          VStack(alignment: .leading, spacing: 6) {
            Text("自动识别候选（点击填入）").font(.caption).foregroundStyle(.secondary)
            FlowChipLayout(spacing: 6, rowSpacing: 6) {
              ForEach(visibleCandidates) { candidate in
                let active = path == candidate.target
                Button {
                  autoMatchedValue = candidate.target
                  path = candidate.target
                } label: {
                  HStack(spacing: 5) {
                    Text(candidate.badge)
                      .font(.caption2.weight(.semibold))
                      .foregroundStyle(candidate.badge == "在线" ? Color.green : Color.accentColor)
                    Text(candidate.target)
                      .font(.caption.monospaced())
                      .lineLimit(1)
                      .truncationMode(.middle)
                  }
                  .padding(.horizontal, 8)
                  .padding(.vertical, 4)
                }
                .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 7, fillOpacity: 0.04, selected: active))
                .help(candidate.detail)
              }
            }
          }
          .padding(.vertical, 2)
        }

        let service = ["nginx", "docker", "kubernetes", "nodes", "systemd"].contains(source)
        if !service {
          Stepper("同一事件升级为 P2 的次数 \(threshold)", value: $threshold, in: 1...10000)
        }
        Picker("通知条件", selection: $level) {
          Text("不通知").tag(0)
          if !service || level == 1 { Text("仅 P1 紧急").tag(1) }
          Text("P1 和 P2").tag(2)
          Text("所有级别").tag(3)
        }
        if service {
          Text(level == 1 ? "仅通知 P1 时，服务异常只在应用内记录。" : "连续两次确认同一异常才产生 P2 事件。")
            .foregroundStyle(.secondary)
        }
        if level > 0 {
          Button("管理渠道") { managing = true }
          DeliveryPicker(channels: store.security["channels"].list, selected: $routes)
        }
        Toggle("允许模型分析值守事件", isOn: $ai).disabled(store.security["model"] == .null)
        if store.sessions[server] == nil { Text("请先在服务器对话中建立连接。").foregroundStyle(.secondary) }
        if let sample { InspectionResult(sample: sample) }
      }.formStyle(.grouped)
      if !issue.isEmpty { WorkIssue(issue).textSelection(.enabled) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        Button("仅检查一次") { inspectOnce = true }.disabled(
          server.isEmpty || path.isEmpty || store.sessions[server] == nil)
        Button("保存并开启值守") { confirm = true }.disabled(
          server.isEmpty || path.isEmpty || store.sessions[server] == nil || (level > 0 && routes.isEmpty))
      }.disabled(busy)
    }.padding(20).frame(width: 540, height: 500).interactiveDismissDisabled(busy)
      .onAppear {
        server =
          item["serverId"].text.isEmpty
          ? (store.server ?? store.servers.first)?.id ?? "" : item["serverId"].text
        path = item["path"].text
        if !item["source"].text.isEmpty { source = item["source"].text }
        threshold = Int(item["threshold"].text) ?? 10
        level = Int(item["mail"].text) ?? 0
        routes = Set(item["channels"].list.map(\.text))
        ai = item["ai"].flag || item["ai"].text == "1"
        if isCreate { applyBestMatch(force: path.isEmpty) }
      }
      .onChange(of: source) { _, _ in
        if isCreate { applyBestMatch(force: path.isEmpty || path == autoMatchedValue) }
      }
      .task(id: server + "|" + (store.sessions[server] ?? "")) {
        await probeTargets()
      }
      .onChange(of: server + "|" + source + "|" + path) { _, _ in sample = nil }
      .sheet(isPresented: $managing) {
        VStack {
          NotificationChannels(store: store)
          Button("完成") { managing = false }.keyboardShortcut(.cancelAction)
        }.padding().frame(width: 640, height: 500)
      }
      .alert("确认仅检查一次？", isPresented: $inspectOnce) {
        Button("取消", role: .cancel) {}
        Button("检查") { save(once: true) }
      } message: {
        Text("仅检查当前目标，不启用值守、模型分析或通知。\n" + path)
      }
      .alert("确认读取远程日志并开启值守？", isPresented: $confirm) {
        Button("取消", role: .cancel) {}
        Button("确认") { save() }
      } message: {
        Text(
          (store.servers.first { $0.id == server }?.name ?? "") + " · " + path
            + (ai ? "\n允许模型分析值守事件" : "")
            + (level > 0 ? "\n通知渠道 · \(routes.count)" : ""))
      }
  }

  private func applyBestMatch(force: Bool) {
    guard force, let best = allCandidates.first?.target else { return }
    autoMatchedValue = best
    path = best
  }

  private func probeTargets() async {
    guard isCreate, !server.isEmpty, let sid = store.sessions[server] else {
      probedLogs = []
      probedUnits = []
      probedContainers = []
      return
    }
    probing = true
    defer { probing = false }
    var logs = [String]()
    if let probe = try? await store.runtime.call(
      "security_probe", ["serverId": .string(server), "site": "", "logsOnly": true])
    {
      let issues = probe["issues"].object
      logs += probe["paths"].list.map(\.text).filter {
        !$0.isEmpty && issues[$0]?.text != "missing" && issues[$0]?.text != "not_file"
      }
    }
    for dir in ["/var/log", "/var/log/nginx", "/usr/local/openresty/nginx/logs"] {
      if let listing = try? await store.runtime.call(
        "sftp_list_dir", ["sessionId": .string(sid), "path": .string(dir)])
      {
        for entry in listing["entries"].list {
          let kind = entry["kind"].text
          let filePath = entry["path"].text
          if kind != "dir" && kind != "directory" && filePath.hasPrefix("/") && !logs.contains(filePath) {
            logs.append(filePath)
          }
        }
      }
    }
    probedLogs = logs

    if let units = try? await store.runtime.call("service_list", ["sessionId": .string(sid)]) {
      probedUnits = units.list.map { $0["unit"].text }.filter { !$0.isEmpty }
    }
    if let docker = try? await store.runtime.call("docker_snapshot", ["sessionId": .string(sid)]) {
      if docker["available"].flag {
        probedContainers = docker["containers"].list.map { $0["name"].text }.filter { !$0.isEmpty }
      }
    }
    if path.isEmpty || path == autoMatchedValue {
      applyBestMatch(force: true)
    }
  }

  func save(once: Bool = false) {
    guard !busy else { return }
    let request: Args = [
      "serverId": .string(server), "path": .string(path), "source": .string(source),
      "threshold": .int(Int64(threshold)), "ai": .bool(!once && ai),
      "mail": once ? 0 : .int(Int64(level)),
      "channels": .array(once || level == 0 ? [] : routes.sorted().map(JSON.string)),
      "createOnly": .bool(isCreate),
    ]
    issue = ""
    sample = nil
    busy = true
    Task {
      defer { busy = false }
      do {
        let result = try await store.runtime.call("security_watch", ["input": .object(request), "once": .bool(once)])
        if once {
          if request["serverId"]?.text == server && request["source"]?.text == source && request["path"]?.text == path {
            sample = result
          }
          return
        }
        if item["serverId"].text == server,
          let row = store.chats.first(where: { $0.id == item["requestOwner"].text && $0.serverId == server })
        {
          store.finishLocalRequest(row.id, text: item["request"].text, reply: "值守已启动，结果会显示在安全事件中。")
        }
        dismiss()
        try await store.counts()
      } catch { issue = error.localizedDescription }
    }
  }
}
