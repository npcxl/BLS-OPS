import Sparkle
import SwiftUI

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
@MainActor final class AppDelegate: NSObject, NSApplicationDelegate {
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
  var body: some View {
    HStack(spacing: 0) {
      if store.ready {
        NavigationRail(store: store)
        if store.sidebar { TaskSidebar(store: store).frame(width: 225) }
        HStack(spacing: 0) {
          if store.page == .chat {
            ChatView(store: store).frame(minWidth: 390, maxWidth: .infinity, maxHeight: .infinity)
            if store.inspector {
              Divider()
              Inspector(store: store).frame(minWidth: 320, idealWidth: 410, maxWidth: 500)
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
          "s", modifiers: [.command, .control])
      }
      ToolbarItemGroup(placement: .primaryAction) {
        Button("全局搜索", systemImage: "magnifyingglass") { store.search = true }.keyboardShortcut("k")
        Menu("任务工具", systemImage: "ellipsis.circle") {
          Button("新聊天") { store.creating = true }
          ForEach(InspectorTab.allCases) { t in
            Button(t.rawValue) {
              store.page = .chat
              store.inspector = true
              store.selectedTab = t
            }
          }
        }
        SettingsLink { Label("设置", systemImage: "gearshape") }
        Button("切换检查器", systemImage: "sidebar.right") {
          store.inspector.toggle()
          store.page = .chat
        }.keyboardShortcut("i", modifiers: [.command, .option])
      }
    }
    .toolbarBackground(.hidden, for: .windowToolbar)
    .sheet(isPresented: $store.search) { SearchView(store: store) }
    .sheet(isPresented: $store.creating) { NewChat(store: store) }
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
struct NavigationRail: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(spacing: 17) {
      ForEach([Destination.chat, .memory, .permissions, .mcp]) { p in
        Button {
          store.page = p
        } label: {
          Image(systemName: p.symbol).frame(width: 28, height: 25).foregroundStyle(
            store.page == p ? Color.accentColor : Color.secondary)
        }
        .help(p.rawValue).accessibilityLabel(p.rawValue)
      }
      Spacer()
      SettingsLink { Image(systemName: "gearshape") }.help("设置")
      Button {
        store.sidebar.toggle()
      } label: {
        Image(systemName: "sidebar.left")
      }.help("折叠侧栏")
    }.buttonStyle(.plain).font(.system(size: 16)).padding(.vertical, 18).frame(width: 50)
  }
}
struct TaskSidebar: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Button {
        store.creating = true
      } label: {
        Label("新聊天", systemImage: "plus").frame(maxWidth: .infinity).padding(.vertical, 3)
      }
      .controlSize(.large).buttonBorderShape(.capsule)
      ForEach([Destination.automation, .security]) { p in
        Button {
          store.page = p
        } label: {
          HStack {
            Label(p.rawValue, systemImage: p.symbol)
            Spacer()
            Text("\(p == .automation ? store.jobs.count:store.security["incidents"].list.count)")
              .monospacedDigit().foregroundStyle(.secondary)
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).padding(.horizontal, 7)
      }
      Divider()
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          group("置顶", store.chats.filter(\.pinned))
          ForEach(store.servers) { s in
            group(s.name, store.chats.filter { $0.serverId == s.id && !$0.pinned })
          }
          group(
            "未关联服务器",
            store.chats.filter { c in !c.pinned && !store.servers.contains { $0.id == c.serverId } }
          )
        }
      }
      HStack {
        Text("\(store.chats.count) 个对话").foregroundStyle(.secondary)
        Spacer()
        Menu("更多", systemImage: "ellipsis") {
          Button("清空已结束的对话", role: .destructive) {
            store.remove(store.chats.filter { $0.current?.active != true })
          }
          .disabled(!store.chats.contains { $0.current?.active != true })
        }.labelsHidden().menuStyle(.borderlessButton).frame(width: 28)
      }.font(.caption)
    }.padding(.trailing, 13).padding(.vertical, 14)
  }
  @ViewBuilder func group(_ label: String, _ rows: [ExtremeWorkspace]) -> some View {
    if !rows.isEmpty { TaskGroupView(title: label, rows: rows, store: store) }
  }
}
struct TaskGroupView: View {
  let title: String
  let rows: [ExtremeWorkspace]
  @Bindable var store: Workspace
  @State private var expanded = true
  var body: some View {
    DisclosureGroup(isExpanded: $expanded) {
      ForEach(rows.sorted { $0.updatedAt > $1.updatedAt }) { row in
        Button {
          store.choose(row.id)
        } label: {
          HStack {
            Text(row.title).lineLimit(1)
            Spacer()
            if row.current?.status == "waiting" {
              Image(systemName: "exclamationmark.circle").foregroundStyle(.orange)
            } else if row.current?.active == true {
              ProgressView().controlSize(.mini)
            }
          }.padding(7).contentShape(Rectangle())
        }.buttonStyle(.plain)
          .background(
            store.selected == row.id && store.page == .chat ? Color.primary.opacity(0.08) : .clear,
            in: RoundedRectangle(cornerRadius: 7)
          )
          .overlay {
            TaskMenu(
              row: row, rename: { rename(row) }, pin: { store.edit(row.id) { $0.pinned.toggle() } },
              remove: { store.remove([row]) })
          }
          .contextMenu {
            Button("重命名") { rename(row) }
            Button(row.pinned ? "取消置顶" : "置顶") { store.edit(row.id) { $0.pinned.toggle() } }
            Divider()
            Button("删除对话", role: .destructive) { store.remove([row]) }.disabled(
              row.current?.active == true)
          }
      }
    } label: {
      Text(title).font(.subheadline.weight(.medium)).foregroundStyle(.secondary)
    }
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
            store.newChat(s)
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
struct NewChat: View {
  @Bindable var store: Workspace
  @State var serverID = ""
  @State var name = ""
  @State var host = ""
  @State var user = ""
  @State var password = ""
  @State var port = 22
  @State var issue = ""
  @State var saving = false
  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      Text("新聊天").font(.title2.bold())
      Form {
        Picker("服务器", selection: $serverID) {
          ForEach(store.servers) { Text($0.name).tag($0.id) }
          Text("添加服务器…").tag("")
        }
        if serverID.isEmpty {
          TextField("名称", text: $name)
          TextField("主机地址", text: $host)
          TextField("SSH 端口", value: $port, format: .number.grouping(.never))
          TextField("用户名", text: $user)
          SecureField("密码", text: $password)
        }
      }
      if !issue.isEmpty { Text(issue).foregroundStyle(.red) }
      HStack {
        Spacer()
        Button("取消") { store.creating = false }.keyboardShortcut(.cancelAction)
        Button("创建") { create() }.keyboardShortcut(.defaultAction).disabled(
          saving
            || (serverID.isEmpty
              && (name.isEmpty || user.isEmpty || host.isEmpty || password.isEmpty
                || !(1...65535).contains(port)))
        )
      }
    }.padding(24).frame(width: 420).onAppear {
      serverID = store.server?.id ?? store.servers.first?.id ?? ""
    }
  }
  func create() {
    if let server = store.servers.first(where: { $0.id == serverID }) {
      store.newChat(server)
      return
    }
    saving = true
    Task {
      defer { saving = false }
      do {
        let cred: Args = [
          "id": .string(UUID().uuidString), "name": .string(name), "username": .string(user),
          "credential_type": "password", "created_at": .now, "updated_at": .now,
        ]
        let saved = try await store.runtime.call(
          "credential_save", ["credential": .object(cred), "secret": .string(password)])
        let row: Args = [
          "id": .string(UUID().uuidString), "name": .string(name), "host": .string(host),
          "username": .string(user), "port": .int(Int64(port)), "credential_id": saved["id"],
          "tags": .array([]), "favorite": false, "status": "disconnected", "created_at": .now,
          "updated_at": .now,
        ]
        do {
          let server = try await store.runtime.invoke(
            "server_save", ["server": .object(row)], as: Server.self)
          store.servers.append(server)
          store.newChat(server)
        } catch {
          _ = try? await store.runtime.call(
            "credential_delete", ["id": saved["id"], "force": false])
          throw error
        }
      } catch { issue = error.localizedDescription }
    }
  }
}

// AppKit owns contextual clicks. Leave ordinary clicks, scrolling and the
// accessibility menu to the surrounding SwiftUI button.
private struct TaskMenu: NSViewRepresentable {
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
      let item = menu.addItem(withTitle: "删除对话", action: #selector(removeTask), keyEquivalent: "")
      item.target = self
      item.isEnabled = actions.row.current?.active != true
      if item.isEnabled {
        item.attributedTitle = NSAttributedString(
          string: item.title, attributes: [.foregroundColor: NSColor.systemRed])
      }
      NSMenu.popUpContextMenu(menu, with: event, for: self)
    }
    @objc func rename() { actions?.rename() }
    @objc func pin() { actions?.pin() }
    @objc func removeTask() { actions?.remove() }
  }
}
