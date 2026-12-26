import SwiftUI

extension ExtremeWorkspace {
  static func automaticTitle(_ text: String) -> String {
    let first =
      text.trimmingCharacters(in: .whitespacesAndNewlines).components(separatedBy: .newlines).first
      ?? ""
    return first.isEmpty ? "新任务" : first
  }
  var defaultTitle: String { Self.automaticTitle(turns.first?.prompt ?? "") }
  var renameText: String {
    customTitle != true && turns.isEmpty && ["新任务", "新聊天"].contains(title) ? "" : title
  }
}

extension Workspace {
  var usesTaskSidebar: Bool { [.chat, .security, .automation].contains(page) }
  func navigate(_ destination: Destination) {
    creating = false
    if page != destination { section = 0 }
    page = destination
  }
  func toggleSidebar() {
    if creating || !usesTaskSidebar {
      navigate(.chat)
      sidebar = true
    } else {
      sidebar.toggle()
    }
  }
  func deletionBlocked(_ row: ExtremeWorkspace) -> Bool {
    row.current?.active == true || loading.contains(row.id) || uploading.contains(row.id)
  }
  func renameTask(_ id: String, initial: String, text: String) {
    let value = String(text.prefix(80)).trimmingCharacters(in: .whitespacesAndNewlines)
    guard value != initial, let row = chats.first(where: { $0.id == id }), !row.isDemo else {
      return
    }
    edit(id) { target in
      target.customTitle = !value.isEmpty
      target.title = value.isEmpty ? row.defaultTitle : value
    }
  }
}

struct WorkSettingsMenu: View {
  let store: Workspace
  var body: some View {
    Menu {
      Button("设置", systemImage: "gearshape") { store.navigate(.settings) }
      ForEach([Destination.memory, .permissions, .mcp, .automation, .security]) { p in
        Button(p.rawValue, systemImage: p.symbol) { store.navigate(p) }
      }
      Divider()
      Button("导入旧版 Work 对话…", systemImage: "square.and.arrow.down") {
        store.importingHistory = true
      }
      Button("体验对话演示", systemImage: "play.circle") { store.startDemo() }
      Button("体验服务卡片", systemImage: "server.rack") { store.startServiceDemo() }
      if store.page != .chat {
        Button("返回对话", systemImage: "chevron.left") { store.navigate(.chat) }
      }
    } label: {
      Label("设置", systemImage: "gearshape")
    }.menuStyle(.borderlessButton).frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 10).frame(minHeight: 28).help("设置与管理")
      .accessibilityIdentifier("work.settings")
  }
}

