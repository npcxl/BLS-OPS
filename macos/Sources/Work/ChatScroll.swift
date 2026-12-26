import SwiftUI

// Store an anchor relative to the turn so paging older messages doesn't move the reader.
struct ReadingPosition {
  var turn: String
  var offset: CGFloat
  var windowSize: Int
}

@MainActor @Observable
final class ChatNavigation {
  @ObservationIgnored weak var scroll: TranscriptScrollView?
  var away = false
  var active = ""
  var overflowing = false
  func latest() {
    scroll?.returnToLatest(smooth: true)
  }
}

final class TranscriptScrollView: NSScrollView {
  weak var navigation: ChatNavigation?
  weak var transcript: Transcript.Coordinator?
  var owner = ""
  var followsReplies = true
  private(set) var pinned = true
  private var updating = false
  private var delivering = false
  private var scrollingToEnd = false
  private var pendingFinish: Task<Void, Never>?
  private var anchors: [(String, CGFloat)] = []
  private var restored = false
  private var previousTurn: String?
  private var previousActive = false
  var maxOffset: CGFloat { max(0, (documentView?.frame.height ?? 0) - contentSize.height) }
  var offset: CGFloat { max(0, contentView.bounds.minY) }
  var gap: CGFloat { max(0, maxOffset - offset) }
  var position: ReadingPosition? {
    guard !pinned, let pair = anchors.last(where: { $0.1 <= offset + 1 }) ?? anchors.first else {
      return nil
    }
    return ReadingPosition(
      turn: pair.0, offset: offset - pair.1, windowSize: transcript?.windowSize ?? 32)
  }
  func setup(_ co: Transcript.Coordinator, owner: String, navigation: ChatNavigation?) {
    self.owner = owner
    self.navigation = navigation
    navigation?.scroll = self
    transcript = co
    contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      self, selector: #selector(didScroll), name: NSView.boundsDidChangeNotification,
      object: contentView)
    NotificationCenter.default.addObserver(
      self, selector: #selector(didScroll), name: NSScrollView.didEndLiveScrollNotification,
      object: self)
  }
  func startLayout() { updating = true }
  func finishLayout(preserving old: ReadingPosition?, force: Bool) {
    guard let co = transcript, let view = co.view, let manager = view.layoutManager,
      let container = view.textContainer
    else {
      updating = false
      return
    }
    manager.ensureLayout(for: container)
    let start = view.textContainerOrigin.y
    anchors = co.turns.suffix(co.windowSize).compactMap { turn in
      guard let range = co.positions[turn.id], range.location < (view.textStorage?.length ?? 0)
      else { return nil }
      let index = manager.glyphIndexForCharacter(at: range.location)
      guard index < manager.numberOfGlyphs else { return nil }
      return (
        turn.id,
        max(0, manager.lineFragmentRect(forGlyphAt: index, effectiveRange: nil).minY + start - 20)
      )
    }
    let last = co.turns.last
    let sending = previousTurn != last?.id && last?.active == true
    let saved = restored ? nil : co.store?.readingPositions[owner]
    let keep = saved ?? old
    if let offset = view.serviceOffset, !sending {
      pendingFinish?.cancel()
      move(offset)
      pinned = pinned && gap <= 48
    } else if let keep, let y = anchors.first(where: { $0.0 == keep.turn })?.1,
      !sending || !restored || force
    {
      pinned = false
      move(y + keep.offset)
    } else if !restored || sending
      || (pinned && followsReplies && !force && view.selectedRange().length == 0)
    {
      pinned = true
      if !restored || sending || gap >= 16 || !previousActive || last?.active != true {
        move(maxOffset)
      } else if gap > 0 {
        pendingFinish?.cancel()
        pendingFinish = Task { [weak self] in
          try? await Task.sleep(for: .milliseconds(90))
          guard let self, !Task.isCancelled, self.pinned, self.followsReplies else { return }
          self.move(self.maxOffset)
        }
      }
    } else if gap > 0 {
      pinned = false
    }
    previousTurn = last?.id
    previousActive = last?.active == true
    restored = true
    updating = false
    publish()
  }
  func move(_ y: CGFloat) {
    let old = updating
    updating = true
    contentView.scroll(to: NSPoint(x: 0, y: min(max(0, y), maxOffset)))
    reflectScrolledClipView(contentView)
    updating = old
    publish()
  }
  func remember() {
    guard let store = transcript?.store, !owner.isEmpty, restored else { return }
    store.readingPositions[owner] = position
    store.expandedRows[owner] = transcript?.expanded
  }
  func jump(_ id: String) {
    guard let co = transcript, let range = co.positions[id], let view = co.view,
      let manager = view.layoutManager, let container = view.textContainer
    else { return }
    let rect = manager.boundingRect(
      forGlyphRange: manager.glyphRange(forCharacterRange: range, actualCharacterRange: nil),
      in: container)
    pendingFinish?.cancel()
    move(rect.minY + view.textContainerOrigin.y - 20)
    pinned = gap <= 1
    publish()
  }
  func returnToLatest(smooth: Bool = false) {
    pendingFinish?.cancel()
    if let view = transcript?.view, view.serviceOffset != nil {
      view.serviceOffset = nil
      view.sizeToFit()
    }
    transcript?.store?.focusedHistory = nil
    transcript?.store?.turnFocus = nil
    transcript?.store?.readingPositions[owner] = nil
    pinned = true
    if smooth, window?.isVisible == true,
      !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, gap > 48
    {
      scrollingToEnd = true
      publish()
      NSAnimationContext.runAnimationGroup { context in
        context.duration = 0.19
        contentView.animator().setBoundsOrigin(NSPoint(x: 0, y: maxOffset))
      } completionHandler: { [weak self] in
        Task { @MainActor in
          guard let self, self.scrollingToEnd else { return }
          self.scrollingToEnd = false
          self.move(self.maxOffset)
        }
      }
    } else {
      move(maxOffset)
    }
  }
  override func setFrameSize(_ newSize: NSSize) {
    let shouldFollow = restored && pinned && followsReplies && !updating
    // AppKit may adjust the clip origin while reflowing a shorter viewport.
    // A reader at the top must still see the first line after resizing.
    let keepTop = restored && !pinned && offset <= 0.5 && !updating && !scrollingToEnd
    let old = updating
    updating = true
    super.setFrameSize(newSize)
    if shouldFollow { move(maxOffset) } else if keepTop { move(0) }
    updating = old
    publish()
  }
  override func scrollWheel(with event: NSEvent) {
    if event.scrollingDeltaY > 0 && maxOffset > 0 {
      if scrollingToEnd {
        scrollingToEnd = false
        contentView.setBoundsOrigin(contentView.bounds.origin)
      }
      pinned = false
      pendingFinish?.cancel()
    }
    super.scrollWheel(with: event)
    if event.scrollingDeltaY > 0, offset < 24, let transcript,
      transcript.windowSize < transcript.turns.count
    {
      pinned = false
      transcript.windowSize += 32
      transcript.render(force: true)
    }
    if event.scrollingDeltaY < 0 && gap <= 48 { pinned = true }
    publish()
  }
  @objc func didScroll() {
    transcript?.view?.hideControls()
    transcript?.view?.highlightDisclosure(at: nil)
    guard !updating, restored, !scrollingToEnd else { return }
    if gap > 48 {
      pinned = false
      pendingFinish?.cancel()
    } else if gap <= 1 || NSApp.currentEvent?.type != .scrollWheel {
      pinned = true
    }
    publish()
  }
  func publish() {
    guard !delivering, restored else { return }
    delivering = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.delivering = false
      guard let nav = self.navigation, nav.scroll === self else { return }
      let away = self.gap > 48 && !self.scrollingToEnd
      let visible = self.maxOffset > 1
      let key =
        self.pinned && !away
        ? self.anchors.last?.0 : self.anchors.last(where: { $0.1 <= self.offset + 50 })?.0
      if nav.away != away { nav.away = away }
      if nav.overflowing != visible { nav.overflowing = visible }
      if nav.active != key ?? "" { nav.active = key ?? "" }
      self.remember()
    }
  }
}

