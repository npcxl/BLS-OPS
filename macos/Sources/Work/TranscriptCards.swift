import SwiftUI

// TextKit owns the line break and scroll position. Each service list occupies a
// measured paragraph with a reusable native hosting view at the same origin.
@MainActor final class TranscriptCards {
  final class Slot {
    var revision: JSON = .null
    var location = 0
    var height: CGFloat = 0
    var width: CGFloat = 0
    var host: NSHostingView<AnyView>?
  }
  enum Key: Hashable {
    case service(ServiceKey)
    case approval(String, String)
    case question(String, String)
  }
  private var slots = [Key: Slot]()
  private var used = Set<Key>()
  private var scheduled = false
  func begin() { used.removeAll() }
  func append(
    _ list: ServiceList, turn: Turn, to doc: NSMutableAttributedString, co: Transcript.Coordinator
  ) {
    guard let store = co.store else { return }
    let panel = store.panel(for: list, turn: turn)
    insert(.service(panel.key), to: doc, co: co) { width in
      ServiceCard(store: store, panel: panel, compact: width < 555)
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
  private func insert<Content: View>(
    _ key: Key, to doc: NSMutableAttributedString, co: Transcript.Coordinator,
    revision: JSON = .null, @ViewBuilder content: (CGFloat) -> Content
  ) {
    guard let view = co.view else { return }
    guard used.insert(key).inserted else { return }
    let slot = slots[key] ?? Slot()
    slots[key] = slot
    let width = max(
      220,
      (co.layoutWidth > 0 ? co.layoutWidth : view.bounds.width) - 2 * view.textContainerInset.width
        - 10)
    if slot.host == nil || abs(width - slot.width) > 0.5 || slot.revision != revision {
      slot.revision = revision
      slot.width = width
      let body = AnyView(
        content(width)
          .frame(width: width)
          .fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) {
            [weak self, weak co, weak slot] h in
            guard let self, let slot, let co, slot.width == width, h > 2,
              abs(ceil(h) - slot.height) > 0.5
            else { return }
            slot.height = ceil(h)
            self.requestLayout(co)
          })
      if let host = slot.host {
        host.rootView = body
      } else {
        let host = NSHostingView(rootView: body)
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
        x: view.textContainerOrigin.x + 5, y: rect.minY + view.textContainerOrigin.y + 7,
        width: slot.width, height: slot.height)
      slot.host?.frame = frame
    }
  }
}
