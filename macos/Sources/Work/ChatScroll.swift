import SwiftUI

// Store an anchor relative to the turn so paging older messages doesn't move the reader.
struct ReadingPosition {
  var turn: String
  var offset: CGFloat
  var windowSize: Int
  var windowEnd: Int?
}

@MainActor @Observable
final class ChatNavigation {
  @ObservationIgnored weak var scroll: TranscriptScrollView?
  @ObservationIgnored weak var latestButton: NSView?
  var away = false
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
  let timeline = MessageTimeline()
  private let motion = MotionFrames()
  private var destination: String?
  private var scrollingToEnd: Bool { motion.running && destination == nil }
  private var reloadTimeline = false
  private var hasLater: Bool { transcript?.windowEnd != nil }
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
      turn: pair.0, offset: offset - pair.1, windowSize: transcript?.windowSize ?? 32,
      windowEnd: transcript?.windowEnd)
  }
  func setup(_ co: Transcript.Coordinator, owner: String, navigation: ChatNavigation?) {
    self.owner = owner
    self.navigation = navigation
    navigation?.scroll = self
    transcript = co
    timeline.scroll = self
    timeline.frame = contentView.frame
    addSubview(timeline, positioned: .above, relativeTo: contentView)
    contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      self, selector: #selector(didScroll), name: NSView.boundsDidChangeNotification,
      object: contentView)
    NotificationCenter.default.addObserver(
      self, selector: #selector(didScroll), name: NSScrollView.didEndLiveScrollNotification,
      object: self)
  }
  override func tile() {
    super.tile()
    // NSScrollView owns the clip view's frame and lays out its subviews itself.
    if timeline.superview === self, timeline.frame != contentView.frame {
      timeline.frame = contentView.frame
      timeline.needsLayout = true
    }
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
    reloadTimeline = true
    anchors = co.mountedTurns.compactMap { turn in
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
    if sending { stopMotion() }
    defer {
      previousTurn = last?.id
      previousActive = last?.active == true
      restored = true
      updating = false
      publish()
    }
    // The display callback follows the current anchor while a stream reflows.
    guard !motion.running else { return }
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
  func stopMotion() {
    pendingFinish?.cancel()
    motion.stop()
    destination = nil
  }

  func selectTurn(at index: Int) {
    guard let co = transcript, co.turns.indices.contains(index), co.store?.selected == owner else {
      return
    }
    if index == co.turns.count - 1 {
      returnToLatest(smooth: true)
      return
    }
    stopMotion()
    pinned = false
    let id = co.turns[index].id
    let mounted = co.positions[id] != nil
    if !mounted { co.render(target: id) }
    jump(id, smooth: mounted)
  }

  func jump(_ id: String, smooth: Bool = false) {
    stopMotion()
    guard let y = targetOffset(id) else { return }
    pinned = false
    travel(to: y, turn: id, smooth: smooth)
  }

  private func targetOffset(_ id: String) -> CGFloat? {
    if let turn = anchors.first(where: { $0.0 == id }) {
      return min(maxOffset, turn.1 + 8)  // 12 pt above the prompt
    }
    guard let co = transcript, let range = co.positions[id], let view = co.view,
      let manager = view.layoutManager, let container = view.textContainer
    else { return nil }
    let rect = manager.boundingRect(
      forGlyphRange: manager.glyphRange(forCharacterRange: range, actualCharacterRange: nil),
      in: container)
    return min(maxOffset, max(0, rect.minY + view.textContainerOrigin.y - 20))
  }

  func returnToLatest(smooth: Bool = false) {
    stopMotion()
    if let view = transcript?.view, view.serviceOffset != nil {
      view.serviceOffset = nil
      view.sizeToFit()
    }
    transcript?.store?.focusedHistory = nil
    transcript?.store?.turnFocus = nil
    transcript?.store?.readingPositions[owner] = nil
    let needsTail = hasLater
    if needsTail, let co = transcript {
      co.windowEnd = nil
      co.windowSize = 32
      co.render(force: true)
    }
    pinned = true
    travel(to: maxOffset, turn: nil, smooth: smooth && !needsTail)
  }

  private func travel(to target: CGFloat, turn: String?, smooth: Bool) {
    let distance = abs(target - offset)
    guard smooth, distance > 1, window?.isVisible == true,
      !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    else {
      move(target)
      return
    }
    destination = turn
    let duration = min(0.36, 0.16 + 0.055 * log1p(distance / max(1, contentSize.height)))
    var elapsed = 0.0
    motion.start(in: self) { [weak self] dt in
      guard let self, self.window?.isVisible == true, self.navigation?.scroll === self,
        self.transcript?.store?.selected == self.owner
      else { return false }
      let end = turn.flatMap(self.targetOffset) ?? self.maxOffset
      let remaining = max(0.001, duration - elapsed)
      elapsed += dt
      let progress = min(1, dt / remaining)
      let step = 1 - pow(1 - progress, 3)
      self.move(elapsed >= duration ? end : self.offset + (end - self.offset) * step)
      return elapsed < duration
    }
    publish()
  }

  override func viewWillMove(toWindow window: NSWindow?) {
    if window == nil { stopMotion() }
    super.viewWillMove(toWindow: window)
  }
  override func setFrameSize(_ newSize: NSSize) {
    let shouldFollow = restored && pinned && followsReplies && !updating && !motion.running
    // AppKit may adjust the clip origin while reflowing a shorter viewport.
    // A reader at the top must still see the first line after resizing.
    let keepTop = restored && !pinned && offset <= 0.5 && !updating && !motion.running
    let old = updating
    updating = true
    super.setFrameSize(newSize)
    if shouldFollow { move(maxOffset) } else if keepTop { move(0) }
    updating = old
    publish()
  }
  override func scrollWheel(with event: NSEvent) {
    if event.scrollingDeltaY != 0 || (event.phase == .began && motion.running) {
      stopMotion()
      pinned = false
    }
    super.scrollWheel(with: event)
    if event.scrollingDeltaY > 0, offset < 24, let transcript,
      transcript.mountedTurns.startIndex > 0
    {
      pinned = false
      transcript.loadEarlier()
    } else if event.scrollingDeltaY < 0, gap <= 48 {
      if let co = transcript, let end = co.windowEnd {
        pinned = false
        co.windowEnd = end + 32 < co.turns.count ? end + 32 : nil
        co.windowSize = 64
        co.render(force: true)
      } else {
        pinned = true
      }
    }
    publish()
  }
  @objc func didScroll() {
    transcript?.view?.hideControls()
    transcript?.view?.highlightDisclosure(at: nil)
    guard !updating, restored else { return }
    if motion.running { stopMotion() }
    if hasLater || gap > 48 {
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
      let away = (self.hasLater || self.gap > 48) && !self.scrollingToEnd
      let first = self.transcript?.mountedTurns.startIndex ?? 0
      // Anchors include a 20 pt reading inset, so this samples 32 pt into the viewport.
      let local = self.anchors.lastIndex(where: { $0.1 <= self.offset + 12 }) ?? 0
      let active = self.anchors.isEmpty ? nil : first + local
      self.timeline.sync(current: active, reload: self.reloadTimeline)
      self.reloadTimeline = false
      if nav.away != away { nav.away = away }
      self.transcript?.view?.refreshPointer()
      self.remember()
    }
  }
}

extension Transcript.Coordinator {
  var mountedTurns: ArraySlice<Turn> {
    turns.prefix(windowEnd ?? turns.count).suffix(windowSize)
  }

  // Selecting the first turn of a long session must not typeset every newer
  // message. Keep overlap between adjacent pages to retain the reading anchor.
  func mount(_ index: Int) {
    guard !mountedTurns.indices.contains(index) else { return }
    if turns.count - index <= 64 {
      windowEnd = nil
      windowSize = min(64, max(32, turns.count - index))
    } else {
      windowEnd = index + 24
      windowSize = 32
    }
  }

  func loadEarlier() {
    let start = mountedTurns.startIndex
    guard start > 0 else { return }
    if windowSize >= 64 { windowEnd = start + 32 }
    windowSize = 64
    render(force: true)
  }
}

struct TranscriptControls: View {
  let navigation: ChatNavigation
  let running: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var hovering = false

  var body: some View {
    ZStack {
      if navigation.away {
        Button {
          navigation.latest()
        } label: {
          HStack(spacing: 6) {
            ZStack {
              if running && !hovering {
                ProgressView().controlSize(.small)
              } else {
                Image(systemName: "arrow.down").font(.body.weight(.medium))
              }
            }.frame(width: 16, height: 16)
            if running { Text("回到最新").font(.callout.weight(.medium)) }
          }
          .fixedSize()
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(running ? .capsule : .circle)
        .controlSize(.large)
        .workActionCursor()
        .background { LatestButtonRegion(navigation: navigation).allowsHitTesting(false) }
        .onHover { hovering = $0 }
        .onDisappear { hovering = false }
        .help("回到底部")
        .accessibilityLabel(running ? "回到最新" : "回到底部")
        .accessibilityIdentifier("work.bottom")
        .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 8)))
        .padding(.bottom, 16)
      }
    }
    .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: navigation.away)
    .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: hovering)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
  }
}

