import SwiftUI

struct ChatView: View {
  @Bindable var store: Workspace
  var windowWidth: CGFloat = 1280
  var windowHeight: CGFloat = 800
  var metrics: WorkChatMetrics {
    WorkChatMetrics(
      width: windowWidth, height: windowHeight, welcome: store.chat?.turns.isEmpty != false)
  }
  @State private var navigation = ChatNavigation()
  @AppStorage("followLatest") private var followLatest = true
  @AppStorage("showInternal") private var showInternal = false
  @AppStorage("replyFontSize") private var size = 14
  var body: some View {
    VStack(spacing: 0) {
      if let row = store.chat {
        ConversationHeader(store: store, row: row).id(row.id)
        VStack(spacing: 0) {
          if let id = store.focusedHistory, id != row.current?.id,
            let turn = row.turns.first(where: { $0.id == id })
          {
            HStack {
              Text("正在查看历史 · " + turn.prompt).lineLimit(1)
              Spacer()
              Button("回到最新") {
                navigation.latest()
              }
            }.font(.caption).controlSize(.small).padding(.horizontal, 22).padding(.bottom, 5)
          }
          if row.turns.isEmpty {
            Welcome(store: store)
          } else {
            GeometryReader { area in
              // The scroller belongs to the pane. Only the document contents share
              // the composer's column width and side margins.
              let margin = max(metrics.gutter, (area.size.width - metrics.column) / 2)
              Transcript(
                turns: row.turns, store: store, focus: store.turnFocus,
                columnWidth: area.size.width - 2 * margin, margin: margin,
                decision: store.snapshot?.pendingApproval ?? store.snapshot?.pendingQuestion,
                navigation: navigation, followLatest: followLatest, showInternal: showInternal,
                fontSize: CGFloat(size)
              ).id(row.id)
            }.frame(minHeight: 44, maxHeight: .infinity)
          }
          if let current = row.current, current.active {
            if let problem = store.cardFailures[current.id] {
              HStack(spacing: 8) {
                WorkIssue(problem)
                  .textSelection(.enabled)
                  .frame(maxWidth: .infinity, alignment: .leading)
                Button("关闭", systemImage: "xmark") {
                  store.cardFailures[current.id] = nil
                }
                .labelStyle(.iconOnly)
                .buttonStyle(WorkHoverIconButtonStyle(width: 22, height: 22, cornerRadius: 11))
                .foregroundStyle(.secondary)
                .help("关闭提示")
              }
              .padding(.horizontal, metrics.gutter)
              .padding(.bottom, 6)
            }
          }
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top).overlay {
          if !row.turns.isEmpty {
            TranscriptControls(navigation: navigation, store: store, row: row)
          }
        }
        if row.current?.active == true,
          let decision = store.snapshot?.pendingApproval ?? store.snapshot?.pendingQuestion,
          navigation.away
        {
          let isApproval = store.snapshot?.pendingApproval != nil
          let title =
            isApproval
            ? (decision["summary"].text.isEmpty ? "有操作等待你审批确认" : decision["summary"].text)
            : (decision["question"].text.isEmpty ? "有提问等待你回答" : decision["question"].text)
          Button {
            navigation.latest()
          } label: {
            HStack(spacing: 8) {
              Image(systemName: isApproval ? "shield.lefthalf.filled" : "questionmark.circle.fill")
                .foregroundStyle(isApproval ? Color.orange : Color.accentColor)
              Text(isApproval ? "等待审批：" : "等待回答：")
                .font(.caption.weight(.semibold))
              Text(title)
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
              Spacer(minLength: 4)
              Text("定位卡片")
                .font(.caption.weight(.medium))
                .foregroundStyle(Color.accentColor)
              Image(systemName: "arrow.down.circle")
                .foregroundStyle(Color.accentColor)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
          }
          .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 10, fillOpacity: 0.05, hoverFillOpacity: 0.09))
          .frame(maxWidth: metrics.column)
          .padding(.horizontal, metrics.gutter)
          .padding(.bottom, 6)
        }
        let tray = ComposerTray(store: store, row: row)
        tray.id(row.id).frame(maxWidth: metrics.column).padding(.horizontal, metrics.gutter)
        Composer(store: store, row: row, metrics: metrics).id(row.id).frame(
          maxWidth: metrics.column
        ).padding(.horizontal, metrics.gutter).padding(
          .top, metrics.welcome ? 0 : (tray.tabs.isEmpty ? 8 : 6))
      } else {
        Welcome(store: store)
        Composer(
          store: store,
          row: ExtremeWorkspace(id: "welcome", title: "", serverId: "", draft: store.initialDraft),
          metrics: metrics
        ).frame(maxWidth: metrics.column).padding(.horizontal, metrics.gutter)
      }
    }
    .overlay(alignment: .bottom) {
      if let row = store.chat {
        SendBubbleFlightOverlay(store: store, rowID: row.id, columnWidth: metrics.column, gutter: metrics.gutter)
      }
    }
    .sheet(item: $store.composeReview) { ComposeReviewSheet(store: store, review: $0) }
    .sheet(item: $store.review) { turn in
      let active = store.chat?.turns.first(where: { $0.id == turn.id }) ?? turn
      VStack(alignment: .leading) {
        HStack {
          Text("执行回执").font(.title2.bold())
          Spacer()
          Button("复制回执", systemImage: "doc.on.doc") {
            store.copyInChat(active.receiptMarkdown)
          }
          Button("完成") { store.review = nil }.keyboardShortcut(.cancelAction)
        }
        ScrollView {
          if let result = store.dbReplies[turn.id] { QueryResultCard(store: store, result: result) }
          ForEach(active.steps.indices, id: \.self) { i in
            if active.steps[i]["childRun"] != .null {
              ChildRunCard(store: store, taskID: active.id, step: active.steps[i])
            }
          }
          OperationHistory(store: store, turn: active)
          TurnDetails(turn: active).frame(maxWidth: .infinity, alignment: .leading).padding(
            .vertical, 10)
        }
      }.padding(22).frame(width: 540, height: 490)
    }
  }
}

