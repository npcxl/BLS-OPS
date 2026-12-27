import SwiftTerm
import SwiftUI

struct InspectorInstance: Identifiable, Equatable, Hashable {
  let kind: InspectorTab
  var instance: UUID?
  var id: String { kind.rawValue + (instance.map { ":" + $0.uuidString } ?? "") }
  func scope(_ owner: String) -> String { instance == nil ? owner : owner + "#" + id }
  init(_ kind: InspectorTab, instance: UUID? = nil) {
    self.kind = kind
    self.instance = instance
  }
}
struct OutputTarget: Equatable {
  let turn: String
  let step: String
}
@MainActor final class ShellSession {
  let session: String
  let view = TerminalView(frame: NSRect(x: 0, y: 0, width: 440, height: 620))
  let coordinator: TerminalCoordinator
  init(store: Workspace, session: String) {
    self.session = session
    coordinator = TerminalCoordinator(store)
    view.terminalDelegate = coordinator
    coordinator.attach(view, session)
  }
}
extension Workspace {
  var activePane: InspectorInstance {
    paneRecent[selected]?.first ?? InspectorInstance(selectedTab)
  }
  var toolScope: String { activePane.scope(selected) }
  var panes: [InspectorInstance] {
    var list = paneOrder[selected] ?? []
    if !list.contains(activePane) { list.append(activePane) }
    return list
  }
  func selectPane(_ next: InspectorInstance) {
    serviceBrowseID = nil
    var list = paneOrder[selected] ?? []
    if !list.contains(next) { list.append(next) }
    paneOrder[selected] = list
    paneRecent[selected] = [next] + (paneRecent[selected] ?? []).filter { $0 != next }
    lastTab[selected] = next.kind
    selectedTab = next.kind
    inspector = true
    page = .chat
  }
  func openNewTab() {
    selectPane(InspectorInstance(.newTab, instance: UUID()))
  }
  func replacePane(_ current: InspectorInstance, with tab: InspectorTab) {
    let multi = [.browser, .terminal, .files, .logs].contains(tab)
    var list = paneOrder[selected] ?? []
    let target: InspectorInstance
    if !multi, let existing = list.first(where: { $0.kind == tab }) {
      list.removeAll { $0 == current }
      paneOrder[selected] = list
      paneRecent[selected]?.removeAll { $0 == current }
      target = existing
    } else {
      target = InspectorInstance(tab, instance: multi ? UUID() : nil)
      if let idx = list.firstIndex(of: current) {
        list[idx] = target
      } else {
        list.append(target)
      }
      paneOrder[selected] = list
      paneRecent[selected]?.removeAll { $0 == current }
    }
    selectPane(target)
  }
  func closePane(_ pane: InspectorInstance, others: Bool = false) {
    let removing = panes.filter { others ? $0 != pane : $0 == pane }
    let remaining = panes.filter { !removing.contains($0) }
    let active = activePane
    paneOrder[selected] = remaining
    paneRecent[selected]?.removeAll { removing.contains($0) }
    for item in removing {
      let scope = item.scope(selected)
      switch item.kind {
      case .terminal:
        shells.removeValue(forKey: scope)?.coordinator.stop()
        outputTargets[scope] = nil
        outputMode.remove(scope)
      case .browser:
        browserTabs.removeValue(forKey: scope)?.close()
        browserURLs[scope] = nil
      case .files: fileFolders[scope] = nil
      case .logs:
        logSessions.removeValue(forKey: scope)?.stop()
        if scope == selected { serviceLog = nil }
      case .services: servicePanel = nil; monitors[selected] = nil
      default: break
      }
    }
    if others {
      selectPane(pane)
    } else if removing.contains(active) {
      if let next = paneRecent[selected]?.first ?? remaining.last {
        selectPane(next)
      } else {
        inspector = false
        inspectorExpanded = false
      }
    }
  }
  func shell(_ scope: String, session: String) -> ShellSession {
    if let previous = shells[scope] {
      if previous.session == session, previous.coordinator.failure == nil { return previous }
      previous.coordinator.stop()
    }
    let next = ShellSession(store: self, session: session)
    shells[scope] = next
    return next
  }
  func releaseTools(_ owner: String? = nil) {
    if owner == nil { panelRequests.removeAll(); pendingPanels.removeAll(); livePanelSessions.removeAll() }
    func includes(_ scope: String) -> Bool {
      guard let owner else { return true }
      return scope == owner || scope.hasPrefix(owner + "#")
    }
    for key in monitors.keys.filter({ includes($0) }) { monitors[key] = nil }
    for key in shells.keys.filter({ includes($0) }) {
      shells.removeValue(forKey: key)?.coordinator.stop()
    }
    for key in logSessions.keys.filter({ includes($0) }) {
      logSessions.removeValue(forKey: key)?.stop()
    }
    for key in fileFolders.keys.filter({ includes($0) }) { fileFolders[key] = nil }
    for key in browserTabs.keys.filter({ includes($0) }) {
      browserTabs.removeValue(forKey: key)?.close()
    }
    for key in browserURLs.keys.filter({ includes($0) }) { browserURLs[key] = nil }
    for key in outputTargets.keys.filter({ includes($0) }) { outputTargets[key] = nil }
    outputMode = outputMode.filter { !includes($0) }
    if let owner {
      panelRequests[owner] = nil
      pendingPanels[owner] = nil
      selectedServicePanels[owner] = nil
      selectedServiceLogs[owner] = nil
      paneOrder[owner] = nil
      paneRecent[owner] = nil
    }
  }
  func showOutput(_ turn: Turn, _ key: String) {
    guard chat?.turns.contains(where: { $0.id == turn.id }) == true else { return }
    outputMode.insert(selected)
    outputTargets[selected] = OutputTarget(turn: turn.id, step: key)
    inspect(.terminal)
  }
}

