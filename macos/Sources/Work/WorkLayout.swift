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
                HStack(spacing: 0) { Divider() }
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
                    if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                  }
                  .gesture(
                    DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { event in
                      if origin == nil { origin = layout.actual }
                      preferred = max(300, (origin ?? layout.actual) - event.translation.width)
                    }.onEnded { _ in origin = nil })
              }
            }
        }
      }
    }
  }
}

// Connection actions share the breadcrumb row. They never cover TextKit content.
struct ConversationHeader: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @State private var failed = false
  @State private var receipt: String?
  private var offline: Bool {
    !row.isDemo && row.database == nil && store.session == nil
  }
  var body: some View {
    if !row.turns.isEmpty || offline || receipt != nil {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 12) {
          breadcrumb.frame(minWidth: 210, maxWidth: .infinity, alignment: .leading)
          actions.fixedSize(horizontal: true, vertical: false)
        }.frame(minHeight: 41)
        VStack(alignment: .leading, spacing: 6) {
          breadcrumb
          actions.frame(maxWidth: .infinity, alignment: .trailing)
        }.padding(.vertical, 9)
      }
      .padding(.horizontal, 17)
      .onChange(of: store.session) { _, new in
        if new != nil { failed = false }
        if new != receipt { receipt = nil }
      }
    }
  }
  private var breadcrumb: some View {
    HStack(spacing: 7) {
      Text(store.displayServer).foregroundStyle(.primary).truncationMode(.middle).help(
        store.displayServer)
      Text("/").foregroundStyle(.tertiary)
      Text(row.title).fontWeight(.medium).help(row.title)
      Spacer(minLength: 0)
    }.font(.body).lineLimit(1)
  }
  @ViewBuilder private var actions: some View {
    HStack(spacing: 12) {
      if store.copiedInChat?.owner == row.id {
        Text("已复制").font(.caption).foregroundStyle(.secondary)
      }
      if row.isDemo {
        Menu("本地演示", systemImage: "play.circle") {
          Button("重新演示") { store.startDemo() }
          Button("体验服务卡片", systemImage: "server.rack") { store.startServiceDemo() }
          Button("退出演示") { store.exitDemo() }
        }.fixedSize().menuStyle(.borderlessButton).help("演示不会连接服务器")
      } else if offline {
        if let server = store.server {
          if store.connecting.contains(server.id) {
            ProgressView().controlSize(.mini)
            Text("连接中…").foregroundStyle(.secondary)
          } else {
            Text(failed ? "连接失败" : "未连接")
              .foregroundStyle(failed ? Color.red : Color.primary)
              .help("可查看历史，重连后继续执行")
            Button("编辑服务器") {
              store.editingServer = server.id
              store.creating = true
            }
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
    }.font(.body)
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