struct Welcome: View {
  let store: Workspace

  private var starters: [(title: String, prompt: String, symbol: String)] {
    if let db = store.chat?.database {
      if db.engine == "redis" {
        return [
          ("扫描 Redis 键", "扫描 Redis 键，匹配模式 *", "key"),
          ("查看键分布", "检查键数量和过期时间分布", "chart.bar"),
        ]
      }
      return [
        ("查看数据库列表", "查看数据库列表", "cylinder"),
        ("查看表与库结构", "列出当前数据库和表结构", "tablecells"),
      ]
    }
    return [
      ("巡检服务器", "巡检这台服务器当前负载、磁盘、内存和关键进程状态", "stethoscope"),
      ("查看所有服务", "查看所有服务并展示经过核验的服务清单。", "server.rack"),
      ("排查错误日志", "检查系统与常用服务最近的错误日志", "text.alignleft"),
    ]
  }

  var body: some View {
    GeometryReader { area in
      ScrollView {
        VStack(spacing: 16) {
          VStack(spacing: 8) {
            Text("下一步，交给超能。").font(.largeTitle.weight(.semibold))
            Text(
              store.chat?.database != nil
                ? "描述查询目标，核对语句后执行。"
                : store.chat == nil
                  ? "选择或添加一台服务器，开始你的第一个超能运维任务。"
                  : "描述你想在 \(store.displayServer) 上完成的任务，或把文件拖到下方。"
            )
            .font(.body)
            .foregroundStyle(.secondary)
          }

          if store.chat == nil {
            VStack(spacing: 12) {
              Button("新建任务", systemImage: "plus") { store.creating = true }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
              if !store.servers.isEmpty || !store.databaseList.isEmpty {
                FlowChipLayout(spacing: 8, rowSpacing: 8) {
                  ForEach(store.servers.prefix(4)) { server in
                    Button {
                      store.openHere(server)
                    } label: {
                      Label(server.name, systemImage: "server.rack")
                        .font(.callout)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                    }
                    .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 999))
                  }
                  ForEach(Array(store.databaseList.prefix(2).enumerated()), id: \.offset) { _, db in
                    Button {
                      store.newDatabaseChat(db)
                    } label: {
                      Label(db["name"].text, systemImage: "cylinder")
                        .font(.callout)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                    }
                    .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 999))
                  }
                }
                .frame(maxWidth: 520)
              }
            }
            .padding(.top, 4)
          } else {
            FlowChipLayout(spacing: 8, rowSpacing: 8) {
              ForEach(starters, id: \.title) { item in
                Button {
                  store.draft = item.prompt
                  store.focusInput()
                } label: {
                  Label(item.title, systemImage: item.symbol)
                    .font(.callout)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                }
                .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 999))
              }
              if store.chat?.database != nil {
                Button {
                  store.inspect(.database)
                } label: {
                  Label("打开查询编辑器", systemImage: "terminal")
                    .font(.callout)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                }
                .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 999))
              } else {
                Button {
                  store.pickUpload(folder: true)
                } label: {
                  Label("上传本机文件夹", systemImage: "folder.badge.plus")
                    .font(.callout)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                }
                .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 999))
              }
            }
            .frame(maxWidth: 540)
            .padding(.top, 4)
          }
        }
        .multilineTextAlignment(.center)
        .padding(24)
        .frame(maxWidth: .infinity, minHeight: area.size.height, alignment: .center)
      }.scrollBounceBehavior(.basedOnSize)
    }
  }
}