struct TranscriptControls: View {
  let navigation: ChatNavigation
  let store: Workspace
  let row: ExtremeWorkspace
  @State private var hovering = false
  @State private var hovered: String?
  @State private var hoveringBottom = false
  @FocusState private var focused: String?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  var body: some View {
    ZStack(alignment: .bottom) {
      if navigation.overflowing && row.turns.count > 1 {
        GeometryReader { proxy in
          let active = hovering || focused != nil
          HStack(spacing: 6) {
            ScrollViewReader { scroll in
              ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(spacing: 0) {
                  ForEach(Array(row.turns.enumerated()), id: \.element.id) { n, turn in
                    Button {
                      if turn.id == row.current?.id {
                        navigation.latest()
                      } else {
                        store.turnFocus = turn.id
                      }
                    } label: {
                      Image(systemName: navigation.active == turn.id ? "equal" : "minus")
                        .imageScale(.small)
                        .foregroundStyle(
                          navigation.active == turn.id || hovered == turn.id
                            ? Color.accentColor : .secondary
                        )
                        .frame(width: 22, height: 22).contentShape(Rectangle())
                    }.id(turn.id).buttonStyle(.plain).focused($focused, equals: turn.id)
                      .onHover { inside in
                        if inside { hovered = turn.id } else if hovered == turn.id { hovered = nil }
                      }
                      .accessibilityLabel("第 \(n+1) 轮 " + String(turn.prompt.prefix(60)))
                  }
                }
              }.frame(
                width: 22, height: min(proxy.size.height * 0.75, CGFloat(row.turns.count) * 22)
              )
              .onChange(of: navigation.active) { _, id in
                if !hovering { scroll.scrollTo(id, anchor: .center) }
              }
            }
            if let key = hovered ?? focused, let turn = row.turns.first(where: { $0.id == key }) {
              VStack(alignment: .leading, spacing: 6) {
                Text(turn.prompt.isEmpty ? "新任务" : turn.prompt).lineLimit(2).font(
                  .callout.weight(.medium))
                if !turn.displayAnswer.isEmpty || turn.active {
                  Text(turn.displayAnswer.isEmpty ? "回复中" : turn.displayAnswer).lineLimit(3).font(
                    .caption
                  ).foregroundStyle(.secondary)
                }
              }.padding(12).frame(width: min(260, proxy.size.width - 40), alignment: .leading)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
                .overlay(
                  RoundedRectangle(cornerRadius: 10)
                    .stroke(Color.primary.opacity(0.10), lineWidth: 1)
                )
                .shadow(color: Color.black.opacity(0.10), radius: 8, y: 3)
                .allowsHitTesting(false)
            }
          }.frame(maxHeight: .infinity).opacity(active ? 1 : 0)
        }.onContinuousHover { phase in
          if case .active(let point) = phase {
            hovering = point.x <= 87
          } else {
            hovering = false
            hovered = nil
          }
        }
      }
      if navigation.away {
        let running = row.current?.active == true
        Button {
          navigation.latest()
        } label: {
          Group {
            if running && !hoveringBottom {
              ProgressView()
                .controlSize(.small)
                .frame(width: 18, height: 18)
            } else if hoveringBottom {
              Label("回到最新", systemImage: "arrow.down")
                .font(.callout.weight(.medium))
                .frame(height: 18)
            } else {
              Image(systemName: "arrow.down")
                .font(.system(size: 12, weight: .semibold))
                .frame(width: 18, height: 18)
            }
          }
          .fixedSize()
          .contentTransition(.opacity)
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.capsule)
        .controlSize(.regular)
        .onHover { inside in
          withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) {
            hoveringBottom = inside
          }
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: running)
        .transition(.opacity.combined(with: .scale(scale: 0.9)))
        .help(running ? "回到最新" : "回到底部")
        .accessibilityLabel(running ? "回到最新" : "回到底部")
        .accessibilityIdentifier("work.bottom")
        .padding(.bottom, 16)
      }
    }
    .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: navigation.away)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
  }
}
