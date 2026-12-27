import SwiftUI

// TextKit owns the line break and scroll position. Each service list occupies a
// measured paragraph with a reusable native hosting view at the same origin.
@MainActor final class TranscriptCards {
  final class Slot {
    var revision: JSON = .null
    var location = 0
    var height: CGFloat = 0
    var width: CGFloat = 0
    var filtered = false
    var host: NSHostingView<AnyView>?
  }
  enum Key: Hashable {
    case service(ServiceKey)
    case result(String, UUID)
    case end(String)
    case wait(String, String)
    case approval(String, String)
    case question(String, String)
  }
  private var slots = [Key: Slot]()
  private var used = Set<Key>()
  private var scheduled = false
  private var serviceAnchor: (slot: Slot, top: CGFloat)?
  func begin() {
    used.removeAll()
    serviceAnchor = nil
  }
  func append(
    _ list: ServiceList, turn: Turn, to doc: NSMutableAttributedString, co: Transcript.Coordinator
  ) {
    guard let store = co.store else { return }
    let panel = store.panel(for: list, turn: turn)
    let key = Key.service(panel.key)
    let previous = slots[key]?.host?.frame
    insert(key, to: doc, co: co) { width in
      ServiceCard(store: store, panel: panel, compact: width < 520)
    }
    guard let slot = slots[key] else { return }
    let wasFiltered = slot.filtered
    slot.filtered = panel.filter != .all || !panel.query.isEmpty
    guard let previous, let visible = co.view?.visibleRect, previous.intersects(visible),
      previous.minY + slot.height > visible.minY
    else { return }
    // A status change can arrive through either the inline list or the inspector.
    // Only hold a card that's still on screen after filtering.
    if previous.width != slot.width
      || ((wasFiltered || slot.filtered) && previous.height != slot.height)
    {
      serviceAnchor = (slot, previous.minY - visible.minY)
    }
  }
  func pending(_ turn: Turn, to doc: NSMutableAttributedString, co: Transcript.Coordinator) {
    guard let store = co.store, store.chat?.current?.id == turn.id else { return }
    if let item = store.snapshot?.pendingApproval {
      insert(.approval(turn.id, item["callId"].text), to: doc, co: co, revision: item) { _ in
        AgentApprovalCard(store: store, item: item)
      }
    } else if let item = store.snapshot?.pendingQuestion {
      insert(.question(turn.id, item["questionId"].text), to: doc, co: co, revision: item) { _ in
        QuestionCard(store: store, item: item, taskID: turn.id)
      }
    }
  }
  func feedback(_ turn: Turn, to doc: NSMutableAttributedString, co: Transcript.Coordinator) {
    guard let store = co.store else { return }
    insert(.end(turn.id), to: doc, co: co, revision: .string(turn.status + (turn.failureReason ?? "") + turn.answer)) { _ in
      EndFeedback(store: store, turn: turn)
    }
  }
  func result(_ turn: Turn, to doc: NSMutableAttributedString, co: Transcript.Coordinator) {
    guard let store = co.store, let result = store.dbReplies[turn.id] else { return }
    insert(.result(turn.id, result.id), to: doc, co: co) { _ in
      QueryResultCard(store: store, result: result)
    }
  }
  func wait(
    _ turn: Turn, label: String, to doc: NSMutableAttributedString, co: Transcript.Coordinator
  ) {
    insert(.wait(turn.id, label), to: doc, co: co, revision: .int(Int64(turn.steps.count))) { _ in
      TurnWait(label: label, turn: turn, store: co.store)
    }
  }
  private func insert<Content: View>(
    _ key: Key, to doc: NSMutableAttributedString, co: Transcript.Coordinator,
    revision: JSON = .null, @ViewBuilder content: (CGFloat) -> Content
  ) {
    guard let view = co.view else { return }
    guard used.insert(key).inserted else { return }
    let slot = slots[key] ?? Slot()
    slots[key] = slot
    let width = max(220, co.columnWidth > 0 ? co.columnWidth : view.bounds.width - 10)
    if slot.host == nil || abs(width - slot.width) > 0.5 || slot.revision != revision {
      slot.revision = revision
      slot.width = width
      let body = AnyView(
        content(width)
          .environment(\.inTranscriptCard, true)
          .frame(width: width)
          .fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) {
            [weak self, weak co, weak slot] h in
            guard let self, let slot, let co, slot.width == width, h > 2,
              abs(ceil(h) - slot.height) > 0.5
            else { return }
            slot.height = ceil(h)
            self.requestLayout(co)
          }
          // Keep the controls at the top while TextKit still has the old line height.
          .frame(minHeight: 0, maxHeight: .infinity, alignment: .topLeading))
      if let host = slot.host {
        host.rootView = body
      } else {
        let host = CardHostingView(rootView: body)
        switch key {
        case .approval, .question: host.decision = true
        default: break
        }
        host.sizingOptions = [.intrinsicContentSize]
        slot.host = host
        view.addSubview(host)
      }
      if let measured = slot.host?.fittingSize.height, measured > 32 {
        slot.height = ceil(measured)
      } else {
        slot.height = max(32, slot.height)
      }
    }
    slot.location = doc.length
    let p = NSMutableParagraphStyle()
    p.minimumLineHeight = slot.height + 18
    p.maximumLineHeight = slot.height + 18
    p.paragraphSpacing = 10
    doc.append(
      NSAttributedString(
        string: " \n", attributes: [.font: NSFont.systemFont(ofSize: 1), .paragraphStyle: p]))
  }
  func requestLayout(_ co: Transcript.Coordinator) {
    guard !scheduled else { return }
    scheduled = true
    DispatchQueue.main.async { [weak self, weak co] in
      self?.scheduled = false
      co?.render(force: true, reflow: true)
    }
  }
  func position(_ view: TranscriptView) {
    for key in slots.keys.filter({ !used.contains($0) }) {
      slots.removeValue(forKey: key)?.host?.removeFromSuperview()
    }
    guard !slots.isEmpty, let manager = view.layoutManager, let container = view.textContainer
    else { return }
    manager.ensureLayout(for: container)
    for slot in slots.values {
      let index = manager.glyphIndexForCharacter(at: slot.location)
      guard index < manager.numberOfGlyphs else { continue }
      let rect = manager.lineFragmentRect(forGlyphAt: index, effectiveRange: nil)
      let frame = NSRect(
        x: view.textContainerOrigin.x + container.lineFragmentPadding,
        y: rect.minY + view.textContainerOrigin.y + 7,
        width: slot.width, height: slot.height)
      slot.host?.frame = frame
      if let anchor = serviceAnchor, slot === anchor.slot {
        // Text above the card can wrap differently when the inspector changes width.
        let offset = max(0, frame.minY - anchor.top)
        view.serviceOffset = offset
        if let scroll = view.enclosingScrollView {
          let height = offset + scroll.contentSize.height
          if height > view.frame.height {
            view.setFrameSize(NSSize(width: view.frame.width, height: height))
          }
        }
      }
    }
  }
}