extension Workspace {
  func copyInChat(_ text: String) {
    let board = NSPasteboard.general
    board.clearContents()
    guard board.setString(text, forType: .string) else {
      error = "无法写入剪贴板。"
      return
    }
    showFeedback("已复制")
  }
}

private struct JellyBubbleShape: Shape {
  /// > 0 stretches upward like a rising jelly drop pulled by gravity;
  /// < 0 squishes wide as it gathers trampoline height; 0 settles to a crisp bubble.
  var deform: CGFloat

  var animatableData: CGFloat {
    get { deform }
    set { deform = newValue }
  }

  func path(in rect: CGRect) -> Path {
    let r = min(16, min(rect.width, rect.height) * 0.48)
    let clamped = max(-0.45, min(0.85, deform))
    let topPinch = clamped > 0 ? clamped * 5.5 : -clamped * 3.5
    let bottomPinch = clamped > 0 ? clamped * 2.0 : clamped * 5.0
    let crownLift = clamped > 0 ? clamped * 6.5 : clamped * 3.0
    let baseSag = clamped > 0 ? clamped * 5.0 : -clamped * 2.5
    let sideBow = clamped > 0 ? -clamped * 4.0 : -clamped * 7.0

    let tl = CGPoint(x: rect.minX + topPinch, y: rect.minY)
    let tr = CGPoint(x: rect.maxX - topPinch, y: rect.minY)
    let br = CGPoint(x: rect.maxX - bottomPinch, y: rect.maxY)
    let bl = CGPoint(x: rect.minX + bottomPinch, y: rect.maxY)

    var p = Path()
    p.move(to: CGPoint(x: tl.x + r, y: tl.y))
    p.addQuadCurve(
      to: CGPoint(x: tr.x - r, y: tr.y),
      control: CGPoint(x: rect.midX, y: rect.minY - crownLift))
    p.addQuadCurve(to: CGPoint(x: tr.x, y: tr.y + r), control: tr)
    p.addQuadCurve(
      to: CGPoint(x: br.x, y: br.y - r),
      control: CGPoint(x: rect.maxX + sideBow, y: rect.midY))
    p.addQuadCurve(to: CGPoint(x: br.x - r, y: br.y), control: br)
    p.addQuadCurve(
      to: CGPoint(x: bl.x + r, y: bl.y),
      control: CGPoint(x: rect.midX, y: rect.maxY + baseSag))
    p.addQuadCurve(to: CGPoint(x: bl.x, y: bl.y - r), control: bl)
    p.addQuadCurve(
      to: CGPoint(x: tl.x, y: tl.y + r),
      control: CGPoint(x: rect.minX - sideBow, y: rect.midY))
    p.addQuadCurve(to: CGPoint(x: tl.x + r, y: tl.y), control: tl)
    p.closeSubpath()
    return p
  }
}

