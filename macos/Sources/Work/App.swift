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
          if store.canNotify { UNUserNotificationCenter.current().delegate = delegate }
          await store.boot()
        }
    }
    .defaultSize(width: 1310, height: 820)
    .windowStyle(.hiddenTitleBar)
    .windowToolbarStyle(.unifiedCompact)
    .commands {
      CommandGroup(after: .appInfo) {
        Button("检查更新…") { updates.check() }.disabled(!updates.configured)
      }
      CommandGroup(replacing: .newItem) {
        Button("新聊天") { store.creating = true }.keyboardShortcut("n").disabled(!store.ready)
      }
    }
    Settings { SettingsView(store: store).frame(width: 590, height: 470) }
  }
}
struct Glass: NSViewRepresentable {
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
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.titlebarSeparatorStyle = .none
        w.toolbar?.displayMode = .iconOnly
        w.isMovableByWindowBackground = true
      }
    }
  }
}
struct WorkWindow: View {
  @Bindable var store: Workspace
  @AppStorage("appearance") private var appearance = "system"
  @AppStorage("replyLanguage") private var language = "auto"
  @State private var pinned = false
  @State private var inspectorWidth: CGFloat = 370
  @State private var dragOrigin: CGFloat?
  var body: some View {
    HStack(spacing: 0) {
      if store.ready {
        if store.creating {
          NewChat(store: store)
        } else {
          if store.sidebar {
            TaskSidebar(store: store).frame(width: 275)
          }
          HStack(spacing: 0) {
            if store.page == .chat {
              if !store.inspector || !store.inspectorExpanded {
                ChatView(store: store).frame(
                  minWidth: 355, maxWidth: .infinity, maxHeight: .infinity)
              }
              if store.inspector {
                if !store.inspectorExpanded {
                  Divider().overlay {
                    Color.clear.frame(width: 7).contentShape(Rectangle())
                      .onHover { hovering in
                        if hovering { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                      }
                      .gesture(
                        DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged {
                          drag in
                          if dragOrigin == nil { dragOrigin = inspectorWidth }
                          inspectorWidth = min(
                            850, max(305, (dragOrigin ?? 370) - drag.translation.width))
                        }.onEnded { _ in dragOrigin = nil })
                  }
                }
                Inspector(store: store)
                  .frame(
                    minWidth: store.inspectorExpanded ? 0 : 285, idealWidth: inspectorWidth,
                    maxWidth: store.inspectorExpanded ? .infinity : inspectorWidth,
                    maxHeight: .infinity
                  )
                  .id(store.selected)
              }
            } else {
              Management(store: store).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
          .background(Color(nsColor: .textBackgroundColor))
          .clipShape(UnevenRoundedRectangle(topLeadingRadius: 14))
          .overlay(alignment: .leading) {
            Color(nsColor: .separatorColor).frame(width: 0.5).padding(.top, 14)
          }
          .overlay(alignment: .top) {
            Color(nsColor: .separatorColor).frame(height: 0.5).padding(.leading, 14)
          }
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
    .background(Glass().ignoresSafeArea())
    .toolbar {
      ToolbarItem(placement: .navigation) {
        Button("切换侧栏", systemImage: "sidebar.left") { store.sidebar.toggle() }.keyboardShortcut(
          "s", modifiers: [.command, .control]
        ).disabled(store.creating)
      }
      ToolbarItem(placement: .navigation) {
        Text("Work").fontWeight(.medium)
      }
      ToolbarItem(placement: .principal) { Spacer() }
      ToolbarItemGroup(placement: .primaryAction) {
        Button("全局搜索", systemImage: "magnifyingglass") { store.search = true }.keyboardShortcut("k")
          .disabled(!store.ready || store.creating)
        Menu("外观", systemImage: appearance == "dark" ? "moon" : "sun.max") {
          Picker("外观", selection: $appearance) {
            Text("跟随系统").tag("system")
            Text("浅色").tag("light")
            Text("深色").tag("dark")
          }.pickerStyle(.inline)
        }.menuIndicator(.hidden)
        Menu("回复语言", systemImage: "character.bubble") {
          Picker("回复语言", selection: $language) {
            Text("跟随界面").tag("auto")
            Text("中文").tag("zh")
            Text("English").tag("en")
          }.pickerStyle(.inline)
        }.menuIndicator(.hidden)
        Button(pinned ? "取消置顶" : "窗口置顶", systemImage: pinned ? "pin.fill" : "pin") {
          guard let window = NSApp.keyWindow else { return }
          pinned.toggle()
          window.level = pinned ? .floating : .normal
        }
        if store.chat != nil && !store.creating {
          Button("切换右栏", systemImage: "sidebar.right") {
            store.inspectorExpanded = false
            if store.inspector {
              store.inspector = false
            } else {
              store.inspect(store.selectedTab)
            }
          }.keyboardShortcut("i", modifiers: [.command, .option])
        }
        Button("任务工具", systemImage: "clock.arrow.circlepath") { store.taskTools = true }.disabled(
          !store.ready || store.creating)
      }
    }
    .toolbarBackground(.hidden, for: .windowToolbar)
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
struct TaskSidebar: View {
  @State private var filter = "全部"
  @Bindable var store: Workspace
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      Button {
        store.creating = true
      } label: {
        HStack {
          Image(systemName: "pencil")
          Text("新聊天")
          Spacer()
        }.padding(.horizontal, 4).contentShape(Rectangle())
      }.buttonStyle(.plain).padding(.horizontal, 8).frame(height: 32)
        .background(
          Color(nsColor: .textBackgroundColor).opacity(0.82), in: RoundedRectangle(cornerRadius: 8)
        )
        .overlay(
          RoundedRectangle(cornerRadius: 8).stroke(
            Color(nsColor: .separatorColor).opacity(0.45), lineWidth: 0.6)
        )
        .help("新聊天  ⌘N").accessibilityIdentifier("work.newChat")
      ForEach([Destination.automation, .security]) { page in
        Button {
          store.page = page
        } label: {
          HStack(spacing: 9) {
            Image(
              systemName: page == .automation
                ? "point.3.connected.trianglepath.dotted" : "shield.lefthalf.filled"
            ).frame(width: 16)
            Text(page.rawValue)
            Spacer()
            Text(
              String(
                page == .automation ? store.jobs.count : store.security["incidents"].list.count)
            ).monospacedDigit().foregroundStyle(.secondary)
          }.padding(.horizontal, 9).frame(height: 25).contentShape(Rectangle())
        }.buttonStyle(.plain).foregroundStyle(
          store.page == page ? Color.accentColor : Color.secondary)
      }
      let active = store.chats.filter {
        store.matches($0, filter: "运行中") && $0.current?.status != "waiting"
      }.count
      let attention = store.chats.filter { store.matches($0, filter: "待关注") }.count
      if active + attention > 0 {
        Picker("任务状态筛选", selection: $filter) {
          Text("全部 \(store.chats.count)").tag("全部")
          if active > 0 { Text("运行中 \(active)").tag("执行中") }
          if attention > 0 { Text("待关注 \(attention)").tag("待关注") }
        }.pickerStyle(.segmented).labelsHidden().controlSize(.small)
      }
      HStack {
        Text(["全部", "执行中", "待关注"].contains(filter) ? "任务" : "任务 · " + filter)
          .font(.caption.weight(.medium)).foregroundStyle(.secondary)
        Spacer()
        ConversationFilter(value: $filter, store: store)
      }.padding(.leading, 7).padding(.top, 6)
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          group("本地演示", store.chats.filter(\.isDemo))
          group("置顶", store.chats.filter(\.pinned))
          ForEach(store.servers) { s in
            group(s.name, store.chats.filter { $0.serverId == s.id && !$0.pinned })
          }
          ForEach(store.databaseList.indices, id: \.self) { i in
            let p = store.databaseList[i]
            group(
              p["name"].text, store.chats.filter { !$0.pinned && $0.database?.id == p["id"].text })
          }
          group(
            "未关联服务器",
            store.chats.filter { c in
              !c.isDemo && !c.pinned
                && !store.databaseList.contains(where: { $0["id"].text == c.database?.id })
                && !store.servers.contains { $0.id == c.serverId }
            }
          )
        }
      }
      WorkspaceSettingsMenu(store: store)
        .onChange(of: active) { _, n in if n == 0 && filter == "执行中" { filter = "全部" } }
        .onChange(of: attention) { _, n in if n == 0 && filter == "待关注" { filter = "全部" } }
    }.padding(.horizontal, 13).padding(.vertical, 14)
      .onChange(of: store.selected) { _, _ in
        if let chat = store.chat, !store.matches(chat, filter: filter) { filter = "全部" }
      }
  }
  @ViewBuilder func group(_ label: String, _ rows: [ExtremeWorkspace]) -> some View {
    let filtered = rows.filter { store.matches($0, filter: filter) }
    if !filtered.isEmpty { TaskGroupView(title: label, rows: filtered, store: store) }
  }
}
struct TaskGroupView: View {
  let title: String
  let rows: [ExtremeWorkspace]
  @Bindable var store: Workspace
  @State private var expanded = true
  @State private var hovered: String?
  var collapseKey: String {
    "collapsed." + (title == "置顶" ? "pinned" : (rows.first?.serverId ?? title))
  }
  var body: some View {
    DisclosureGroup(isExpanded: $expanded) {
      ForEach(rows.sorted { $0.updatedAt > $1.updatedAt }) { row in
        Button {
          store.choose(row.id)
        } label: {
          HStack {
            if row.pinned { Image(systemName: "pin.fill").font(.caption).foregroundStyle(.tint) }
            Text(row.title).lineLimit(1)
            Spacer()
            if !row.queue.isEmpty {
              Text("\(row.queue.count)").font(.caption).foregroundStyle(.secondary)
            }
            if hovered == row.id && !row.isDemo {
              Color.clear.frame(width: 18, height: 15)
            } else if row.current?.status == "waiting" {
              Image(
                systemName: store.snapshots[row.current?.id ?? ""]?.pendingQuestion != nil
                  ? "questionmark.bubble" : "hand.raised"
              ).foregroundStyle(.orange).imageScale(.small)
              Text("待确认").font(.caption).foregroundStyle(.secondary)
            } else if row.current?.active == true {
              ProgressView().controlSize(.mini)
            } else if row.current?.status == "failed" || row.queue.first?.error != nil {
              Image(systemName: "exclamationmark.triangle").foregroundStyle(.red)
            } else if store.unread.contains(row.id) {
              Circle().fill(Color.accentColor).frame(width: 6, height: 6)
            }
          }.padding(7).contentShape(Rectangle())
        }.buttonStyle(.plain)
          .background(
            store.selected == row.id && store.page == .chat ? Color.primary.opacity(0.08) : .clear,
            in: RoundedRectangle(cornerRadius: 7)
          )
          .simultaneousGesture(TapGesture(count: 2).onEnded { if !row.isDemo { rename(row) } })
          .help(row.title + " · " + (row.current?.statusTitle ?? "新任务"))
          .overlay {
            if !row.isDemo {
              TaskMenu(
                store: store, row: row, rename: { rename(row) },
                pin: { store.edit(row.id) { $0.pinned.toggle() } },
                remove: { store.remove([row]) })
            }
          }
          .overlay(alignment: .trailing) {
            if hovered == row.id && !row.isDemo {
              Menu("会话操作", systemImage: "ellipsis") {
                Button("重命名", systemImage: "pencil") { rename(row) }
                Button(row.pinned ? "取消置顶" : "置顶", systemImage: row.pinned ? "pin.slash" : "pin") {
                  store.edit(row.id) { $0.pinned.toggle() }
                }
                Button("删除对话", systemImage: "trash", role: .destructive) { store.remove([row]) }
                  .disabled(row.current?.active == true)
              }.labelStyle(.iconOnly).menuStyle(.borderlessButton).menuIndicator(.hidden).frame(
                width: 24)
            }
          }
          .onHover { over in
            if over { hovered = row.id } else if hovered == row.id { hovered = nil }
          }
          .contextMenu {
            if row.isDemo {
              Button("退出演示") { store.exitDemo() }
            } else {
              Button("重命名") { rename(row) }
              Button(row.pinned ? "取消置顶" : "置顶") { store.edit(row.id) { $0.pinned.toggle() } }
              Divider()
              Button("删除对话", role: .destructive) { store.remove([row]) }.disabled(
                row.current?.active == true)
            }
          }
      }
    } label: {
      HStack {
        Image(
          systemName: title == "置顶"
            ? "pin" : rows.first?.database != nil ? "cylinder" : expanded ? "folder.fill" : "folder"
        ).foregroundStyle(.secondary)
        Text(title).font(.subheadline.weight(.medium)).foregroundStyle(.secondary)
        Spacer()
        if title != "置顶", let id = rows.first?.serverId,
          let server = store.servers.first(where: { $0.id == id })
        {
          if store.connecting.contains(id) {
            ProgressView().controlSize(.mini)
          } else if store.sessions[id] == nil {
            Button("连接") { store.perform { _ = try await store.connect(server) } }.buttonStyle(
              .link
            ).controlSize(.mini)
          }
          Button("在此服务器新建任务", systemImage: "plus") { store.openHere(server) }.buttonStyle(.plain)
            .labelStyle(.iconOnly).disabled(store.connecting.contains(id))
        }
      }
    }.onAppear { expanded = !UserDefaults.standard.bool(forKey: collapseKey) }
      .onChange(of: expanded) { _, value in UserDefaults.standard.set(!value, forKey: collapseKey) }
  }
  func rename(_ row: ExtremeWorkspace) {
    guard let w = NSApp.keyWindow else { return }
    let a = NSAlert()
    a.messageText = "重命名对话"
    let field = NSTextField(string: row.title)
    field.frame.size = NSSize(width: 310, height: 24)
    a.accessoryView = field
    a.window.initialFirstResponder = field
    a.addButton(withTitle: "保存")
    a.addButton(withTitle: "取消")
    a.beginSheetModal(for: w) { r in
      let title = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
      if r == .alertFirstButtonReturn && !title.isEmpty { store.edit(row.id) { $0.title = title } }
    }
  }
}
struct SearchView: View {
  @Bindable var store: Workspace
  @State var query = ""
  @FocusState var focus: Bool
  var body: some View {
    VStack {
      TextField("搜索对话、服务器和工具", text: $query).textFieldStyle(.roundedBorder).focused($focus).onAppear
      { focus = true }
      List {
        ForEach(
          store.chats.filter { row in
            matches(row.title) || row.turns.contains { matches($0.prompt) || matches($0.answer) }
          }
        ) { row in
          Button(row.title, systemImage: "bubble.left") { store.choose(row.id) }
        }
        ForEach(store.servers.filter { matches($0.name) || matches($0.host) }) { s in
          Button(s.name, systemImage: "server.rack") {
            store.search = false
            store.openHere(s)
          }
        }
        ForEach(Destination.allCases.filter { matches($0.rawValue) }) { p in
          Button(p.rawValue, systemImage: p.symbol) {
            store.page = p
            store.search = false
          }
        }
      }.buttonStyle(.plain)
    }.padding().frame(width: 500, height: 360)
  }
  func matches(_ s: String) -> Bool { query.isEmpty || s.localizedCaseInsensitiveContains(query) }
}
// AppKit owns contextual clicks. Leave ordinary clicks, scrolling and the
// accessibility menu to the surrounding SwiftUI button.
private struct TaskMenu: NSViewRepresentable {
  let store: Workspace
  var row: ExtremeWorkspace
  let rename: () -> Void
  let pin: () -> Void
  let remove: () -> Void
  func makeNSView(context: Context) -> MenuTarget { MenuTarget() }
  func updateNSView(_ view: MenuTarget, context: Context) { view.actions = self }
  final class MenuTarget: NSView {
    var actions: TaskMenu?
    override func hitTest(_ point: NSPoint) -> NSView? {
      guard let event = NSApp.currentEvent,
        event.type == .rightMouseDown
          || (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
      else { return nil }
      return super.hitTest(point)
    }
    override func rightMouseDown(with event: NSEvent) { present(event) }
    override func mouseDown(with event: NSEvent) { present(event) }
    private func present(_ event: NSEvent) {
      guard let actions else { return }
      let menu = NSMenu()
      menu.autoenablesItems = false
      menu.addItem(withTitle: "重命名", action: #selector(rename), keyEquivalent: "").target = self
      menu.addItem(
        withTitle: actions.row.pinned ? "取消置顶" : "置顶", action: #selector(pin), keyEquivalent: ""
      ).target = self
      menu.addItem(.separator())
      menu.addItem(withTitle: "复制任务名称", action: #selector(copyName), keyEquivalent: "").target =
        self
      let newTask = menu.addItem(
        withTitle: "在此服务器新建任务", action: #selector(newHere), keyEquivalent: "")
      newTask.target = self
      newTask.isEnabled = actions.store.servers.contains { $0.id == actions.row.serverId }
      menu.addItem(withTitle: "查看历史与产物", action: #selector(history), keyEquivalent: "").target =
        self
      let preference = menu.addItem(withTitle: "输出偏好", action: nil, keyEquivalent: "")
      let options = NSMenu()
      for label in ["自动", "简洁", "详细", "结构化"] {
        let opt = options.addItem(withTitle: label, action: #selector(style(_:)), keyEquivalent: "")
        opt.target = self
        opt.state = label == (actions.row.preference ?? "自动") ? .on : .off
      }
      preference.submenu = options
      menu.addItem(.separator())
      let clearItem = menu.addItem(
        withTitle: "清空对话与附件", action: #selector(clearChat), keyEquivalent: "")
      clearItem.target = self
      clearItem.isEnabled = actions.row.current?.active != true
      let item = menu.addItem(withTitle: "删除对话", action: #selector(removeTask), keyEquivalent: "")
      item.target = self
      item.isEnabled = actions.row.current?.active != true
      if item.isEnabled {
        item.attributedTitle = NSAttributedString(
          string: item.title, attributes: [.foregroundColor: NSColor.systemRed])
      }
      NSMenu.popUpContextMenu(menu, with: event, for: self)
    }
    @objc func copyName() { if let actions { copyText(actions.row.title) } }
    @objc func newHere() {
      if let a = actions, let s = a.store.servers.first(where: { $0.id == a.row.serverId }) {
        a.store.openHere(s)
      }
    }
    @objc func history() {
      if let a = actions {
        a.store.choose(a.row.id)
        a.store.history = true
      }
    }
    @objc func style(_ item: NSMenuItem) {
      if let a = actions { a.store.edit(a.row.id) { $0.preference = item.title } }
    }
    @objc func clearChat() { if let a = actions { a.store.remove([a.row], clearOnly: true) } }
    @objc func rename() { actions?.rename() }
    @objc func pin() { actions?.pin() }
    @objc func removeTask() { actions?.remove() }
  }
}
