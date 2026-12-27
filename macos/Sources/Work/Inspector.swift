import SwiftTerm
import SwiftUI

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
        } else if store.selectedTab == .services,
          let panel = store.servicePanel, store.selectedChatMatches(panel.key)
        {
          ServiceInspector(store: store, panel: panel).id(panel.key)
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
struct ShellView: View {
  let store: Workspace
  let session: String
  let scope: String
  @State private var shell: ShellSession?

  var body: some View {
    VStack(spacing: 0) {
      if let shell {
        if let failure = shell.coordinator.failure {
          HStack {
            Text(failure).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            Button("重试") {
              guard store.session == session, store.shells[scope] === shell else { return }
              self.shell = store.shell(scope, session: session)
            }
          }.padding(10)
        }
        TerminalSurface(view: shell.view).id(shell.coordinator.id)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .onAppear { shell = store.shell(scope, session: session) }
  }
}
private struct TerminalSurface: NSViewRepresentable {
  let view: TerminalView
  func makeNSView(context: Context) -> TerminalHost { TerminalHost(view) }
  func updateNSView(_ v: TerminalHost, context: Context) {}
}

// SwiftTerm reflows its buffer before notifying the delegate. Let this host
// absorb collapsed frames so remounting a tab cannot truncate its scrollback.
private final class TerminalHost: NSView {
  private let terminal: TerminalView
  init(_ terminal: TerminalView) {
    self.terminal = terminal
    super.init(frame: .zero)
    clipsToBounds = true
    autoresizesSubviews = false
    addSubview(terminal)
  }
  required init?(coder: NSCoder) { nil }
  override func layout() {
    super.layout()
    guard terminal.superview === self, terminal.frame != bounds else { return }
    let grid = terminal.getTerminal()
    let fit = terminal.getOptimalFrameSize()
    let scroller = NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy)
    let cellWidth = (fit.width - scroller) / CGFloat(grid.cols)
    let cellHeight = fit.height / CGFloat(grid.rows)
    guard bounds.width >= scroller + cellWidth * CGFloat(PTYSize.minimumCols),
      bounds.height >= cellHeight * CGFloat(PTYSize.minimumRows)
    else { return }
    terminal.frame = bounds
  }
}
@MainActor @Observable final class TerminalCoordinator: NSObject, @preconcurrency TerminalViewDelegate {
  let store: Workspace
  let id = UUID().uuidString
  var task: Task<Void, Never>?
  private(set) var size = PTYSize()
  private(set) var open = false
  private(set) var failure: String?
  init(_ store: Workspace) { self.store = store }
  func attach(_ view: TerminalView, _ session: String) {
    let stream = store.runtime.bus.stream()
    task = Task {
      guard !Task.isCancelled else { return }
      let initial = size
      do {
        try await store.runtime.call(
          "ssh_shell_open",
          [
            "shellId": .string(id), "sessionId": .string(session), "cols": .int(Int64(initial.cols)),
            "rows": .int(Int64(initial.rows)),
          ])
        if Task.isCancelled {
          try await store.runtime.call("ssh_shell_close", ["shellId": .string(id)])
          return
        }
        open = true
        if size != initial { await store.runtime.resize(id, to: size) }
        for await e in stream {
          guard !Task.isCancelled else { return }
          switch e {
          case .bytes(let key, let bytes) where key == id: view.feed(byteArray: ArraySlice(bytes))
          case .named("pty-error", let data) where data["id"].text == id:
            failure = data["message"].text
            stop()
            return
          case .named(let name, _) where name == "ssh-shell-closed-" + id:
            // A single PTY may exit while SFTP and sibling terminals still use the SSH session.
            open = false
            failure = "终端已关闭"
            return
          default: break
          }
        }
      } catch { if !Task.isCancelled { failure = error.localizedDescription } }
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
    guard let next = PTYSize(cols: newCols, rows: newRows), size != next else { return }
    size = next
    guard open else { return }
    Task {
      guard open, size == next else { return }
      await store.runtime.resize(id, to: next)
    }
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
  func label(for tab: InspectorInstance) -> (name: String, symbol: String) {
    guard tab.kind == .services, let panel = store.servicePanel, store.selectedChatMatches(panel.key)
    else { return (tab.kind.rawValue, tab.kind.symbol) }
    let detail = panel.list.items.contains { $0.serviceKey == panel.selectedID }
    return (detail ? "服务详情" : "服务列表", "server.rack")
  }

  var body: some View {
    HStack(spacing: 6) {
      ScrollViewReader { proxy in
        ScrollView(.horizontal, showsIndicators: false) {
          HStack(spacing: 4) {
            ForEach(tabs) { tab in
              let active = tab == store.activePane
              let label = label(for: tab)
              let showClose = active || hoveredTab == tab
              HStack(spacing: 5) {
                Button {
                  store.selectPane(tab)
                } label: {
                  HStack(spacing: 5) {
                    Image(systemName: label.symbol)
                      .font(.system(size: 11, weight: .medium))
                    Text(label.name)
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
                    .buttonStyle(WorkHoverIconButtonStyle(width: 18, height: 18, cornerRadius: 9))
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(.secondary)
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
      }
      .buttonStyle(WorkHoverIconButtonStyle())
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

      Menu {
        Picker("已打开的标签", selection: Binding(
          get: { store.activePane }, set: { store.selectPane($0) })
        ) {
          ForEach(tabs) { tab in Text(label(for: tab).name).tag(tab) }
        }
        .pickerStyle(.inline)
        Divider()
        ForEach(tabs) { tab in
          Button("关闭标签 · " + label(for: tab).name, systemImage: "xmark") { close(tab) }
        }
      } label: {
        Label("已打开的标签", systemImage: "square.stack.3d.up")
          .labelStyle(.iconOnly)
      }
      .menuStyle(.borderlessButton)
      .menuIndicator(.hidden)
      .fixedSize()
      .help("已打开的标签")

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
    .buttonStyle(WorkHoverIconButtonStyle())
    .padding(.horizontal, 10)
    .frame(minHeight: 40)
  }
}
