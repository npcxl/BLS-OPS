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
      WorkWindow(store: store)
        .preferredColorScheme(
          appearance == "system" ? nil : (appearance == "dark" ? .dark : .light)
        )
        .frame(minWidth: 920, minHeight: 600)
        .task {
          delegate.workspace = store
          delegate.workMenu.bind(store)
          if store.canNotify { UNUserNotificationCenter.current().delegate = delegate }
          await store.boot()
        }
    }
    .defaultSize(width: 1310, height: 820)
    .windowToolbarStyle(.unifiedCompact)
    .commands {
      CommandGroup(after: .appInfo) {
        Button("检查更新…") { updates.check() }.disabled(!updates.configured)
      }
      CommandGroup(replacing: .newItem) {
        Button("新聊天") { store.creating = true }.keyboardShortcut("n").disabled(!store.ready)
        Button(store.sidebar ? "收起侧栏" : "展开会话列表") { store.toggleSidebar() }
          .keyboardShortcut("s", modifiers: [.command, .control]).disabled(!store.ready)
      }
    }
    Settings {
      SettingsView(store: store).frame(width: 590, height: 470)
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
      && !workspace.taskTools && !workspace.importingHistory && workspace.review == nil
      && workspace.composeReview == nil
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
private struct WorkAppearanceOptions: View {
  var body: some View {
    Text("跟随系统").tag("system")
    Text("浅色").tag("light")
    Text("深色").tag("dark")
  }
}
private struct WorkLanguageOptions: View {
  var body: some View {
    Text("跟随界面").tag("auto")
    Text("中文").tag("zh")
    Text("English").tag("en")
  }
}

struct Glass: NSViewRepresentable {
  let store: Workspace
  func makeNSView(context: Context) -> NSVisualEffectView {
    let v = NSVisualEffectView()
    v.material = .sidebar
    v.blendingMode = .behindWindow
    v.state = .followsWindowActiveState
    return v
  }
  func updateNSView(_ view: NSVisualEffectView, context: Context) {
    DispatchQueue.main.async {
      if let w = view.window {
        store.messageWindow = w
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.titlebarSeparatorStyle = .none
        w.isMovableByWindowBackground = true
      }
    }
  }
}
struct WorkWindow: View {
  @Bindable var store: Workspace
  @AppStorage("appearance") private var appearance = "system"
  @AppStorage("replyLanguage") private var language = "auto"
  private var sidebarControl: some ToolbarContent {
    ToolbarItem(placement: .navigation) {
      let name = store.usesTaskSidebar ? (store.sidebar ? "收起会话列表" : "展开会话列表") : "返回对话"
      Button(name, systemImage: store.usesTaskSidebar ? "sidebar.left" : "chevron.left") {
        store.toggleSidebar()
      }.labelStyle(.iconOnly).help(name)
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
        }
      } else if store.locked {
        Button("使用 Touch ID 解锁", systemImage: "touchid") { Task { await store.boot() } }
      } else if store.failedToStart {
        Button("重新打开工作区") { Task { await store.boot() } }
      } else {
        ProgressView("正在打开本地工作区…")
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(Glass(store: store).ignoresSafeArea())
    .onChange(of: store.page) { _, _ in store.section = 0 }
    .onChange(of: store.selected) { _, _ in store.blockedDelete = nil }
    .toolbar {
      if !store.creating && store.ready {
        sidebarControl
      }
      ToolbarItem(placement: .principal) { Spacer() }
      ToolbarItemGroup(placement: .primaryAction) {
        Button("全局搜索", systemImage: "magnifyingglass") { store.search = true }
          .help("全局搜索  ⌘K").disabled(!store.ready || store.creating)
        Menu("外观", systemImage: appearance == "dark" ? "moon" : "sun.max") {
          Picker("外观", selection: $appearance) {
            WorkAppearanceOptions()
          }.pickerStyle(.inline)
        }
        .help("外观")
        Menu("回复语言", systemImage: "character.bubble") {
          Picker("回复语言", selection: $language) {
            WorkLanguageOptions()
          }.pickerStyle(.inline)
        }
        .help("回复语言")
        Button(
          store.windowPinned ? "取消置顶" : "窗口置顶", systemImage: store.windowPinned ? "pin.fill" : "pin"
        ) {
          store.togglePinnedWindow()
        }.help(store.windowPinned ? "取消置顶" : "窗口置顶")
        if store.chat != nil && !store.creating {
          Button("切换右栏", systemImage: "sidebar.right") { store.toggleInspector() }
            .help("切换右栏  ⌥⌘I")
        }
        Button("历史与产物", systemImage: "clock.arrow.circlepath") { store.history = true }
          .help("历史与产物  ⌘F").disabled(
            !store.ready || store.creating || store.chat == nil)
      }
    }
    .sheet(isPresented: $store.history) { HistoryPanel(store: store) }
    .sheet(isPresented: $store.search) { SearchView(store: store) }
    .sheet(isPresented: $store.importingHistory) { LegacyHistoryView(store: store) }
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
  var body: some View {
    let chats = store.chats.filter { row in
      matches(row.title) || row.turns.contains { matches($0.prompt) || matches($0.answer) }
    }
    let servers = store.servers.filter { matches($0.name) || matches($0.host) }
    let destinations = Destination.allCases.filter { matches($0.rawValue) }
    VStack {
      WorkSearchField("搜索对话、服务器和工具", text: $query, focus: $focus, cancel: { store.search = false })
        .onAppear { focus = true }

      List {
        ForEach(chats) { row in
          Button(row.title, systemImage: "bubble.left") { store.choose(row.id) }
        }
        ForEach(servers) { s in
          Button(s.name, systemImage: "server.rack") {
            store.search = false
            store.openHere(s)
          }
        }
        ForEach(destinations) { p in
          Button(p.rawValue, systemImage: p.symbol) {
            store.page = p
            store.search = false
          }
        }
      }.buttonStyle(.borderless)
        .overlay {
          if !query.isEmpty && chats.isEmpty && servers.isEmpty && destinations.isEmpty {
            ContentUnavailableView.search(text: query)
          }
        }
      HStack {
        Spacer()
        Button("完成") { store.search = false }.keyboardShortcut(.cancelAction)
      }
    }.padding().frame(width: 500, height: 360)
  }
  func matches(_ s: String) -> Bool { query.isEmpty || s.localizedCaseInsensitiveContains(query) }
}