// The SwiftUI button floats above an AppKit scroll view. Pass its actual frame
// to TextKit so that a line scrolling underneath cannot claim its cursor.
private struct LatestButtonRegion: NSViewRepresentable {
  let navigation: ChatNavigation
  final class Region: NSView {
    weak var navigation: ChatNavigation?
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func resetCursorRects() { addCursorRect(visibleRect, cursor: .pointingHand) }
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if window != nil { navigation?.latestButton = self }
      invalidateTextCursor()
    }
    override func setFrameSize(_ newSize: NSSize) {
      super.setFrameSize(newSize)
      invalidateTextCursor()
    }
    override func setFrameOrigin(_ newOrigin: NSPoint) {
      super.setFrameOrigin(newOrigin)
      invalidateTextCursor()
    }
    func invalidateTextCursor() {
      if let view = navigation?.scroll?.documentView { view.window?.invalidateCursorRects(for: view) }
    }
  }
  func makeNSView(context: Context) -> Region {
    let region = Region()
    region.navigation = navigation
    return region
  }
  func updateNSView(_ view: Region, context: Context) {
    view.navigation = navigation
    navigation.latestButton = view
  }
  static func dismantleNSView(_ view: Region, coordinator: ()) {
    if view.navigation?.latestButton === view {
      view.navigation?.latestButton = nil
      view.invalidateTextCursor()
    }
  }
}
