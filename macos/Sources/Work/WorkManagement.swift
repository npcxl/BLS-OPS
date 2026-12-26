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
          .labelStyle(.iconOnly).help("刷新")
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
                if spec["kind"] == "check",
                  ["draft", "scheduled", "paused"].contains(job["status"].text)
                {
                  Button(job["status"] == "paused" ? "编辑并恢复" : "编辑") { editing = job }
                }
                if job["status"] == "failed", spec["kind"] == "check" {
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
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  @State private var prompt = ""
  @State private var owner = ""
  @State private var frequency = "once"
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
          }.disabled(job["id"] != .null)
          TextField("任务名称", text: $name)
          TextField("只读巡检内容", text: $prompt, axis: .vertical).lineLimit(2...6)
          DatePicker("首次运行", selection: $date, in: Date.now...)
          Picker("重复", selection: $frequency) {
            Text("仅一次").tag("once")
            Text("每天").tag("daily")
            Text("工作日").tag("weekdays")
            Text("每周").tag("weekly")
            Text("每月").tag("monthly")
            if frequency == "interval" { Text("保留原间隔").tag("interval") }
          }
          Text("调度以本地电脑时间为准。到期时需要保持应用运行和服务器在线。").foregroundStyle(.secondary)
        }
      }.formStyle(.grouped)
      if !issue.isEmpty { WorkIssue(issue).textSelection(.enabled) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        if let row = candidates.first(where: { $0.id == owner }) {
          Button("保存草稿") { save(row, false) }
          Button("确认安排") { save(row, true) }.disabled(
            name.isEmpty || prompt.isEmpty || date <= Date.now)
        }
      }.disabled(busy)
    }.padding(20).frame(width: 530, height: 460).interactiveDismissDisabled(busy)
      .onAppear {
        let spec = job["spec"]
        owner =
          spec["workspaceId"].text.isEmpty
          ? (candidates.first { $0.id == store.selected } ?? candidates.first)?.id ?? ""
          : spec["workspaceId"].text
        name = spec["title"].text.isEmpty ? String(template.prefix(24)) : spec["title"].text
        prompt = spec["prompt"].text.isEmpty ? template : spec["prompt"].text
        if !spec["schedule"]["frequency"].text.isEmpty {
          frequency = spec["schedule"]["frequency"].text
        }
        if let due = Double(job["dueAt"].text), due / 1000 > Date.now.timeIntervalSince1970 {
          date = Date(timeIntervalSince1970: due / 1000)
        }
      }
  }
  func save(_ row: ExtremeWorkspace, _ schedule: Bool) {
    var spec = job["spec"].object
    for key in [
      "source", "repo", "gitRef", "attachmentId", "fileName", "path", "sha256", "target", "output",
      "health",
    ] where spec[key] == nil { spec[key] = "" }
    var timing = spec["schedule"]?.object ?? [:]
    timing["frequency"] = .string(frequency)
    spec.merge([
      "serverId": .string(row.serverId), "workspaceId": .string(row.id), "kind": "check",
      "title": .string(name), "prompt": .string(prompt),
      "locale": .string(Workspace.interfaceLocale), "schedule": .object(timing),
    ]) { _, new in new }
    busy = true
    Task {
      defer { busy = false }
      do {
        try await store.runtime.call(
          "work_automation_save",
          [
            "spec": .object(spec), "id": job["id"],
            "revision": job["revision"] == .null ? 0 : job["revision"], "schedule": .bool(schedule),
            "policy": store.automationPolicy(row),
            "dueAt": .int(Int64(date.timeIntervalSince1970 * 1000)),
          ])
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
          .labelStyle(.iconOnly).help("刷新")
        Button("新建值守", systemImage: "plus") { editing = .object([:]) }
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
        WorkSearchField(["搜索值守任务", "搜索安全事件", "搜索通知渠道", "搜索操作记录"][tab], text: $query)
      }
      if rows.isEmpty && (!query.isEmpty || (tab < 2 && scope != "全部类型")) {
        ContentUnavailableView {
          Label("没有符合条件的记录", systemImage: "magnifyingglass")
        } actions: {
          Button("清除筛选") {
            query = ""
            scope = "全部类型"
          }
        }
      } else if rows.isEmpty {
        ContentUnavailableView(
          ["暂无值守任务", "暂无安全事件", "暂无通知渠道", "暂无操作记录"][tab], systemImage: "shield")
      } else {
        List {
          ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
            HStack {
              if tab == 0 {
                watch(row)
              } else if tab == 1 {
                incident(row)
              } else if tab == 2 {
                LabeledContent(row["name"].text, value: row["kind"].text)
              } else {
                LabeledContent(row["action"].text, value: row["detail"].text)
              }
            }.padding(.vertical, 6)
          }
        }.listStyle(.plain)
      }
    }.padding(20)
      .sheet(isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } })) {
        if let editing { WatchEditor(store: store, item: editing) }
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
    VStack(alignment: .leading) {
      Text(row["path"].text).textSelection(.enabled)
      Text(
        (store.servers.first { $0.id == row["serverId"].text }?.name ?? row["serverId"].text)
          + " · " + row["source"].text
      ).foregroundStyle(.secondary)
      if !row["issue"].text.isEmpty {
        WorkIssue(row["issue"].text).textSelection(.enabled)
      }
    }
    Spacer()
    if let task = store.chats.first(where: { $0.serverId == row["serverId"].text }) {
      Button("对话") { store.choose(task.id) }
    }
    if row["source"] != "database" { Button("编辑") { editing = row } }
    if row["enabled"].text == "1" {
      Button("暂停") { act(row, "pause") }
    } else {
      Button("重试") { act(row, "retry") }
    }
    Button("移除", role: .destructive) { removing = row }
  }
  @ViewBuilder func incident(_ row: JSON) -> some View {
    VStack(alignment: .leading) {
      Text(row["signal"].text + " · " + row["severity"].text)
      Text(row["basis"].text)
      Text(row["assessment"].text).foregroundStyle(.secondary)
    }
    Spacer()
    Menu(row["status"].text) {
      Button("确认收到") { act(row, "ack") }
      Button("静音一小时") { act(row, "mute") }
      Button("标记为误报") { act(row, "false_positive") }
      Button("关闭事件") { act(row, "closed") }
      Button("重新打开") { act(row, "open") }
    }.fixedSize()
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
struct WatchEditor: View {
  let store: Workspace
  let item: JSON
  @Environment(\.dismiss) private var dismiss
  @State private var server = ""
  @State private var path = ""
  @State private var source = "access"
  @State private var threshold = 10
  @State private var ai = false
  @State private var issue = ""
  @State private var busy = false
  @State private var confirm = false
  var body: some View {
    VStack(alignment: .leading) {
      Text(item["id"] == .null ? "新建值守" : "编辑值守").font(.title3.weight(.semibold))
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
          TextField("日志绝对路径或服务目标", text: $path)
        }.disabled(item["id"] != .null)
        Stepper("告警阈值 \(threshold)", value: $threshold, in: 1...10000)
        Toggle("允许模型分析值守事件", isOn: $ai).disabled(store.security["model"] == .null)
        if store.sessions[server] == nil { Text("请先在服务器对话中建立连接。").foregroundStyle(.secondary) }
      }.formStyle(.grouped)
      if !issue.isEmpty { WorkIssue(issue).textSelection(.enabled) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        Button("保存并开启值守") { confirm = true }.disabled(
          server.isEmpty || path.isEmpty || store.sessions[server] == nil)
      }.disabled(busy)
    }.padding(20).frame(width: 480, height: 420).interactiveDismissDisabled(busy)
      .onAppear {
        server =
          item["serverId"].text.isEmpty
          ? (store.server ?? store.servers.first)?.id ?? "" : item["serverId"].text
        path = item["path"].text
        if !item["source"].text.isEmpty { source = item["source"].text }
        threshold = Int(item["threshold"].text) ?? 10
        ai = item["ai"].flag || item["ai"].text == "1"
      }
      .alert("确认读取远程日志并开启值守？", isPresented: $confirm) {
        Button("取消", role: .cancel) {}
        Button("确认") { save() }
      } message: {
        Text(
          (store.servers.first { $0.id == server }?.name ?? "") + " · " + path
            + (ai ? "\n允许模型分析值守事件" : ""))
      }
  }
  func save() {
    let request: Args = [
      "serverId": .string(server), "path": .string(path), "source": .string(source),
      "threshold": .int(Int64(threshold)), "ai": .bool(ai),
      "mail": item["mail"] == .null ? 0 : item["mail"], "channels": item["channels"],
      "createOnly": .bool(item["id"] == .null),
    ]
    busy = true
    Task {
      defer { busy = false }
      do {
        try await store.runtime.call("security_watch", ["input": .object(request), "once": false])
        dismiss()
        try await store.counts()
      } catch { issue = error.localizedDescription }
    }
  }
}