// SwiftUI keyboard equivalents normally match throughout a window. Keep decision
// keys local to this card, including when AppKit has a field editor or sheet up.
@MainActor final class CardHostingView: NSHostingView<AnyView> {
  // A disabled button inside a clickable card takes precedence over its
  // background. Search fields and AppKit controls are resolved by hitTest.
  func actionCursor(at location: NSPoint) -> NSCursor {
    var closest: ActionCursorArea.Area?
    var size = CGFloat.infinity
    func visit(_ view: NSView) {
      guard !view.isHidden, view.alphaValue > 0,
        view.bounds.contains(view.convert(location, from: nil)) else { return }
      if let area = view as? ActionCursorArea.Area {
        let surface = area.bounds.width * area.bounds.height
        if surface < size {
          closest = area
          size = surface
        }
      } else {
        for child in view.subviews { visit(child) }
      }
    }
    visit(self)
    return closest?.enabled == true ? .pointingHand : .arrow
  }

  var decision = false
  weak var handler: DecisionKeys.Target?
  override var acceptsFirstResponder: Bool { decision || super.acceptsFirstResponder }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    guard decision else { return }
    DispatchQueue.main.async { [weak self] in
      guard let self, let window = self.window, window.attachedSheet == nil,
        window.firstResponder === window, !self.isHiddenOrHasHiddenAncestor
      else { return }
      window.makeFirstResponder(self)
    }
  }
  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if decision {
      guard let window, window.attachedSheet == nil, !isHiddenOrHasHiddenAncestor,
        let view = window.firstResponder as? NSView,
        view === self || view.isDescendant(of: self),
        !(view is NSTextView), !event.isARepeat
      else { return false }
    }
    if decision, let handler {
      let flags = event.modifierFlags.intersection([.command, .control, .shift, .option])
      if flags == .command || flags == .control {
        if [36, 76].contains(event.keyCode) { return handler.handle(.submit) }
      } else if flags.isEmpty {
        if let n = Int(event.charactersIgnoringModifiers ?? ""), (1...9).contains(n) {
          return handler.handle(.choice(n - 1))
        }
        if event.keyCode == 53 { return handler.handle(.escape) }
        if event.keyCode == 125 || event.keyCode == 126 {
          return handler.handle(.move(event.keyCode == 125 ? 1 : -1))
        }
      }
    }
    return super.performKeyEquivalent(with: event)
  }
}

struct DecisionKeys: NSViewRepresentable {
  enum Action {
    case choice(Int)
    case move(Int)
    case submit, escape
  }
  let handle: (Action) -> Bool
  final class Target: NSView {
    var handle: (Action) -> Bool = { _ in false }
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      var current = superview
      while let view = current {
        if let host = view as? CardHostingView {
          host.handler = self
          break
        }
        current = view.superview
      }
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
  }
  func makeNSView(context: Context) -> Target { Target() }
  func updateNSView(_ view: Target, context: Context) { view.handle = handle }
}
