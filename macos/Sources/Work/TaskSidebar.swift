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
    switch destination {
    case .settings:
      openSettings(.appearance)
    case .memory:
      openSettings(.memories)
    case .permissions:
      openSettings(.permissions)
    case .mcp:
      openSettings(.mcpConnections)
    case .chat, .automation, .security:
      if page != destination { section = 0 }
      page = destination
    }
  }
  func toggleSidebar() {
    if creating || !usesTaskSidebar {
      page = .chat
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
    guard value != initial, let row = chats.first(where: { $0.id == id }) else {
      return
    }
    edit(id) { target in
      target.customTitle = !value.isEmpty
      target.title = value.isEmpty ? row.defaultTitle : value
    }
  }
  func promptRename(_ row: ExtremeWorkspace) {
    guard let window = messageWindow ?? NSApp.keyWindow else { return }
    let alert = NSAlert()
    alert.messageText = "重命名对话"
    alert.informativeText = "留空则恢复为首条消息标题。"
    let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 290, height: 24))
    field.stringValue = row.renameText
    field.placeholderString = row.defaultTitle
    field.alignment = .left
    field.baseWritingDirection = .leftToRight
    alert.accessoryView = field
    alert.addButton(withTitle: "保存")
    alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
    alert.window.initialFirstResponder = field
    perform {
      guard await alert.beginSheetModal(for: window) == .alertFirstButtonReturn else { return }
      self.renameTask(row.id, initial: row.renameText, text: field.stringValue)
    }
  }
  func forkLatest(_ row: ExtremeWorkspace) {
    guard let target = row.turns.last(where: { !$0.active }) else {
      error = "当前对话还没有已完成的轮次可供分叉。"
      return
    }
    let previous = chats.first(where: { $0.id == row.id })?.turns.prefix(while: { $0.id != target.id }) ?? []
    let all = Array(previous) + [target]
    let copies = all.map { entry -> Turn in
      var copy = entry
      copy.id = UUID().uuidString
      copy.archived = true
      if copy.active { copy.status = "interrupted" }
      return copy
    }
    let branch = ExtremeWorkspace(
      title: row.title + " · 分叉", serverId: row.serverId, turns: copies,
      database: row.database, preference: row.preference, modelChoice: row.modelChoice)
    chats.insert(branch, at: 0)
    choose(branch.id)
    save(branch.id)
    showFeedback("已创建分叉对话")
  }
  func exportMarkdown(_ row: ExtremeWorkspace) -> String {
    let header = [
      "# \(row.title.isEmpty ? "BLS Work 对话" : row.title)",
      "目标：\(servers.first(where: { $0.id == row.serverId })?.name ?? row.database?.name ?? row.serverId)",
    ]
    let body = row.turns.flatMap { turn -> [String] in
      var lines = ["## 提问\n\n" + turn.prompt]
      let answer = turn.displayAnswer.trimmingCharacters(in: .whitespacesAndNewlines)
      if !answer.isEmpty { lines.append("### 回复\n\n" + answer) }
      return lines
    }
    return (header + body).joined(separator: "\n\n---\n\n")
  }
  func showFeedback(_ text: String) {
    let nonce = UUID()
    copiedInChat = (selected, nonce)
    feedbackLabel = text
    Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(1400))
      if self?.copiedInChat?.nonce == nonce {
        self?.copiedInChat = nil
        self?.feedbackLabel = nil
      }
    }
  }
}

