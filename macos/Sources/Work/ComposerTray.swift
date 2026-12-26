import SwiftUI

enum TrayTab: Hashable { case plan, changes, queue }
struct TraySelection {
  var selected: TrayTab?
  var previous: TrayTab?
  var open = [TrayTab: Bool]()
  mutating func enqueued() {
    if selected != .queue { previous = selected }
    selected = .queue
    open[.queue] = true
  }
  mutating func drained() {
    if selected == .queue { selected = previous }
    previous = nil
  }
  mutating func toggle(_ tab: TrayTab, active: TrayTab, visible: Bool) {
    if tab == .queue, active != .queue { previous = active }
    selected = tab
    open[tab] = tab != active || !visible
  }
}
struct ComposerTray: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @AppStorage("collapsePlans") var collapsed = true
  var changes: [JSON] {
    var seen = Set<String>()
    let all = (row.current?.steps ?? []) + [store.snapshot?.pendingApproval ?? .null]
    return all.filter { !$0["changeId"].text.isEmpty && seen.insert($0["changeId"].text).inserted }
  }
  var tabs: [TrayTab] {
    var result = [TrayTab]()
    if row.current?.planSteps.isEmpty == false { result.append(.plan) }
    if !changes.isEmpty { result.append(.changes) }
    if !row.queue.isEmpty { result.append(.queue) }
    return result
  }
  var body: some View {
    if let first = tabs.first {
      let state = store.trayStates[row.id] ?? TraySelection()
      let selected = state.selected.flatMap { tabs.contains($0) ? $0 : nil } ?? first
      let visible = state.open[selected] ?? (selected == .plan ? !collapsed : selected == .queue)
      VStack(spacing: 0) {
        if visible {
          switch selected {
          case .queue: SendQueue(store: store, row: row)
          case .plan:
            if let current = row.current {
              PlanTree(store: store, turn: current)
            }
          case .changes:
            ScrollView {
              VStack(spacing: 4) {
                ForEach(changes.indices, id: \.self) { i in
                  let item = changes[i]
                  Button {
                    store.focusedHistory = nil
                    store.pendingChange[row.id] = item["changeId"].text
                    store.inspect(.changes)
                  } label: {
                    Label(
                      item["path"].text.isEmpty ? item.actionTitle : item["path"].text,
                      systemImage: "doc.text"
                    ).lineLimit(1).truncationMode(.middle).frame(
                      maxWidth: .infinity, alignment: .leading
                    ).padding(.horizontal, 8).padding(.vertical, 5)
                  }
                  .buttonStyle(
                    WorkHoverCardButtonStyle(
                      cornerRadius: 7, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
                      hoverBorderOpacity: 0))
                }
              }
            }.frame(height: min(112, CGFloat(changes.count) * 30))
          }
          Divider()
        }
        HStack(spacing: 12) {
          ForEach(tabs, id: \.self) { tab in
            let runningStep =
              row.current?.active == true
              ? row.current?.planSteps.first(where: { ["running", "waiting"].contains($0["state"].text) })?[
                "title"
              ].text
              : nil
            let planTitle =
              (row.current?.planHeading ?? "计划步骤")
              + ((runningStep?.isEmpty == false) ? " · " + (runningStep ?? "") : "")
            let name =
              tab == .queue
              ? "队列消息 \(row.queue.count)"
              : tab == .changes
                ? "变更文件 \(changes.count)" : planTitle
            Toggle(
              name,
              isOn: Binding(
                get: { tab == selected && visible },
                set: { _ in
                  var next = state
                  next.toggle(tab, active: selected, visible: visible)
                  store.trayStates[row.id] = next
                })
            ).toggleStyle(.button).controlSize(.small).lineLimit(1).help(name)
          }
          Spacer(minLength: 0)
          if selected == .queue && !store.autoQueue.contains(row.id) {
            Text("已暂停").foregroundStyle(.secondary)
            Button("恢复") { store.resumeQueue(row) }
          } else if selected == .plan, let current = row.current {
            Button("计划说明", systemImage: "info.circle") { store.showHistory(current, tab: .plan) }
              .labelStyle(.iconOnly).help("计划说明")
          }
        }.frame(height: 38)
      }
      .padding(.horizontal, 10)
      .padding(.vertical, 4)
      .background(
        RoundedRectangle(cornerRadius: 12)
          .fill(Color.primary.opacity(0.03))
      )
      .overlay(
        RoundedRectangle(cornerRadius: 12)
          .stroke(Color.primary.opacity(0.08), lineWidth: 1)
      )
      .onChange(of: row.current?.id) { _, _ in store.trayStates[row.id]?.open[.plan] = nil }
    }
  }
}
extension Workspace {
  func resumeQueue(_ row: ExtremeWorkspace) {
    guard selected == row.id, let entry = row.queue.first, !loading.contains(row.id),
      queueEditing[row.id] == nil
    else { return }
    if row.database == nil, sessions[row.serverId] == nil {
      error = "服务器连接已断开，请重新连接后核对待发消息。"
      return
    }
    guard policyKey(row) == entry.policyKey else {
      deliveryFailure(row.id, entry.id, "模型、权限或服务器已变化，请核对后手动发送。")
      return
    }
    autoQueue.insert(row.id)
    updateQueue(row.id) { $0[0].error = nil }
    if row.current?.active != true { sendQueued(entry) }
  }
  func finishQueueEdit(_ owner: String, save: Bool) {
    guard let draft = queueEditing[owner] else { return }
    if save {
      let trimmed = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmed.isEmpty else { return }
      updateQueue(owner) { rows in
        if let i = rows.firstIndex(where: { $0.id == draft.id }) {
          rows[i].text = trimmed
          rows[i].error = nil
        }
      }
    }
    queueEditing[owner] = nil
    advance(owner)
  }
  func restoreQueued(_ entry: QueuedMessage, row: ExtremeWorkspace) {
    if let files = queuedMedia[entry.id] {
      media[row.id, default: []] += files
    } else if entry.filenames?.isEmpty == false {
      error = "附件已失效，请重新选择。"
    }
    edit(row.id) { chat in
      if let stored = entry.context {
        var context = chat.context
        context.scope = stored.scope
        for card in stored.references
        where !context.references.contains(where: { $0.id == card.id }) {
          context.references.append(card)
        }
        chat.draftContext = context
      }
    }
    appendDraft(entry.text)
    updateQueue(row.id) { $0.removeAll { $0.id == entry.id } }
  }
}
struct SendQueue: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @FocusState private var editing: String?
  var status: String {
    if store.queueEditing[row.id] != nil { return "正在编辑，这条消息将在保存后恢复排队" }
    if row.queue.contains(where: { $0.error != nil }) { return "有消息发送失败，请重试" }
    if !store.autoQueue.contains(row.id) { return "已暂停，恢复后按顺序发送" }
    if let current = row.current, current.active {
      let label = current.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
      return label.isEmpty ? "已排队，当前任务结束后自动发送" : "已排队，任务「\(label)」结束后自动发送"
    }
    return "已排队，等待按顺序发送"
  }
  var body: some View {
    Text(status).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
      .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 5).help(status)
    ScrollViewReader { reader in
      ScrollView {
        VStack(alignment: .leading, spacing: 2) {
          ForEach(Array(row.queue.enumerated()), id: \.element.id) { i, entry in
            Group {
              if store.queueEditing[row.id]?.id == entry.id {
                HStack {
                  TextField(
                    "编辑排队消息",
                    text: Binding(
                      get: { store.queueEditing[row.id]?.text ?? "" },
                      set: { store.queueEditing[row.id]?.text = $0 }), axis: .vertical
                  ).lineLimit(2...5).textFieldStyle(.roundedBorder).multilineTextAlignment(.leading)
                    .focused($editing, equals: entry.id)
                    .onAppear { editing = entry.id }
                    .onExitCommand { store.finishQueueEdit(row.id, save: false) }
                    .onSubmit { store.finishQueueEdit(row.id, save: true) }
                  Button("保存") { store.finishQueueEdit(row.id, save: true) }.disabled(
                    store.queueEditing[row.id]?.text.trimmingCharacters(in: .whitespacesAndNewlines)
                      .isEmpty != false)
                  Button("取消") { store.finishQueueEdit(row.id, save: false) }
                }
              } else {
                QueueLine(store: store, row: row, entry: entry, i: i)
              }
            }.id(entry.id)
          }
        }.disabled(store.loading.contains(row.id))
      }.frame(
        height: min(
          162, CGFloat(row.queue.count) * 42 + (store.queueEditing[row.id] == nil ? 0 : 60))
      )
      .onChange(of: row.queue.count) { old, new in
        if new > old, store.queueEditing[row.id] == nil, let last = row.queue.last {
          reader.scrollTo(last.id, anchor: .bottom)
        }
      }
    }
  }
}
struct QueueLine: View {
  let store: Workspace
  let row: ExtremeWorkspace
  let entry: QueuedMessage
  let i: Int
  var body: some View {
    let active = row.current?.active == true
    let reason =
      active
      ? store.queueConstraint(
        row, hasMedia: entry.filenames?.isEmpty == false,
        hasMaterial: entry.context?.hasMaterial == true) : nil
    HStack(spacing: 10) {
      VStack(alignment: .leading, spacing: 2) {
        Text(entry.input).lineLimit(1).help(entry.input)
        if let message = entry.error {
          Text(message).foregroundStyle(.red).lineLimit(1).help(message)
        }
      }
      if let names = entry.filenames, !names.isEmpty {
        Text("\(names.count) 个附件").font(.caption)
      }
      Spacer(minLength: 0)
      if let reason {
        Text("结束后发送").foregroundStyle(.secondary).font(.caption).help(reason)
      }
      if i > 0 {
        Button("上移", systemImage: "arrow.up") { move(-1) }.help("上移")
      }
      if reason == nil {
        let sendActionLabel = active ? "补充并发送" : entry.error == nil ? "发送" : "重试"
        Button(sendActionLabel) { store.sendQueued(entry) }
          .buttonStyle(.bordered)
          .controlSize(.small)
          .labelStyle(.titleOnly)
          .help(active ? "立即补充给当前任务" : entry.error == nil ? "发送" : "重试发送")
      }
      Button("编辑", systemImage: "pencil") { store.queueEditing[row.id] = entry }.help("编辑")
        .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
        .disabled(store.queueEditing[row.id] != nil)
      Button("移除", systemImage: "trash", role: .destructive) {
        store.updateQueue(row.id) { $0.removeAll { $0.id == entry.id } }
      }
      .buttonStyle(WorkHoverIconButtonStyle(width: 24, height: 24))
      .help("移除")
    }.labelStyle(.iconOnly).frame(minHeight: 38).padding(.horizontal, 6)
      .contextMenu {
        Button("恢复到输入框") { store.restoreQueued(entry, row: row) }
        Button("上移") { move(-1) }.disabled(i == 0)
        Button("下移") { move(1) }.disabled(i == row.queue.count - 1)
      }
  }
  func move(_ delta: Int) {
    store.updateQueue(row.id) { items in
      if let index = items.firstIndex(where: { $0.id == entry.id }),
        items.indices.contains(index + delta)
      {
        items.swapAt(index, index + delta)
      }
    }
  }
}
