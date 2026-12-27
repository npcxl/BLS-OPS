import Sparkle
import SwiftUI
import UserNotifications

@MainActor final class Updates {
  private var updater: SPUStandardUpdaterController?
  init() {
    let info = Bundle.main.infoDictionary
    if let url = info?["SUFeedURL"] as? String, url.hasPrefix("https://"),
      let key = info?["SUPublicEDKey"] as? String, !key.isEmpty
    {
      updater = SPUStandardUpdaterController(
        startingUpdater: true, updaterDelegate: nil, userDriverDelegate: nil)
    }
  }
  var configured: Bool { updater != nil }
  func check() { updater?.checkForUpdates(nil) }
}
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, UNUserNotificationCenterDelegate {
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    guard let id = response.notification.request.content.userInfo["workspace"] as? String else {
      return
    }
    await MainActor.run {
      guard let workspace, workspace.chats.contains(where: { $0.id == id }), !workspace.locked
      else { return }
      workspace.choose(id)
      NSApp.activate()
      NSApp.windows.first(where: { $0.identifier?.rawValue == "work" })?.makeKeyAndOrderFront(nil)
    }
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions { [.banner, .sound] }
  let workMenu = WorkMenu()
  weak var workspace: Workspace?
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    guard let workspace, workspace.ready else { return .terminateNow }
    if let editor = workspace.remoteEditor {
      if editor.saving { return .terminateCancel }
      if editor.dirty {
        let alert = NSAlert()
        alert.messageText = "远程文件有未保存的修改"
        alert.informativeText = "退出会放弃对「" + editor.name + "」的修改。"
        alert.addButton(withTitle: "继续编辑")
        alert.addButton(withTitle: "放弃修改并退出").hasDestructiveAction = true
        guard alert.runModal() == .alertSecondButtonReturn else { return .terminateCancel }
      }
    }
    Task {
      await workspace.shutdown()
      sender.reply(toApplicationShouldTerminate: true)
    }
    return .terminateLater
  }
}
@main struct BLSWorkApp: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) var delegate
  @State private var store = Workspace()
  private let updates = Updates()
  @AppStorage("appearance") var appearance = "system"
  var body: some Scene {
    Window("BLS Work", id: "work") {
      WorkWindow(store: store, updates: updates)
        .preferredColorScheme(
          appearance == "system" ? nil : (appearance == "dark" ? .dark : .light)
        )
        .frame(minWidth: 920, minHeight: 600)
        .task {
          applyWorkAppearance(appearance)
          delegate.workspace = store
          delegate.workMenu.bind(store)
          if store.canNotify { UNUserNotificationCenter.current().delegate = delegate }
          await store.boot()
        }
        .onChange(of: appearance) { _, value in
          applyWorkAppearance(value)
        }
    }
    .defaultSize(width: 1310, height: 820)
    .windowToolbarStyle(.unifiedCompact)
    .commands {
      CommandGroup(after: .appInfo) {
        Button("检查更新…") { updates.check() }.disabled(!updates.configured)
      }
      CommandGroup(replacing: .appSettings) {
        Button("设置…") { store.openSettings() }.keyboardShortcut(",", modifiers: .command)
          .disabled(!store.ready)
      }
      CommandGroup(replacing: .newItem) {
        Button("新聊天") { store.creating = true }.keyboardShortcut("n").disabled(!store.ready)
        Button(store.sidebar ? "收起侧栏" : "展开会话列表") { store.toggleSidebar() }
          .keyboardShortcut("s", modifiers: [.command, .control]).disabled(!store.ready)
      }
    }
    Settings {
      SettingsModalView(store: store, updates: updates, inScene: true)
        .preferredColorScheme(
          appearance == "system" ? nil : (appearance == "dark" ? .dark : .light))
    }
  }
}
/// Validate commands against the window and its current conversation at action time.
struct WorkCommandState: Equatable {
  let store: Workspace
  let available, hasChat, pinned: Bool
  @MainActor init(_ workspace: Workspace) {
    store = workspace
    available =
      workspace.ready && !workspace.creating && !workspace.search && !workspace.history
      && !workspace.taskTools && !workspace.importingHistory && !workspace.settingsOpen
      && workspace.review == nil && workspace.composeReview == nil
    hasChat = workspace.chat != nil
    pinned = workspace.windowPinned
  }
  static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.store === rhs.store && lhs.available == rhs.available && lhs.hasChat == rhs.hasChat
      && lhs.pinned == rhs.pinned
  }
}
extension Workspace {
  func togglePinnedWindow() {
    guard let window = NSApp.keyWindow, window.attachedSheet == nil, window.sheetParent == nil
    else { return }
    windowPinned.toggle()
    window.level = windowPinned ? .floating : .normal
  }
  func toggleInspector() {
    inspectorExpanded = false
    if inspector { inspector = false } else { selectPane(activePane) }
  }
}
@MainActor func applyWorkAppearance(_ mode: String) {
  let target: NSAppearance? =
    mode == "dark"
    ? NSAppearance(named: .darkAqua)
    : (mode == "light" ? NSAppearance(named: .aqua) : nil)
  if NSApp?.appearance != target {
    NSApp?.appearance = target
  }
  for window in NSApp?.windows ?? [] where window.appearance != target {
    window.appearance = target
  }
}

