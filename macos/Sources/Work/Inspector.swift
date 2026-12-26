import SwiftTerm
import SwiftUI
import WebKit

enum InspectorTab: String, CaseIterable, Identifiable {
  case newTab = "新标签页"
  case sidechat = "侧边聊天"
  case terminal = "终端"
  case files = "文件"
  case changes = "变更"
  case logs = "日志"
  case services = "服务与监控"
  case plan = "计划"
  case database = "数据库"
  case browser = "浏览器"
  var id: Self { self }
}
struct Inspector: View {
  @Bindable var store: Workspace
  @State private var connecting = false
  var body: some View {
    VStack(spacing: 0) {
      InspectorBar(store: store)
      Divider()
      ZStack {
        if store.selectedTab == .changes,
          store.focusedHistory == nil || store.focusedHistory == store.chat?.current?.id,
          let approval = store.snapshot?.pendingApproval, !approval["changeId"].text.isEmpty
        {
          ApprovalDiff(store: store, item: approval)
        } else if store.selectedTab == .services, store.session == nil,
          let panel = store.servicePanel, store.selectedChatMatches(panel.key)
        {
          VStack(spacing: 0) {
            HStack {
              if panel.selectedID != nil {
                Button("返回服务列表", systemImage: "chevron.left") { panel.selectedID = nil }
                  .buttonStyle(
                    .plain)
              }
              Spacer()
              if let server = store.server, panel.selectedID == nil {
                Button("连接服务器") { store.perform { _ = try await store.connect(server) } }
              }
            }.padding(9)
            ServiceInspector(store: store, panel: panel)
          }
        } else {
          switch store.selectedTab {
          case .newTab:
            InspectorNewTab(store: store, instance: store.activePane).id(store.activePane.id)
          case .sidechat:
            if let thread = store.sideThreads[store.selected] {
              SideChat(store: store, owner: store.selected, thread: thread)
            } else if store.chat != nil {
              ProgressView().task { _ = store.sideThread(store.selected) }
            } else {
              ContentUnavailableView("请先选择任务", systemImage: "bubble.left.and.bubble.right")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          case .browser: BrowserPreview(store: store).id(store.toolScope)
          case .terminal: TerminalPane(store: store, scope: store.toolScope)
          case .database: DatabaseView(store: store)
          case .plan: PlanView(store: store)
          case .changes: ChangesView(store: store).id(store.inspectedTurn?.id)
          default:
            if let id = store.session {
              switch store.selectedTab {
              case .terminal: EmptyView()
              case .files:
                RemoteFiles(store: store, session: id, scope: store.toolScope).id(
                  id + store.toolScope)
              case .logs:
                Logs(store: store, session: id, scope: store.toolScope).id(
                  id + store.toolScope + (store.serviceLog?.id.uuidString ?? ""))
              default: Services(store: store, session: id).id(id + (store.inspectedTurn?.id ?? ""))
              }
            } else if let server = store.server {
              ContentUnavailableView {
                Label("未连接 " + server.name, systemImage: "cable.connector")
              } actions: {
                Button("连接服务器") {
                  connecting = true
                  store.perform {
                    defer { connecting = false }
                    _ = try await store.connect(server)
                  }
                }
                .buttonStyle(.borderedProminent)
                .disabled(connecting)
              }
              .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
              ContentUnavailableView("请先选择服务器对话", systemImage: "server.rack")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
        }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }
}
struct ShellView: NSViewRepresentable {
  let store: Workspace
  let session: String
  let scope: String
  func makeNSView(context: Context) -> TerminalView { store.shell(scope, session: session).view }
  func updateNSView(_ v: TerminalView, context: Context) {}
}
@MainActor final class TerminalCoordinator: NSObject, @preconcurrency TerminalViewDelegate {
  let store: Workspace
  let id = UUID().uuidString
  var task: Task<Void, Never>?
  var cols = 80, rows = 24, open = false
  init(_ store: Workspace) { self.store = store }
  func attach(_ view: TerminalView, _ session: String) {
    let stream = store.runtime.bus.stream()
    task = Task {
      do {
        try await store.runtime.call(
          "ssh_shell_open",
          [
            "shellId": .string(id), "sessionId": .string(session), "cols": .int(Int64(cols)),
            "rows": .int(Int64(rows)),
          ])
        if Task.isCancelled {
          try await store.runtime.call("ssh_shell_close", ["shellId": .string(id)])
          return
        }
        open = true
        await store.runtime.resize(id, cols: cols, rows: rows)
        for await e in stream {
          switch e {
          case .bytes(let key, let bytes) where key == id: view.feed(byteArray: ArraySlice(bytes))
          case .named("pty-error", let data) where data["id"].text == id:
            if !Task.isCancelled && open { store.error = data["message"].text }
          case .named(let name, _) where name == "ssh-shell-closed-" + id:
            guard !Task.isCancelled else { return }
            store.sessions = store.sessions.filter { $0.value != session }
            return
          default: break
          }
        }
      } catch { if !Task.isCancelled { store.error = error.localizedDescription } }
    }
  }
  func stop() {
    task?.cancel()
    task = nil
    if open {
      open = false
      let shell = id
      let runtime = store.runtime
      Task { try? await runtime.call("ssh_shell_close", ["shellId": .string(shell)]) }
    }
  }
  func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
    cols = newCols
    rows = newRows
    if open { Task { await store.runtime.resize(id, cols: cols, rows: rows) } }
  }
  func send(source: TerminalView, data: ArraySlice<UInt8>) {
    guard open else { return }
    let bytes = Data(data)
    store.perform { try await self.store.runtime.write(bytes, to: self.id) }
  }
  func setTerminalTitle(source: TerminalView, title: String) {}
  func scrolled(source: TerminalView, position: Double) {}
  func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
  func clipboardCopy(source: TerminalView, content: Data) {
    guard let window = source.window, let value = String(data: content, encoding: .utf8) else {
      return
    }
    let a = NSAlert()
    a.messageText = "允许远程终端写入剪贴板？"
    a.addButton(withTitle: "取消")
    a.addButton(withTitle: "允许")
    a.beginSheetModal(for: window) {
      if $0 == .alertSecondButtonReturn {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(value, forType: .string)
      }
    }
  }
  func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
}
@MainActor @Observable final class LogSession {
  let store: Workspace
  let session: String
  var sourceID: UUID?
  var namespace: String?
  var kind = "file"
  var target = ""
  var output = ""
  var streamID = ""
  @ObservationIgnored var reader: Task<Void, Never>?
  init(_ store: Workspace, _ session: String) {
    self.store = store
    self.session = session
  }
  func start() {
    let id = UUID().uuidString
    let stream = store.runtime.bus.stream()
    streamID = id
    output = ""
    var source: Args = [
      "kind": .string(kind), "label": .string(target),
      kind == "file" ? "path" : (kind == "journal" ? "unit" : "container"): .string(target),
    ]
    if kind == "k8s" {
      source["container"] = nil
      source["pod"] = .string(target)
      if let namespace { source["namespace"] = .string(namespace) }
    }
    reader = Task { [self] in
      do {
        try await store.runtime.call(
          "extreme_log_start",
          [
            "request": .object([
              "streamId": .string(id), "sessionId": .string(session),
              "server": .string(store.server?.name ?? ""), "source": .object(source),
            ])
          ])
        if Task.isCancelled {
          try await store.runtime.call("extreme_log_stop", ["streamId": .string(id)])
          return
        }
        for await e in stream {
          switch e {
          case .bytes(let key, let data) where key == id:
            output += String(decoding: data, as: UTF8.self)
            if output.utf8.count > 200000 { output = String(output.suffix(80000)) }
          case .named("extreme-log", let value) where value["streamId"].text == id:
            let event = value["event"]
            if event["kind"] != "started" {
              output += "\n" + event["error"].text
              streamID = ""
              return
            }
          default: break
          }
        }
      } catch {
        if !Task.isCancelled {
          store.error = error.localizedDescription
          streamID = ""
        }
      }
    }
  }
  func stop() {
    reader?.cancel()
    let old = streamID
    streamID = ""
    if !old.isEmpty {
      store.perform { [store] in
        try await store.runtime.call("extreme_log_stop", ["streamId": .string(old)])
      }
    }
  }
}
struct Logs: View {
  let store: Workspace
  let session: String
  let scope: String
  @Bindable var log: LogSession
  init(store: Workspace, session: String, scope: String) {
    self.store = store
    self.session = session
    self.scope = scope
    if let current = store.logSessions[scope], current.session == session {
      log = current
    } else {
      store.logSessions[scope]?.stop()
      let item = LogSession(store, session)
      store.logSessions[scope] = item
      log = item
    }
  }
  var body: some View {
    VStack {
      Picker("来源", selection: $log.kind) {
        Text("文件").tag("file")
        Text("服务").tag("journal")
        Text("容器").tag("docker")
        if log.kind == "k8s" { Text("Pod").tag("k8s") }
      }.pickerStyle(.menu).fixedSize().frame(maxWidth: .infinity, alignment: .leading)
      HStack {
        TextField(log.kind == "file" ? "日志绝对路径" : "名称", text: $log.target)
          .textFieldStyle(.roundedBorder)
          .multilineTextAlignment(.leading)
          .onSubmit {
            if log.streamID.isEmpty,
              !log.target.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            {
              log.start()
            }
          }
        Button(log.streamID.isEmpty ? "跟踪" : "停止") {
          if log.streamID.isEmpty { log.start() } else { log.stop() }
        }
        .disabled(
          log.target.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && log.streamID.isEmpty
        )
        if !log.output.isEmpty {
          Button("引用到对话", systemImage: "text.quote") {
            store.reference(TextReference(kind: "命令输出", text: String(log.output.suffix(6000))))
          }
          .labelStyle(.iconOnly)
          .help("引用日志输出到对话")
          .disabled(store.chat == nil)
          Button("清空", systemImage: "trash") {
            log.output = ""
          }
          .labelStyle(.iconOnly)
          .help("清空已加载日志")
        }
      }
      ScrollView {
        Text(log.output).font(.caption.monospaced()).textSelection(.enabled).frame(
          maxWidth: .infinity, alignment: .leading)
      }
      .defaultScrollAnchor(.bottom)
      .overlay {
        if log.output.isEmpty {
          if log.streamID.isEmpty {
            ContentUnavailableView(
              "尚未跟踪日志",
              systemImage: "doc.text.magnifyingglass",
              description: Text("选择来源并输入路径或名称后点击「跟踪」")
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            VStack(spacing: 8) {
              ProgressView()
              Text("正在等待日志输出…").font(.callout).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
          }
        }
      }
    }.padding(12).onAppear {
      if scope == store.selected, let source = store.serviceLog, source.session == session,
        source.id != log.sourceID
      {
        log.stop()
        log.sourceID = source.id
        log.namespace = source.namespace
        log.kind = source.kind
        log.target = source.target
        if log.streamID.isEmpty { log.start() }
      }
    }
  }
}
struct PlanView: View {
  let store: Workspace
  var body: some View {
    if let turn = store.inspectedTurn, !turn.planSteps.isEmpty {
      ScrollView { PlanCard(turn: turn).padding(14) }
    } else {
      ContentUnavailableView("当前任务没有计划", systemImage: "list.bullet.clipboard")
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }
}
struct BrowserPreview: View {
  @Bindable var store: Workspace
  @State var address = ""
  @State var invalid = false
  @State var reload = 0
  var target: URL? { store.browserURLs[store.toolScope] }
  var body: some View {
    VStack {
      HStack {
        TextField("https://", text: $address)
          .textFieldStyle(.roundedBorder)
          .multilineTextAlignment(.leading)
          .onSubmit { navigate() }
        Button("打开", systemImage: "arrow.right") { navigate() }.labelStyle(.iconOnly).help("打开网址")
        if let target {
          Button("重新载入", systemImage: "arrow.clockwise") { reload += 1 }.labelStyle(.iconOnly).help(
            "重新载入")
          Button("在默认浏览器中打开", systemImage: "safari") { NSWorkspace.shared.open(target) }.labelStyle(
            .iconOnly
          ).help("在默认浏览器中打开")
        }
      }.padding(10)
      if invalid { WorkIssue("请输入完整的 HTTP 或 HTTPS 网址") }
      if let target {
        IsolatedBrowser(url: target).id(reload)
      } else {
        ContentUnavailableView("输入网址或从「+ 新标签页」打开页面", systemImage: "globe")
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }.onChange(of: target, initial: true) { _, value in
      address = value?.absoluteString ?? ""
      invalid = false
    }
  }
  func navigate() {
    let raw = address.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let u = URL(string: raw), ["https", "http"].contains(u.scheme?.lowercased()),
      u.host != nil, u.user == nil, u.password == nil
    else {
      invalid = true
      return
    }
    address = raw
    invalid = false
    store.browserURLs[store.toolScope] = u
  }
}
private struct IsolatedBrowser: NSViewRepresentable {
  let url: URL
  final class Policy: NSObject, WKNavigationDelegate {
    var loaded: URL?
    func webView(
      _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
      decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
    ) {
      let scheme = action.request.url?.scheme?.lowercased() ?? ""
      decisionHandler(
        ["http", "https"].contains(scheme) && action.request.url?.user == nil
          && action.request.url?.password == nil ? .allow : .cancel)
    }
  }
  func makeCoordinator() -> Policy { Policy() }
  func makeNSView(context: Context) -> WKWebView {
    let cfg = WKWebViewConfiguration()
    cfg.websiteDataStore = .nonPersistent()
    let v = WKWebView(frame: .zero, configuration: cfg)
    v.navigationDelegate = context.coordinator
    return v
  }
  func updateNSView(_ v: WKWebView, context: Context) {
    if context.coordinator.loaded != url {
      context.coordinator.loaded = url
      v.load(URLRequest(url: url))
    }
  }
}

extension InspectorTab {
  var symbol: String {
    switch self {
    case .newTab: "plus"
    case .terminal: "terminal"
    case .files: "folder"
    case .changes: "doc.text"
    case .browser: "globe"
    case .logs: "text.alignleft"
    case .plan: "list.bullet.clipboard"
    case .database: "cylinder"
    case .sidechat: "plus.bubble"
    case .services: "waveform.path.ecg"
    }
  }
}

struct InspectorBar: View {
  @Bindable var store: Workspace
  @State private var hoveredTab: InspectorInstance?
  var allowed: [InspectorTab] {
    store.chat?.database == nil
      ? InspectorTab.allCases.filter { $0 != .newTab } : [.database, .sidechat, .browser]
  }
  var tabs: [InspectorInstance] { store.panes }
  func close(_ tab: InspectorInstance) { store.closePane(tab) }

  var body: some View {
    HStack(spacing: 6) {
      ScrollViewReader { proxy in
        ScrollView(.horizontal, showsIndicators: false) {
          HStack(spacing: 4) {
            ForEach(tabs) { tab in
              let active = tab == store.activePane
              let showClose = active || hoveredTab == tab
              HStack(spacing: 5) {
                Button {
                  store.selectPane(tab)
                } label: {
                  HStack(spacing: 5) {
                    Image(systemName: tab.kind.symbol)
                      .font(.system(size: 11, weight: .medium))
                    Text(tab.kind.rawValue)
                      .font(.callout.weight(active ? .medium : .regular))
                      .lineLimit(1)
                      .fixedSize()
                  }
                  .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(active ? .primary : .secondary)
                if showClose {
                  Button("关闭标签", systemImage: "xmark") { close(tab) }
                    .labelStyle(.iconOnly)
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 16, height: 16)
                    .contentShape(Rectangle())
                    .help("关闭标签")
                }
              }
              .padding(.horizontal, 9)
              .frame(height: 28)
              .background(
                RoundedRectangle(cornerRadius: 8)
                  .fill(
                    active
                      ? Color(nsColor: .controlBackgroundColor)
                      : (hoveredTab == tab ? Color.primary.opacity(0.05) : Color.clear))
              )
              .overlay(
                RoundedRectangle(cornerRadius: 8)
                  .stroke(active ? Color.primary.opacity(0.10) : Color.clear, lineWidth: 1)
              )
              .onHover { inside in hoveredTab = inside ? tab : (hoveredTab == tab ? nil : hoveredTab) }
              .contextMenu {
                Button("关闭标签") { close(tab) }
                Button("关闭其他标签") { store.closePane(tab, others: true) }
                Divider()
                ForEach(allowed) { tool in
                  Button("打开 " + tool.rawValue, systemImage: tool.symbol) { store.inspect(tool) }
                }
              }
              .id(tab)
            }
          }
          .padding(.vertical, 4)
        }
        .frame(minWidth: 64)
        .onChange(of: store.activePane) { _, tab in proxy.scrollTo(tab) }
      }

      Button {
        store.openNewTab()
      } label: {
        Image(systemName: "plus")
          .font(.system(size: 13, weight: .medium))
          .frame(width: 26, height: 26)
          .contentShape(Rectangle())
      }
      .buttonStyle(.borderless)
      .foregroundStyle(.secondary)
      .help("新建标签页")
      .contextMenu {
        ForEach(allowed) { tab in
          Button(tab.rawValue, systemImage: tab.symbol) {
            if [.browser, .terminal, .files, .logs].contains(tab) {
              store.selectPane(InspectorInstance(tab, instance: UUID()))
            } else {
              store.inspect(tab)
            }
          }
        }
      }

      Spacer(minLength: 4)

      HStack(spacing: 6) {
        Button(
          store.inspectorExpanded ? "还原" : "展开",
          systemImage: store.inspectorExpanded
            ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
        ) { store.inspectorExpanded.toggle() }
          .labelStyle(.iconOnly)
          .help(store.inspectorExpanded ? "还原分屏" : "展开右栏")
        Button("收起", systemImage: "sidebar.right") {
          store.inspector = false
          store.inspectorExpanded = false
        }
          .labelStyle(.iconOnly)
          .help("收起右栏  ⌥⌘I")
      }
      .foregroundStyle(.secondary)
    }
    .buttonStyle(.borderless)
    .padding(.horizontal, 10)
    .frame(minHeight: 40)
  }
}
