import SwiftUI

struct WorkLayout {
  static let sidebar: CGFloat = 240
  static func column(_ width: CGFloat) -> CGFloat {
    width >= 1800 ? 960 : width >= 1440 ? 864 : 800
  }
  let overlay: Bool
  let actual: CGFloat
  init(preferred: CGFloat, available: CGFloat) {
    overlay = available > 0 && available < 620
    let width = max(300, preferred.rounded())
    actual = available <= 0 ? width : min(width, max(300, available - (overlay ? 80 : 320)))
  }
}
struct WorkPanes: View {
  @Bindable var store: Workspace
  @AppStorage("work.paneWidth") private var preferred: Double = 370
  @State private var origin: CGFloat?
  @State private var hoveringDivider = false
  @State private var draggingDivider = false
  var body: some View {
    GeometryReader { area in
      let layout = WorkLayout(preferred: preferred, available: area.size.width)
      let full = store.inspector && store.inspectorExpanded
      let side = store.inspector ? (full ? area.size.width : layout.actual) : 0
      ZStack(alignment: .trailing) {
        ChatView(
          store: store, windowWidth: area.size.width + (store.sidebar ? WorkLayout.sidebar : 0),
          windowHeight: area.size.height
        )
        .padding(.trailing, layout.overlay || full ? 0 : side)
        .opacity(full ? 0 : 1).allowsHitTesting(!full).accessibilityHidden(full)
        if store.inspector {
          Inspector(store: store).id(store.selected)
            .frame(width: side).background(Color(nsColor: WorkChatColor.canvas))
            .overlay(alignment: .leading) {
              if !full {
                // An overlay alone gives Divider no stack axis, so it draws horizontally.
                HStack(spacing: 0) {
                  Divider()
                  Rectangle()
                    .fill(
                      Color.accentColor.opacity(
                        draggingDivider ? 0.55 : (hoveringDivider ? 0.30 : 0)))
                    .frame(width: 2)
                }
                  .frame(width: 7, alignment: .leading)
                  .contentShape(Rectangle())
                  .accessibilityElement()
                  .accessibilityLabel("检查器宽度")
                  .accessibilityValue("\(Int(layout.actual)) 点")
                  .accessibilityAdjustableAction { direction in
                    let next = layout.actual + (direction == .increment ? 20 : -20)
                    preferred = WorkLayout(preferred: next, available: area.size.width).actual
                  }
                  .onHover { inside in
                    if inside && !hoveringDivider {
                      hoveringDivider = true
                      NSCursor.resizeLeftRight.push()
                    } else if !inside && hoveringDivider {
                      hoveringDivider = false
                      NSCursor.pop()
                    }
                  }
                  .onDisappear {
                    if hoveringDivider {
                      hoveringDivider = false
                      NSCursor.pop()
                    }
                    draggingDivider = false
                    origin = nil
                  }
                  .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { event in
                      if origin == nil { origin = layout.actual }
                      draggingDivider = true
                      preferred = max(300, (origin ?? layout.actual) - event.translation.width)
                    }.onEnded { _ in
                      origin = nil
                      draggingDivider = false
                    })
              }
            }
        }
      }
    }
  }
}