struct Glass: NSViewRepresentable {
  let store: Workspace
  @AppStorage("appearance") private var appearance = "system"
  final class Coordinator {
    var lastAppearance: String?
  }
  func makeCoordinator() -> Coordinator { Coordinator() }
  func makeNSView(context: Context) -> NSVisualEffectView {
    let v = NSVisualEffectView()
    v.material = .sidebar
    v.blendingMode = .behindWindow
    v.state = .followsWindowActiveState
    return v
  }
  func updateNSView(_ view: NSVisualEffectView, context: Context) {
    let current = appearance
    let changed = context.coordinator.lastAppearance != current
    context.coordinator.lastAppearance = current
    DispatchQueue.main.async {
      if let w = view.window {
        store.messageWindow = w
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.titlebarSeparatorStyle = .none
        w.isMovableByWindowBackground = true
        if changed || current != "system" {
          let target: NSAppearance? =
            current == "dark"
            ? NSAppearance(named: .darkAqua)
            : (current == "light" ? NSAppearance(named: .aqua) : nil)
          if w.appearance != target { w.appearance = target }
        }
        if w.attachedSheet == nil, w.sheetParent == nil {
          let targetLevel: NSWindow.Level = store.windowPinned ? .floating : .normal
          if w.level != targetLevel { w.level = targetLevel }
        }
      }
    }
  }
}