private struct SendBubbleFlightOverlay: View {
  let store: Workspace
  let rowID: String
  let columnWidth: CGFloat
  let gutter: CGFloat

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var active: SendLaunchEffect?
  @State private var offsetY: CGFloat = 0
  @State private var scaleX: CGFloat = 0.85
  @State private var scaleY: CGFloat = 0.72
  @State private var deform: CGFloat = -0.25
  @State private var tilt: Double = 0
  @State private var bubbleOpacity: Double = 0

  private var excerpt: String {
    guard let raw = active?.text else { return "" }
    let collapsed = raw.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    return collapsed.count > 64 ? String(collapsed.prefix(64)) + "…" : collapsed
  }

  var body: some View {
    GeometryReader { area in
      let width = min(columnWidth, max(240, area.size.width - gutter * 2))
      HStack {
        Spacer(minLength: 0)
        if active != nil, !reduceMotion {
          let shape = JellyBubbleShape(deform: deform)
          Text(excerpt)
            .font(.body)
            .foregroundStyle(Color(nsColor: WorkChatColor.body))
            .lineLimit(2)
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .frame(maxWidth: min(360, width * 0.74), alignment: .leading)
            .background(
              shape
                .fill(Color(nsColor: WorkChatColor.prompt))
                .background(shape.fill(Color(nsColor: WorkChatColor.bubbleFill)))
                .shadow(
                  color: Color.accentColor.opacity(0.14),
                  radius: 10,
                  y: 4)
            )
            .overlay(
              shape
                .stroke(Color.accentColor.opacity(0.28), lineWidth: 1)
            )
            .scaleEffect(x: scaleX, y: scaleY, anchor: .bottom)
            .rotationEffect(.degrees(tilt), anchor: .bottom)
            .offset(x: -10, y: offsetY)
            .opacity(bubbleOpacity)
        }
      }
      .frame(width: width, height: area.size.height, alignment: .bottomTrailing)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
    }
    .clipped()
    .allowsHitTesting(false)
    .accessibilityHidden(true)
    .onChange(of: store.sendLaunch) { _, next in
      guard let next, next.owner == rowID, !reduceMotion else { return }
      active = next
      offsetY = -12
      scaleX = 0.86
      scaleY = 0.72
      deform = -0.20
      tilt = 1.5
      bubbleOpacity = 0
      let launchedID = next.id
      Task { @MainActor in
        await Task.yield()
        guard active?.id == launchedID else { return }
        // Stage 1: Give initial height above composer while compressing like a loaded jelly.
        withAnimation(.spring(response: 0.16, dampingFraction: 0.62)) {
          offsetY = -48
          scaleX = 1.12
          scaleY = 0.82
          deform = -0.35
          tilt = 0
          bubbleOpacity = 1.0
        }
        try? await Task.sleep(for: .milliseconds(140))
        guard active?.id == launchedID else { return }
        // Stage 2: Elastic gravity push ("duang" launch) with organic jelly elongation.
        withAnimation(.spring(response: 0.25, dampingFraction: 0.54)) {
          offsetY = -134
          scaleX = 0.87
          scaleY = 1.24
          deform = 0.68
          tilt = -1.8
        }
        try? await Task.sleep(for: .milliseconds(180))
        guard active?.id == launchedID else { return }
        // Stage 3: Land on the page and jelly-wobble back to normal message bubble proportions.
        withAnimation(.spring(response: 0.24, dampingFraction: 0.46)) {
          offsetY = -150
          scaleX = 1.04
          scaleY = 0.94
          deform = -0.08
          tilt = 0.6
        }
        try? await Task.sleep(for: .milliseconds(130))
        guard active?.id == launchedID else { return }
        withAnimation(.easeOut(duration: 0.14)) {
          offsetY = -156
          scaleX = 1.0
          scaleY = 1.0
          deform = 0
          tilt = 0
          bubbleOpacity = 0
        }
        try? await Task.sleep(for: .milliseconds(150))
        if active?.id == launchedID {
          active = nil
        }
      }
    }
  }
}
