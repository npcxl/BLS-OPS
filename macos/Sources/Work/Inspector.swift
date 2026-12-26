import SwiftTerm
import SwiftUI
import WebKit

enum InspectorTab: String, CaseIterable, Identifiable {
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
  @State private var openedShell: String?
  var body: some View {
    VStack(spacing: 0) {
      ScrollView(.horizontal, showsIndicators: false) {
        HStack(spacing: 14) {
          ForEach(
            store.chat?.database == nil ? InspectorTab.allCases : [.database, .sidechat, .browser]
          ) {
            t in
            Button(t.rawValue) { store.selectedTab = t }
              .buttonStyle(.plain).foregroundStyle(
                store.selectedTab == t ? Color.accentColor : .secondary
              )
              .fontWeight(store.selectedTab == t ? .semibold : .regular)
          }
        }.padding(.horizontal, 14).frame(height: 44)
      }.fixedSize(horizontal: false, vertical: true)
      Divider()
      ZStack {
        if let id = store.session, store.selectedTab == .terminal || openedShell == id {
          ShellView(store: store, session: id, visible: store.selectedTab == .terminal)
            .id(id).onAppear { openedShell = id }
            .allowsHitTesting(store.selectedTab == .terminal)
            .accessibilityHidden(store.selectedTab != .terminal)
        }
        switch store.selectedTab {
        case .sidechat:
          if let thread = store.sideThreads[store.selected] {
            SideChat(store: store, owner: store.selected, thread: thread)
          } else if store.chat != nil {
            ProgressView().task { _ = store.sideThread(store.selected) }
          } else {
            Text("请先选择任务")
          }
        case .browser: BrowserPreview()
        case .database: DatabaseView(store: store)
        case .plan: PlanView(store: store)
        case .changes: ChangesView(store: store).id(store.inspectedTurn?.id)
        default:
          if let id = store.session {
            switch store.selectedTab {
            case .terminal: EmptyView()
            case .files: RemoteFiles(store: store, session: id).id(id)
            case .logs: Logs(store: store, session: id).id(id)
            default: Services(store: store, session: id).id(id + (store.inspectedTurn?.id ?? ""))
            }
          } else if let server = store.server {
            Button("连接 " + server.name, systemImage: "bolt") {
              connecting = true
              store.perform {
                defer { connecting = false }
                _ = try await store.connect(server)
              }
            }.disabled(connecting)
          } else {
            Text("请先选择服务器对话").foregroundStyle(.secondary)
          }
        }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }
}
struct ShellView: NSViewRepresentable {
  let store: Workspace
  let session: String
  let visible: Bool
  func makeCoordinator() -> TerminalCoordinator { TerminalCoordinator(store) }
  func makeNSView(context: Context) -> TerminalView {
    let v = TerminalView(frame: NSRect(x: 0, y: 0, width: 420, height: 620))
    v.terminalDelegate = context.coordinator
    context.coordinator.attach(v, session)
    return v
  }
  func updateNSView(_ v: TerminalView, context: Context) {
    if !visible, v.window?.firstResponder === v { v.window?.makeFirstResponder(nil) }
    v.isHidden = !visible
  }
  static func dismantleNSView(_ v: TerminalView, coordinator: TerminalCoordinator) {
    coordinator.stop()
  }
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
struct Logs: View {
  let store: Workspace
  let session: String
  @State var kind = "file"
  @State var target = ""
  @State var output = ""
  @State var streamID = ""
  @State var reader: Task<Void, Never>?
  var body: some View {
    VStack {
      Picker("来源", selection: $kind) {
        Text("文件").tag("file")
        Text("服务").tag("journal")
        Text("容器").tag("docker")
      }.pickerStyle(.segmented)
      HStack {
        TextField(kind == "file" ? "日志绝对路径" : "名称", text: $target)
        Button(streamID.isEmpty ? "跟踪" : "停止") { if streamID.isEmpty { start() } else { stop() } }
          .disabled(target.isEmpty && streamID.isEmpty)
      }
      ScrollView {
        Text(output).font(.caption.monospaced()).textSelection(.enabled).frame(
          maxWidth: .infinity, alignment: .leading)
      }.defaultScrollAnchor(.bottom)
    }.padding(12).onDisappear { stop() }
  }
  func start() {
    let id = UUID().uuidString
    let stream = store.runtime.bus.stream()
    streamID = id
    output = ""
    let source: Args = [
      "kind": .string(kind), "label": .string(target),
      kind == "file" ? "path" : (kind == "journal" ? "unit" : "container"): .string(target),
    ]
    reader = Task {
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
      store.perform { try await store.runtime.call("extreme_log_stop", ["streamId": .string(old)]) }
    }
  }
}
struct PlanView: View {
  let store: Workspace
  var body: some View {
    if let turn = store.inspectedTurn, !turn.planSteps.isEmpty {
      ScrollView { PlanCard(turn: turn).padding(14) }
    } else {
      Text("当前任务没有计划").foregroundStyle(.secondary)
    }
  }
}
struct BrowserPreview: View {
  @State var address = ""
  @State var target: URL?
  var body: some View {
    VStack {
      HStack {
        TextField("https://", text: $address).onSubmit { navigate() }
        Button("打开") { navigate() }
      }.padding(10)
      if let target { IsolatedBrowser(url: target) } else { Spacer() }
    }
  }
  func navigate() {
    guard let u = URL(string: address), ["https", "http"].contains(u.scheme?.lowercased()),
      u.host != nil, u.user == nil, u.password == nil
    else { return }
    target = u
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
      decisionHandler(["http", "https"].contains(scheme) ? .allow : .cancel)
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