struct WorkWindow: View {
  @Bindable var store: Workspace
  var updates: Updates? = nil
  private var sidebarControl: some ToolbarContent {
    ToolbarItemGroup(placement: .navigation) {
      let name = store.usesTaskSidebar ? (store.sidebar ? "收起会话列表" : "展开会话列表") : "返回对话"
      Button(name, systemImage: store.usesTaskSidebar ? "sidebar.left" : "chevron.left") {
        store.toggleSidebar()
      }.labelStyle(.iconOnly).help(name)
      if store.usesTaskSidebar && !store.sidebar {
        Button("上一个对话", systemImage: "chevron.left") { store.goBack() }
          .labelStyle(.iconOnly).disabled(!store.canGoBack).help("上一个对话")
        Button("下一个对话", systemImage: "chevron.right") { store.goForward() }
          .labelStyle(.iconOnly).disabled(!store.canGoForward).help("下一个对话")
        Button {
          store.search = true
        } label: {
          Label("全局搜索", systemImage: "magnifyingglass")
        }
        .help("全局搜索  ⌘K")
        Button("新聊天", systemImage: "square.and.pencil") { store.creating = true }
          .labelStyle(.iconOnly).help("新聊天  ⌘N")
      }
    }
  }
  var body: some View {
    HStack(spacing: 0) {
      if store.ready {
        if store.creating {
          NewChat(store: store)
        } else {
          if store.usesTaskSidebar {
            if store.sidebar { TaskSidebar(store: store).frame(width: WorkLayout.sidebar) }
          } else {
            ManagementSections(store: store).frame(width: WorkLayout.sidebar)
          }
          HStack(spacing: 0) {
            if store.page == .chat {
              WorkPanes(store: store)
            } else {
              Management(store: store).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
          .background(
            Color(nsColor: store.page == .chat ? .textBackgroundColor : .windowBackgroundColor))
          .clipShape(RoundedRectangle(cornerRadius: 12))
          .overlay(
            RoundedRectangle(cornerRadius: 12)
              .stroke(Color.primary.opacity(0.08), lineWidth: 1)
          )
          .padding(.top, 6)
          .padding(.leading, store.sidebar ? 0 : 2)
          .padding(.trailing, 6)
          .padding(.bottom, 6)
        }
      } else if store.locked {
        Button("使用 Touch ID 解锁", systemImage: "touchid") { Task { await store.boot() } }
      } else if store.failedToStart {
        Button("重新打开工作区") { Task { await store.boot() } }
      } else {
        ProgressView("正在打开本地工作区…")
      }
    }
    .ignoresSafeArea(.container, edges: .top)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(Glass(store: store).ignoresSafeArea())
    .onChange(of: store.page) { _, _ in store.section = 0 }
    .onChange(of: store.selected) { _, _ in
      store.blockedDelete = nil
      store.gitSuggestion = nil
      store.schedulePreview = nil
      store.preferenceReview = nil
    }
    .toolbar {
      if !store.creating && store.ready {
        sidebarControl
      }
    }
    .sheet(isPresented: $store.settingsOpen, onDismiss: {
      if case .memory = store.pendingSurface { store.pendingSurface = nil }
    }) {
      SettingsModalView(store: store, updates: updates)
    }
    .sheet(item: $store.preferenceReview) { review in
      WorkPreferenceReview(store: store, review: review)
    }
    .sheet(item: $store.gitSuggestion) { hint in
      GitSettings(store: store, suggestion: hint).frame(width: 510, height: 390)
    }
    .sheet(item: $store.schedulePreview) { preview in
      AutomationEditor(store: store, job: preview.job, template: preview.text, request: preview)
    }
    .sheet(isPresented: $store.history) { HistoryPanel(store: store) }
    .sheet(isPresented: $store.search) { SearchView(store: store) }
    .sheet(isPresented: $store.importingHistory) { LegacyHistoryView(store: store) }
    .sheet(item: $store.remoteEditor) { editor in
      RemoteEditorSheet(store: store, editor: editor)
    }
    .sheet(isPresented: $store.taskTools) { WorkTaskCenter(store: store) }
    .alert(
      "操作未完成",
      isPresented: Binding(get: { store.error != nil }, set: { if !$0 { store.error = nil } })
    ) {
      Button("好") { store.error = nil }
    } message: {
      Text(store.error ?? "")
    }
  }
}
struct SearchView: View {
  @Bindable var store: Workspace
  @State var query = ""
  @State var focus = false
  @State private var selection = 0

  private enum SearchResultKind {
    case chat(ExtremeWorkspace)
    case server(Server)
    case database(JSON)
    case page(Destination)
    case setting(SettingsCategory)
  }

  private struct SearchItem: Identifiable {
    let id: String
    let title: String
    let subtitle: String
    let symbol: String
    let kind: SearchResultKind
  }

  private var results: [SearchItem] {
    var list = [SearchItem]()
    for row in store.chats where matches(row.title)
      || row.turns.contains(where: { matches($0.prompt) || matches($0.answer) })
    {
      let host = store.servers.first(where: { $0.id == row.serverId })?.name ?? row.database?.name ?? ""
      list.append(
        SearchItem(
          id: "chat:" + row.id, title: row.title.isEmpty ? "新任务" : row.title,
          subtitle: host.isEmpty ? "对话" : host, symbol: "bubble.left", kind: .chat(row)))
    }
    for s in store.servers where matches(s.name) || matches(s.host) || matches(s.username) {
      list.append(
        SearchItem(
          id: "srv:" + s.id, title: s.name, subtitle: "\(s.username)@\(s.host):\(s.port)",
          symbol: "server.rack", kind: .server(s)))
    }
    for db in store.databaseList
    where matches(db["name"].text) || matches(db["engine"].text) {
      list.append(
        SearchItem(
          id: "db:" + db["id"].text, title: db["name"].text,
          subtitle: db["engine"].text.uppercased(), symbol: "cylinder", kind: .database(db)))
    }
    for p in [Destination.automation, .security] where matches(p.rawValue) {
      list.append(
        SearchItem(
          id: "page:" + p.rawValue, title: p.rawValue, subtitle: "运维管理", symbol: p.symbol,
          kind: .page(p)))
    }
    if !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      for cat in SettingsCategory.allCases where cat.matches(query) {
        list.append(
          SearchItem(
            id: "set:" + cat.rawValue, title: cat.rawValue, subtitle: "设置", symbol: cat.symbol,
            kind: .setting(cat)))
      }
    }
    return list
  }

  private func activate(_ item: SearchItem) {
    store.search = false
    switch item.kind {
    case .chat(let row): store.choose(row.id)
    case .server(let s): store.openHere(s)
    case .database(let db): store.newDatabaseChat(db)
    case .page(let p): store.navigate(p)
    case .setting(let cat): store.openSettings(cat)
    }
  }

  var body: some View {
    let items = results
    VStack(spacing: 10) {
      WorkSearchField(
        "搜索对话、服务器、数据库和设置…", text: $query, focus: $focus,
        submit: {
          if items.indices.contains(selection) { activate(items[selection]) }
        },
        move: { delta in
          if !items.isEmpty { selection = (selection + delta + items.count) % items.count }
        },
        cancel: { store.search = false }
      )
      .controlSize(.large)
      .onAppear { focus = true }
      .onChange(of: query) { _, _ in selection = 0 }

      ScrollViewReader { proxy in
        List(selection: Binding<String?>(
          get: { items.indices.contains(selection) ? items[selection].id : nil },
          set: { id in
            if let id, let i = items.firstIndex(where: { $0.id == id }) {
              selection = i
              activate(items[i])
            }
          }
        )) {
          ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
            Button {
              activate(item)
            } label: {
              HStack(spacing: 10) {
                Image(systemName: item.symbol)
                  .foregroundStyle(.secondary)
                  .frame(width: 18)
                Text(item.title).lineLimit(1)
                Spacer()
                Text(item.subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
              }
              .padding(.vertical, 3)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .tag(item.id)
            .id(item.id)
            .onHover { if $0 { selection = index } }
          }
        }
        .listStyle(.inset)
        .onChange(of: selection) { _, i in
          if items.indices.contains(i) { proxy.scrollTo(items[i].id) }
        }
        .overlay {
          if items.isEmpty {
            Group {
              if query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                ContentUnavailableView("暂无可搜索内容", systemImage: "magnifyingglass")
              } else {
                ContentUnavailableView.search(text: query)
              }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
          }
        }
      }
      HStack {
        Text("↑↓ 选择 · ↩ 打开 · Esc 关闭").font(.caption).foregroundStyle(.secondary)
        Spacer()
        Button("完成") { store.search = false }.keyboardShortcut(.cancelAction)
      }
    }
    .padding(16)
    .frame(width: 540, height: 400)
  }
  func matches(_ s: String) -> Bool { query.isEmpty || s.localizedCaseInsensitiveContains(query) }
}