struct WorkSettingsMenu: View {
  let store: Workspace
  var body: some View {
    Button {
      store.openSettings()
    } label: {
      HStack(spacing: 8) {
        Label("设置", systemImage: "gearshape")
        Spacer()
        Text("⌘,").font(.caption.monospaced()).foregroundStyle(.secondary.opacity(0.75))
      }
      .padding(.horizontal, 10)
      .frame(maxWidth: .infinity, minHeight: 30, alignment: .leading)
    }
    .buttonStyle(
      WorkHoverCardButtonStyle(
        cornerRadius: 6, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
        hoverBorderOpacity: 0))
    .padding(.horizontal, 6)
    .help("设置与管理  ⌘,")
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
    let keys = store.servers.map(\.id) + store.databaseList.map { "database-" + $0["id"].text }
    let extra = Set(store.chats.map { groupKey($0) }).subtracting(keys)
    return keys + extra.sorted()
  }
  func groupKey(_ row: ExtremeWorkspace) -> String {
    row.database.map { "database-" + $0.id }
      ?? (store.servers.contains { $0.id == row.serverId } ? row.serverId : "unlinked")
  }
  func name(_ row: ExtremeWorkspace) -> String {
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
  private func matchesSidebarFilter(_ row: ExtremeWorkspace) -> Bool {
    switch store.sidebarFilter {
    case .all: return true
    case .running: return store.matches(row, filter: "执行中")
    case .attention: return store.matches(row, filter: "待关注")
    case .unread: return store.matches(row, filter: "未读")
    }
  }

  var body: some View {
    let ordered = store.chats.sorted { $0.updatedAt > $1.updatedAt }.filter(matchesSidebarFilter)
    let grouped = Dictionary(grouping: ordered.filter { !$0.pinned }, by: groupKey)
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 4) {
        Spacer(minLength: 92)
        Button("上一个对话", systemImage: "chevron.left") { store.goBack() }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
          .disabled(!store.canGoBack)
          .help("上一个对话")
        Button("下一个对话", systemImage: "chevron.right") { store.goForward() }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
          .disabled(!store.canGoForward)
          .help("下一个对话")
      }
      .foregroundStyle(.secondary)
      .padding(.horizontal, 10)
      .frame(height: 36)

      HStack(spacing: 8) {
        Text("BLS Work").font(.headline.weight(.semibold))
        Spacer()
        Menu {
          Picker("筛选对话", selection: $store.sidebarFilter) {
            ForEach(SidebarFilter.allCases) { mode in
              Text(mode.rawValue).tag(mode)
            }
          }.pickerStyle(.inline)
        } label: {
          Image(
            systemName: store.sidebarFilter == .all
              ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill"
          )
          .foregroundStyle(store.sidebarFilter == .all ? Color.secondary : Color.accentColor)
        }
        .menuStyle(.button)
        .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
        .menuIndicator(.hidden)
        .fixedSize()
        .help("筛选对话列表")
        .accessibilityLabel("筛选对话列表")
      }
      .padding(.horizontal, 12)
      .padding(.top, 2)

      // Prominent Spotlight search bar at top of sidebar
      Button {
        store.search = true
      } label: {
        HStack(spacing: 7) {
          Image(systemName: "magnifyingglass")
            .foregroundStyle(Color.accentColor)
            .font(.system(size: 12, weight: .semibold))
          Text("搜索对话、服务器…")
            .font(.callout)
            .foregroundStyle(.secondary)
            .lineLimit(1)
          Spacer(minLength: 4)
          Text("⌘K")
            .font(.caption2.monospaced())
            .foregroundStyle(.tertiary)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(RoundedRectangle(cornerRadius: 4).fill(Color.primary.opacity(0.06)))
        }
        .padding(.horizontal, 10)
        .frame(height: 30)
      }
      .buttonStyle(
        WorkHoverCardButtonStyle(
          cornerRadius: 8, fillOpacity: 0.04, hoverFillOpacity: 0.075, borderOpacity: 0.10,
          hoverBorderOpacity: 0.22))
      .padding(.horizontal, 10)
      .help("全局搜索对话、服务器与设置  ⌘K")
      .accessibilityIdentifier("work.sidebarSearch")

      VStack(alignment: .leading, spacing: 2) {
        Button {
          store.creating = true
        } label: {
          Label("新聊天", systemImage: "square.and.pencil")
            .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
            .padding(.horizontal, 8)
        }
        .buttonStyle(
          WorkHoverCardButtonStyle(
            cornerRadius: 6, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
            hoverBorderOpacity: 0))
        .help("新聊天  ⌘N")
        .accessibilityIdentifier("work.newChat")
        ForEach([Destination.automation, .security]) { page in
          let count = page == .automation ? store.jobs.count : store.security["watches"].list.count
          Button {
            store.navigate(page)
          } label: {
            HStack {
              Label(page.rawValue, systemImage: page.symbol)
              Spacer()
              if count > 0 {
                Text(String(count))
                  .font(.caption)
                  .monospacedDigit()
                  .foregroundStyle(.secondary)
              }
            }
            .padding(.horizontal, 8)
            .frame(minHeight: 28)
          }
          .buttonStyle(
            WorkHoverCardButtonStyle(
              cornerRadius: 6, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
              hoverBorderOpacity: 0, selected: store.page == page))
          .accessibilityAddTraits(store.page == page ? .isSelected : [])
        }
      }.padding(.horizontal, 6)

      if store.sidebarFilter != .all {
        HStack {
          Text("已筛选 · \(store.sidebarFilter.rawValue)")
            .font(.caption)
            .foregroundStyle(.secondary)
          Spacer()
          Button("查看全部") { store.sidebarFilter = .all }
            .buttonStyle(.link)
            .font(.caption)
        }
        .padding(.horizontal, 14)
      }

      if blocked {
        HStack(alignment: .top) {
          Text("这条对话里还有任务在运行或等确认：先处理它（或点停止），再删除对话。").font(.callout)
          Button("关闭提示", systemImage: "xmark") { store.blockedDelete = nil }.labelStyle(.iconOnly)
            .buttonStyle(.borderless).help("关闭提示")
        }.padding(8)
      }
      List(selection: taskSelection) {
        let pins = ordered.filter(\.pinned)
        if !pins.isEmpty {
          Section(isExpanded: expanded($hidePins)) {
            ForEach(pins) { item($0) }
          } header: {
            Text("置顶").font(.caption.weight(.medium)).foregroundStyle(.secondary)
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
          Text("最近").font(.caption.weight(.medium)).foregroundStyle(.secondary)
        }
      }.listStyle(.sidebar).scrollContentBackground(.hidden)
        .accessibilityLabel("会话列表")
        .overlay {
          if ordered.isEmpty {
            if store.sidebarFilter != .all {
              VStack(spacing: 8) {
                Text("当前筛选下没有对话").font(.callout).foregroundStyle(.secondary)
                Button("查看全部") { store.sidebarFilter = .all }
              }
              .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if store.chats.isEmpty {
              ContentUnavailableView(
                "暂无历史对话",
                systemImage: "bubble.left.and.bubble.right",
                description: Text("点击上方「新聊天」开始")
              )
              .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
        }
        .onKeyPress(.return, phases: .down) { event in
          guard event.modifiers.isEmpty, let row = focusedTask else { return .ignored }
          rename(row)
          return .handled
        }
        .onKeyPress(.delete, phases: .down) { event in
          guard event.modifiers == .command, let row = focusedTask else {
            return .ignored
          }
          store.remove([row])
          return .handled
        }
      Divider().padding(.horizontal, 10)
      WorkSettingsMenu(store: store)
    }
      .padding(.top, 4)
      .padding(.bottom, 8)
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
      } else if key != "unlinked" {
        let action = row.database != nil ? "在此数据库新建任务" : "在此服务器新建任务"
        Button(action, systemImage: "plus") { store.newHere(row) }
          .buttonStyle(WorkHoverIconButtonStyle(width: 20, height: 20, cornerRadius: 5))
          .labelStyle(.iconOnly)
          .help(action)
      }
    }
  }
  func rename(_ row: ExtremeWorkspace) {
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
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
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
          Menu {
            actions(row)
          } label: {
            Image(systemName: "ellipsis")
              .foregroundStyle(.secondary)
          }
          .menuStyle(.button)
          .buttonStyle(WorkHoverIconButtonStyle(width: 22, height: 22))
          .menuIndicator(.hidden)
          .fixedSize()
          .help("会话操作")
          .accessibilityLabel("会话操作")
        }
      }.tag(row.id)
        .frame(minHeight: 28)
        .contentShape(Rectangle())
        .onHover { inside in
          hovered = inside ? row.id : (hovered == row.id ? nil : hovered)
        }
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
    Button(row.pinned ? "取消置顶" : "置顶对话", systemImage: row.pinned ? "pin.slash" : "pin") {
      store.edit(row.id) { $0.pinned.toggle() }
    }
    Button("重命名", systemImage: "pencil") { rename(row) }
    Button("复制任务名称", systemImage: "doc.on.doc") {
      copyText(row.title)
      store.showFeedback("已复制")
    }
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
    if row.current?.status == "interrupted", sessions[row.serverId] == nil, row.database == nil {
      return "连接中断"
    }
    return nil
  }
}