struct TaskSidebar: View {
  @Bindable var store: Workspace
  @State private var editing: String?
  @State private var initial = ""
  @State private var title = ""
  @AppStorage("work.foldedGroups") private var folded = Data()
  @AppStorage("work.foldedTasks") private var hideTasks = false
  @AppStorage("work.foldedPins") private var hidePins = false
  @FocusState private var editFocus: String?
  @State private var hovered: String?
  var saved: Set<String> { (try? JSONDecoder().decode(Set<String>.self, from: folded)) ?? [] }
  var groups: [String] {
    var keys = store.servers.map(\.id) + store.databaseList.map { "database-" + $0["id"].text }
    keys.insert("local-walkthrough", at: 0)
    let extra = Set(store.chats.map { groupKey($0) }).subtracting(keys)
    return keys + extra.sorted()
  }
  func groupKey(_ row: ExtremeWorkspace) -> String {
    row.isDemo
      ? "local-walkthrough"
      : row.database.map { "database-" + $0.id }
        ?? (store.servers.contains { $0.id == row.serverId } ? row.serverId : "unlinked")
  }
  func name(_ row: ExtremeWorkspace) -> String {
    if row.isDemo { return "本地演示" }
    if let db = row.database { return db.name }
    guard let s = store.servers.first(where: { $0.id == row.serverId }) else { return "未关联服务器" }
    return store.servers.filter { $0.name == s.name }.count > 1 ? s.name + " · " + s.host : s.name
  }
  func open(_ key: String) -> Binding<Bool> {
    Binding(
      get: { !saved.contains(key) },
      set: { value in
        var set = saved
        if value { set.remove(key) } else { set.insert(key) }
        folded = (try? JSONEncoder().encode(set)) ?? Data()
      })
  }
  var blocked: Bool {
    guard let row = store.chats.first(where: { $0.id == store.blockedDelete }) else { return false }
    return store.deletionBlocked(row)
  }
  var body: some View {
    let ordered = store.chats.sorted { $0.updatedAt > $1.updatedAt }
    let grouped = Dictionary(grouping: ordered.filter { !$0.pinned }, by: groupKey)
    VStack(alignment: .leading) {
      VStack(alignment: .leading) {
        Button {
          store.creating = true
        } label: {
          Label("新聊天", systemImage: "square.and.pencil").frame(
            maxWidth: .infinity, alignment: .leading
          )
          .contentShape(Rectangle())
        }.controlSize(.large).help("新聊天  ⌘N").accessibilityIdentifier("work.newChat")
        ForEach([Destination.automation, .security]) { page in
          Button {
            store.navigate(page)
          } label: {
            HStack {
              Label(page.rawValue, systemImage: page.symbol)
              Spacer()
              if store.page == page { Image(systemName: "checkmark").accessibilityHidden(true) }
              Text(
                String(
                  page == .automation ? store.jobs.count : store.security["watches"].list.count)
              )
              .monospacedDigit()
            }.frame(minHeight: 28).contentShape(Rectangle())
          }.buttonStyle(.plain).accessibilityAddTraits(store.page == page ? .isSelected : [])
        }
      }.padding(.horizontal, 10)
      if blocked {
        HStack(alignment: .top) {
          Text("这条对话里还有任务在运行或等确认：先处理它（或点停止），再删除对话。").font(.callout)
          Button("关闭提示", systemImage: "xmark") { store.blockedDelete = nil }.labelStyle(.iconOnly)
            .buttonStyle(.borderless).help("关闭提示")
        }.padding(6)
      }
      List(selection: taskSelection) {
        let pins = ordered.filter(\.pinned)
        if !pins.isEmpty {
          Section(isExpanded: expanded($hidePins)) {
            ForEach(pins) { item($0) }
          } header: {
            Text("置顶").font(.body).foregroundStyle(.primary)
          }
        }
        Section(isExpanded: expanded($hideTasks)) {
          ForEach(groups, id: \.self) { key in
            let rows = grouped[key] ?? []
            if let first = rows.first {
              DisclosureGroup(isExpanded: open(key)) {
                ForEach(rows) { item($0) }
              } label: {
                header(key, first)
              }
            }
          }
        } header: {
          Text("任务").font(.body).foregroundStyle(.primary)
        }
      }.listStyle(.sidebar).scrollContentBackground(.hidden)
        .accessibilityLabel("会话列表")
        .onKeyPress(.return, phases: .down) { event in
          guard event.modifiers.isEmpty, let row = focusedTask, !row.isDemo else { return .ignored }
          rename(row)
          return .handled
        }
        .onKeyPress(.delete, phases: .down) { event in
          guard event.modifiers == .command, let row = focusedTask, !row.isDemo else {
            return .ignored
          }
          store.remove([row])
          return .handled
        }
      WorkSettingsMenu(store: store)
    }.padding(.vertical, 10)
      .onChange(of: blocked) { _, b in if !b { store.blockedDelete = nil } }
      .onChange(of: store.selected) { _, _ in
        if let row = store.chat {
          let group = open(groupKey(row))
          if !group.wrappedValue { group.wrappedValue = true }
        }
      }.onChange(of: editFocus) { last, current in if let last, current == nil { commit(last) } }
  }
  private var focusedTask: ExtremeWorkspace? {
    guard editing == nil, store.page == .chat,
      let row = store.chat,
      row.pinned ? !hidePins : (!hideTasks && open(groupKey(row)).wrappedValue)
    else { return nil }
    return row
  }
  private var taskSelection: Binding<String?> {
    Binding(
      get: { focusedTask?.id },
      set: { id in
        guard let id, editing == nil, let row = store.chats.first(where: { $0.id == id }) else {
          return
        }
        if store.page != .chat || store.selected != id || store.matches(row, filter: "待关注") {
          store.choose(id)
          store.creating = false
        }
      })
  }
  private func expanded(_ hidden: Binding<Bool>) -> Binding<Bool> {
    Binding(get: { !hidden.wrappedValue }, set: { hidden.wrappedValue = !$0 })
  }
  func header(_ key: String, _ row: ExtremeWorkspace) -> some View {
    let expanded = open(key)
    return HStack {
      Label(name(row), systemImage: row.database != nil ? "cylinder" : "folder")
        .lineLimit(1).truncationMode(.middle).help(name(row))
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        .onTapGesture { expanded.wrappedValue.toggle() }
      if store.connecting.contains(row.serverId) {
        ProgressView().controlSize(.small).accessibilityLabel("连接中")
      } else if !row.isDemo && key != "unlinked" {
        let action = row.database != nil ? "在此数据库新建任务" : "在此服务器新建任务"
        Button(action, systemImage: "plus") { store.newHere(row) }
          .buttonStyle(.borderless).labelStyle(.iconOnly).help(action).frame(
            minWidth: 20, minHeight: 20)
      }
    }
  }
  func rename(_ row: ExtremeWorkspace) {
    guard !row.isDemo else { return }
    initial = row.renameText
    title = initial
    editing = row.id
    Task {
      await Task.yield()
      editFocus = row.id
    }
  }
  func commit(_ id: String) {
    guard editing == id else { return }
    editing = nil
    store.renameTask(id, initial: initial, text: title)
  }
  @ViewBuilder func item(_ row: ExtremeWorkspace) -> some View {
    if editing == row.id {
      TextField("输入对话名称（留空恢复默认）", text: $title)
        .focused($editFocus, equals: row.id).onSubmit { commit(row.id) }
        .onExitCommand {
          editing = nil
          editFocus = nil
        }
        .onChange(of: title) { _, t in if t.count > 80 { title = String(t.prefix(80)) } }
        .frame(minHeight: 34)
    } else {
      HStack {
        if row.pinned { Image(systemName: "pin").imageScale(.small).accessibilityLabel("置顶") }
        Text(row.title.isEmpty ? "新任务" : row.title).lineLimit(1)
        Spacer(minLength: 2)
        if let label = store.taskAttention(row) {
          Text(label).font(.callout).fixedSize()
        } else if store.matches(row, filter: "执行中") {
          ProgressView().controlSize(.small).accessibilityLabel("运行中")
        } else if store.unread.contains(row.id) {
          Image(systemName: "circle.fill").imageScale(.small).accessibilityLabel("有新结果")
        }
        if hovered == row.id {
          Menu("会话操作", systemImage: "ellipsis") { actions(row) }
            .menuStyle(.borderlessButton)
            .labelStyle(.iconOnly).frame(minWidth: 22, minHeight: 22).help("会话操作")
        }
      }.tag(row.id)
        .frame(minHeight: 28)
        .contentShape(Rectangle()).onHover { hovered = $0 ? row.id : nil }
        .simultaneousGesture(TapGesture(count: 2).onEnded { rename(row) })
        .help(
          [
            row.title, name(row), store.taskAttention(row) ?? row.current?.statusTitle,
            row.current?.answer.prefix(150).description,
          ].compactMap { $0 }.joined(separator: "\n")
        )
        .contextMenu { actions(row) }
    }
  }
  @ViewBuilder func actions(_ row: ExtremeWorkspace) -> some View {
    if row.isDemo {
      Button("退出演示") { store.exitDemo() }
    } else {
      Button(row.pinned ? "取消置顶" : "置顶对话", systemImage: row.pinned ? "pin.slash" : "pin") {
        store.edit(row.id) { $0.pinned.toggle() }
      }
      Button("重命名", systemImage: "pencil") { rename(row) }
      Button("复制任务名称", systemImage: "doc.on.doc") { copyText(row.title) }
      Divider()
      if groupKey(row) != "unlinked" {
        Button(
          row.database == nil ? "在此服务器新建任务" : "在此数据库新建任务", systemImage: "plus.square.on.square"
        ) { store.newHere(row) }
      }
      if row.database == nil {
        Button("查看历史与产物", systemImage: "clock.arrow.circlepath") {
          store.choose(row.id)
          store.history = true
        }
      }
      if row.id == store.selected {
        Divider()
        if row.database == nil {
          Menu("输出偏好", systemImage: "doc.text") {
            Picker(
              "输出偏好",
              selection: Binding(
                get: {
                  let value = row.preference ?? "自动"
                  return ["自动", "简洁结论", "详细说明", "结构化结果"].first { $0.hasPrefix(value) } ?? value
                }, set: { value in store.edit(row.id) { $0.preference = value } })
            ) {
              ForEach(["自动", "简洁结论", "详细说明", "结构化结果"], id: \.self) { Text($0).tag($0) }
            }.pickerStyle(.inline)
          }
        }
        if !row.turns.isEmpty || !row.draft.isEmpty || store.uploads[row.id] != nil
          || store.media[row.id]?.isEmpty == false
        {
          Button("清空对话与附件", systemImage: "xmark") { store.remove([row], clearOnly: true) }
        }
      }
      Divider()
      Button("删除对话", systemImage: "trash", role: .destructive) { store.remove([row]) }
    }
  }
}

extension Workspace {
  func newHere(_ row: ExtremeWorkspace) {
    if let target = row.database {
      guard let profile = databaseList.first(where: { $0["id"].text == target.id }) else {
        error = "该数据库连接已不存在。"
        return
      }
      newDatabaseChat(profile)
    } else if let server = servers.first(where: { $0.id == row.serverId }) {
      openHere(server)
    }
  }
}

extension Workspace {
  func taskAttention(_ row: ExtremeWorkspace) -> String? {
    if row.current?.status == "waiting" {
      return snapshots[row.current?.id ?? ""]?.pendingQuestion != nil ? "待补充" : "待确认"
    }
    if row.queue.contains(where: { $0.error != nil }) { return "发送失败" }
    if row.current?.status == "failed" { return "失败" }
    if row.current?.status == "interrupted", sessions[row.serverId] == nil, row.database == nil,
      !row.isDemo
    {
      return "连接中断"
    }
    return nil
  }
}