struct TerminalPane: View {
  let store: Workspace
  let scope: String
  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Picker(
          "视图",
          selection: Binding(
            get: { store.outputMode.contains(scope) },
            set: { value in
              if value { store.outputMode.insert(scope) } else { store.outputMode.remove(scope) }
            })
        ) {
          Text("输出").tag(true)
          Text("终端").tag(false)
        }.pickerStyle(.menu).fixedSize()
        Spacer()
        if !store.outputMode.contains(scope), store.session != nil {
          Button("加入本次对话", systemImage: "text.quote") {
            guard let row = store.chat, let target = store.terminalContext(for: row, scope: scope) else {
              store.showFeedback("终端尚未连接。"); return
            }
            store.quoteTerminal(target)
          }.help("引用当前终端最近 120 行输出")
        }
      }.padding(10)
      if store.outputMode.contains(scope) {
        CommandOutputs(store: store, scope: scope)
      } else if let session = store.session {
        ShellView(store: store, session: session, scope: scope).id(session + "#" + scope)
      } else if let server = store.server {
        ContentUnavailableView {
          Label("服务器未连接", systemImage: "terminal")
        } description: {
          Text("连接「\(server.name)」后可使用交互式终端")
        } actions: {
          Button("连接 " + server.name) {
            store.perform { _ = try await store.connect(server) }
          }
          .buttonStyle(.borderedProminent)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}
struct CommandOutputs: View {
  let store: Workspace
  let scope: String
  var body: some View {
    let target = store.outputTargets[scope]
    let turns =
      store.chat?.turns.filter { $0.steps.contains { $0["category"] != "internal" } } ?? []
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 14) {
          ForEach(turns) { turn in
            ForEach(turn.steps.indices, id: \.self) { i in
              let step = turn.steps[i]
              if step["category"] != "internal" {
                let key = turn.stepKey(i)
                OutputEntry(
                  store: store, turn: turn, step: step, key: key, selected: target?.step == key
                ).id(key)
              }
            }
          }
        }.padding(12)
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .overlay {
        if turns.isEmpty {
          ContentUnavailableView("暂无执行输出", systemImage: "terminal")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }.onChange(of: target, initial: true) { _, value in
        if let value {
          DispatchQueue.main.async { proxy.scrollTo(value.step, anchor: .top) }
        } else if let turn = turns.last, let i = turn.steps.indices.last {
          proxy.scrollTo(turn.stepKey(i), anchor: .bottom)
        }
      }
    }
  }
}
struct OutputEntry: View {
  let store: Workspace
  let turn: Turn
  let step: JSON
  let key: String
  let selected: Bool
  var body: some View {
    let body = [step["stdout"].text, step["stderr"].text].filter { !$0.isEmpty }.joined(
      separator: "\n")
    VStack(alignment: .leading, spacing: 6) {
      HStack {
        if selected { Image(systemName: "arrow.right.circle.fill").accessibilityLabel("当前定位") }
        Button(step.actionTitle) {
          store.focusedHistory = turn.id
          store.turnFocus = key
          store.inspectorExpanded = false
        }.buttonStyle(.link).lineLimit(2).help("定位到对话")
        Spacer()
        Text(step.notRun ? "未执行" : Turn.stepLabel(step.liveState))
      }
      if !step["command"].text.isEmpty {
        Text(step["command"].text).font(.callout.monospaced()).textSelection(.enabled)
      }
      if body.isEmpty {
        Text(step.notRun ? "未执行" : step.liveState == "running" ? "等待输出" : "无输出").foregroundStyle(
          .secondary)
      } else {
        Text(body).font(.caption.monospaced()).textSelection(.enabled)
        HStack {
          Button("复制") { store.copyInChat(body) }
          Button("引用到对话") {
            store.reference(TextReference(id: "quote:" + key, kind: "引用文本", text: body))
          }
          if !step["path"].text.isEmpty {
            Button("复制路径") { store.copyInChat(step["path"].text) }
          }
        }.controlSize(.small)
      }
    }
    .padding(selected ? 8 : 0)
    .padding(.vertical, selected ? 2 : 4)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(
      RoundedRectangle(cornerRadius: 8)
        .fill(selected ? Color.accentColor.opacity(0.06) : Color.clear)
    )
    .overlay(
      RoundedRectangle(cornerRadius: 8)
        .stroke(selected ? Color.accentColor.opacity(0.30) : Color.clear, lineWidth: 1)
    )
    .accessibilityAddTraits(selected ? .isSelected : [])
  }
}