// Connection actions and title dropdown share the header row. They never cover TextKit content.
struct ConversationHeader: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @State private var failed = false
  @State private var receipt: String?
  private var offline: Bool {
    row.database == nil && store.session == nil
  }
  var body: some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 12) {
        // Only controls determine whether the header needs a second row.
        titleGroup.frame(minWidth: 190, idealWidth: 190, maxWidth: .infinity, alignment: .leading)
        actions.fixedSize(horizontal: true, vertical: false)
      }.frame(minHeight: 40)
      VStack(alignment: .leading, spacing: 6) {
        titleGroup
        actions.frame(maxWidth: .infinity, alignment: .trailing)
      }.padding(.vertical, 8)
    }
    .padding(.leading, store.sidebar || !store.usesTaskSidebar ? 16 : 212)
    .padding(.trailing, 16)
    .onChange(of: store.session) { _, new in
      if new != nil { failed = false }
      if new != receipt { receipt = nil }
    }
  }

  private var titleGroup: some View {
    ViewThatFits(in: .horizontal) {
      titleAndServer.fixedSize()
      titleAndServer
    }
  }

  private var titleAndServer: some View {
    HStack(spacing: 8) {
      Menu {
        titleMenuItems
      } label: {
        HStack(spacing: 5) {
          Text(row.title.isEmpty ? "新任务" : row.title)
            .font(.body.weight(.semibold))
            .foregroundStyle(.primary)
            .lineLimit(1)
            .truncationMode(.tail)
            .frame(maxWidth: 280, alignment: .leading)
          Image(systemName: "chevron.down")
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
      }
      .menuStyle(.button)
      .buttonStyle(
        WorkHoverCardButtonStyle(
          cornerRadius: 7, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
          hoverBorderOpacity: 0))
      .menuIndicator(.hidden)
      .help((row.title.isEmpty ? "新任务" : row.title) + " · 对话操作")

      serverStatusPill
    }
  }

  private var serverHelp: String {
    if let db = row.database {
      return "\(db.name) (\(db.engine.uppercased()))"
    }
    guard let server = store.server else { return store.displayServer }
    let base = "\(server.username)@\(server.host):\(server.port)"
    if let session = store.session, let checks = store.skillChecks[session], !checks.isEmpty {
      return base + "\n已探测能力：" + checks.sorted().joined(separator: "、")
    }
    return base + (offline ? "\n未连接" : "\n已连接")
  }

  private var serverStatusPill: some View {
    HStack(spacing: 5) {
      if row.database == nil && store.connecting.contains(row.serverId) {
        ProgressView().controlSize(.mini)
      } else {
        Circle()
          .fill(
            row.database != nil || store.session != nil ? Color.green : Color.orange
          )
          .frame(width: 6, height: 6)
      }
      Text(store.displayServer)
        .font(.callout)
        .foregroundStyle(.secondary)
        .lineLimit(1)
        .truncationMode(.middle)
    }
    .help(serverHelp)
  }

  @ViewBuilder private var titleMenuItems: some View {
    Button(row.pinned ? "取消置顶" : "置顶", systemImage: row.pinned ? "pin.slash" : "pin") {
      store.edit(row.id) { $0.pinned.toggle() }
      store.showFeedback(row.pinned ? "已取消置顶" : "已置顶")
    }
    Button("重命名", systemImage: "pencil") { store.promptRename(row) }
    Button("分享与导出", systemImage: "square.and.arrow.up") { exportMarkdown() }
    Menu("复制", systemImage: "doc.on.doc") {
      Button("复制对话标题") {
        copyText(row.title)
        store.showFeedback("已复制标题")
      }
      if let answer = row.turns.last(where: { !$0.displayAnswer.isEmpty })?.displayAnswer {
        Button("复制最新回复") {
          copyText(answer)
          store.showFeedback("已复制回复")
        }
      }
      if let server = store.server {
        Button("复制服务器地址") {
          copyText("\(server.username)@\(server.host):\(server.port)")
          store.showFeedback("已复制地址")
        }
      }
      if !row.turns.isEmpty {
        Button("复制完整对话 (Markdown)") {
          copyText(store.exportMarkdown(row))
          store.showFeedback("已复制对话")
        }
      }
    }
    Divider()
    Button(
      store.unread.contains(row.id) ? "标记为已读" : "标记为未读",
      systemImage: store.unread.contains(row.id) ? "eye" : "eye.slash"
    ) {
      if store.unread.contains(row.id) {
        store.unread.remove(row.id)
      } else {
        store.unread.insert(row.id)
      }
    }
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
    Divider()
    Button("分叉", systemImage: "arrow.triangle.branch") { store.forkLatest(row) }
      .disabled(!row.turns.contains(where: { !$0.active }))
    if store.server != nil || row.database != nil {
      Button(
        row.database == nil ? "在此服务器新建任务" : "在此数据库新建任务", systemImage: "plus.square.on.square"
      ) { store.newHere(row) }
    }
    Divider()
    if !row.turns.isEmpty || !row.draft.isEmpty || store.uploads[row.id] != nil
      || store.media[row.id]?.isEmpty == false
    {
      Button("清空对话与附件", systemImage: "archivebox") { store.remove([row], clearOnly: true) }
    }
    Button("删除", systemImage: "trash", role: .destructive) { store.remove([row]) }
  }

  @ViewBuilder private var actions: some View {
    HStack(spacing: 10) {
      if store.copiedInChat?.owner == row.id {
        Text(store.feedbackLabel ?? "已复制")
          .font(.caption)
          .foregroundStyle(.secondary)
          .padding(.horizontal, 7)
          .padding(.vertical, 3)
          .background(Capsule().fill(Color.primary.opacity(0.06)))
      }
      if offline {
        if let server = store.server {
          if store.connecting.contains(server.id) {
            ProgressView().controlSize(.mini)
            Text("连接中…").foregroundStyle(.secondary)
          } else {
            Text(failed ? "连接失败" : "未连接")
              .foregroundStyle(failed ? Color.red : Color.secondary)
              .help("可查看历史，重连后继续执行")
            Button("编辑") {
              store.editingServer = server.id
              store.creating = true
            }
            .buttonStyle(.borderless)
            Button(failed ? "重试连接" : "重新连接") { reconnect(server) }
              .accessibilityIdentifier("work.reconnect")
          }
        } else {
          Text("原服务器不可用").foregroundStyle(.secondary)
          Button("选择服务器") { store.creating = true }.buttonStyle(.link)
        }
      } else if let receipt, receipt == store.session {
        Text("已重新连接").foregroundStyle(.secondary)
          .task(id: receipt) {
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            if self.receipt == receipt { self.receipt = nil }
          }
      }
      HStack(spacing: 6) {
        if !row.turns.isEmpty {
          Button("导出对话", systemImage: "square.and.arrow.up") { exportMarkdown() }
            .labelStyle(.iconOnly)
            .help("导出对话 Markdown")
        }
        if !row.turns.isEmpty {
          Button("历史与产物", systemImage: "list.bullet.clipboard") { store.history = true }
            .labelStyle(.iconOnly)
            .help("历史与产物  ⌘F")
        }
        if !store.inspector {
          Button("打开右栏", systemImage: "sidebar.right") { store.toggleInspector() }
            .labelStyle(.iconOnly)
            .help("打开右栏  ⌥⌘I")
        }
      }
      .buttonStyle(WorkHoverIconButtonStyle())
      .foregroundStyle(.secondary)
    }.font(.body)
  }

  private func exportMarkdown() {
    let markdown = store.exportMarkdown(row)
    let panel = NSSavePanel()
    panel.nameFieldStringValue = (row.title.isEmpty ? "bls-work-chat" : row.title) + ".md"
    if panel.runModal() == .OK, let url = panel.url {
      do {
        try markdown.write(to: url, atomically: true, encoding: .utf8)
        store.showFeedback("已导出")
      } catch {
        store.error = error.localizedDescription
      }
    }
  }

  private func reconnect(_ server: Server) {
    guard store.selected == row.id, !store.connecting.contains(server.id) else { return }
    failed = false
    store.perform {
      do {
        let session = try await store.connect(server)
        guard store.selected == row.id, store.session == session else { return }
        receipt = session
      } catch is CancellationError {
        return
      } catch {
        guard store.selected == row.id else { return }
        failed = true
        throw error
      }
    }
  }
}
