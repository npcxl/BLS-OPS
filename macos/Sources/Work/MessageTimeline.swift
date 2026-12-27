import SwiftUI

private struct TimelinePreview: View {
  let question: String
  let answer: String

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(question).font(.callout.weight(.medium)).lineLimit(2)
      if !answer.isEmpty {
        Text(answer).font(.callout).foregroundStyle(.secondary).lineLimit(3)
      }
    }
    .frame(width: 240, alignment: .leading)
    .padding(12)
    .background(.thickMaterial, in: .rect(cornerRadius: 10))
    .fixedSize()
    .accessibilityHidden(true)
  }
}

/// A real button keeps the full hit area, focus ring, and VoiceOver action while
/// only the two-point mark changes length. No text layout on pointer movement.
final class TimelineTick: NSButton {
  weak var rail: MessageTimeline?
  var turnIndex = -1
  var strength: CGFloat = 0
  var emphasized = false
  var current = false
  override var acceptsFirstResponder: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    let color: NSColor = current || emphasized ? .controlAccentColor : .labelColor
    color.withAlphaComponent(current || emphasized ? 1 : 0.36 + 0.34 * strength).setFill()
    let bar = NSRect(x: 0, y: 4, width: 5 + 11 * strength, height: 2)
    NSBezierPath(roundedRect: bar, xRadius: 1, yRadius: 1).fill()
  }
  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    rail?.focus(self)
    return true
  }
  override func resignFirstResponder() -> Bool {
    guard super.resignFirstResponder() else { return false }
    rail?.focus(nil)
    return true
  }
  override func keyDown(with event: NSEvent) {
    switch event.keyCode {
    case 36, 76, 49: if !event.isARepeat { performClick(nil) }
    case 125: rail?.focusNeighbor(of: self, delta: 1)
    case 126: rail?.focusNeighbor(of: self, delta: -1)
    case 53: window?.makeFirstResponder(rail?.scroll?.documentView)
    default: super.keyDown(with: event)
    }
  }
}

private final class TickColumn: NSView {
  override var isFlipped: Bool { true }
}

/// Sits on top of the clip view. Only the 20 pt column handles clicks. The
/// surrounding proximity area and the read-only preview pass all events through.
@MainActor final class MessageTimeline: NSView {
  weak var scroll: TranscriptScrollView?
  override var isFlipped: Bool { true }
  private let column = TickColumn()
  private let frames = MotionFrames()
  private var tracking: NSTrackingArea?
  private var point: NSPoint?
  private weak var focused: TimelineTick?
  private var hover: Int?
  private var preview: NSHostingView<TimelinePreview>?
  private var previewTask: Task<Void, Never>?
  private(set) var previewIndex: Int?
  private(set) var ticks = [TimelineTick]()
  private(set) var indices = [Int]()
  private(set) var active: Int?
  private(set) var offset: CGFloat = 0
  private var total = 0
  private var reveal: CGFloat = 0
  private var edgeSpeed: CGFloat = 0
  private var available: Bool { bounds.width >= 360 && total > 0 && bounds.height > 0 }
  private var near: Bool { point != nil || focused != nil }
  private var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
  private var extent: CGFloat { CGFloat(indices.count) * TimelineScale.pitch + 40 }
  private var maxOffset: CGFloat { max(0, extent - bounds.height) }
  private var start: CGFloat { max(0, (bounds.height - extent) / 2).rounded() + 20 - offset }
  private var turns: [Turn] { scroll?.transcript?.turns ?? [] }

  init() {
    super.init(frame: .zero)
    column.alphaValue = 0
    addSubview(column)
    setAccessibilityElement(false)
    setAccessibilityIdentifier("work.timeline")
  }
  required init?(coder: NSCoder) { nil }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let tracking { removeTrackingArea(tracking) }
    let area = NSTrackingArea(
      rect: .zero,
      options: [.activeInKeyWindow, .inVisibleRect, .mouseEnteredAndExited, .mouseMoved],
      owner: self)
    addTrackingArea(area)
    tracking = area
  }
  override func viewWillMove(toWindow window: NSWindow?) {
    NotificationCenter.default.removeObserver(
      self, name: NSWindow.didResignKeyNotification, object: nil)
    if let window {
      NotificationCenter.default.addObserver(
        self, selector: #selector(reset), name: NSWindow.didResignKeyNotification, object: window)
    } else {
      reset()
    }
    super.viewWillMove(toWindow: window)
  }
  @objc func reset() {
    frames.stop()
    point = nil
    hover = nil
    focused = nil
    edgeSpeed = 0
    reveal = 0
    column.alphaValue = 0
    dismissPreview()
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard available, near, let pos = index(at: convert(point, from: superview)) else { return nil }
    return ticks[pos]
  }
  override func resetCursorRects() {
    guard available else { return }
    addCursorRect(
      NSRect(x: 4, y: start, width: 20, height: extent - 40).intersection(bounds),
      cursor: .pointingHand)
  }
  override func layout() {
    super.layout()
    guard available else {
      reset()
      return
    }
    offset = min(offset, maxOffset)
    if !near { ensureVisible(active) }
    placeTicks()
    updateHover()
  }

  func sync(current: Int?, reload: Bool) {
    let count = turns.count
    guard reload || total != count || active != current else { return }
    total = count
    active = current
    let sampled = TimelineScale.samples(count: count, current: current)
    let changed = indices != sampled
    if changed || reload {
      indices = sampled
      while ticks.count > sampled.count { ticks.removeLast().removeFromSuperview() }
      for (slot, index) in sampled.enumerated() {
        if slot == ticks.count {
          let tick = TimelineTick(frame: .zero)
          tick.isBordered = false
          tick.rail = self
          tick.tag = slot
          tick.target = self
          tick.action = #selector(selectTick(_:))
          tick.setAccessibilityRole(.button)
          column.addSubview(tick)
          ticks.append(tick)
        }
        let turn = turns[index]
        let tick = ticks[slot]
        if tick.identifier?.rawValue != turn.id || tick.turnIndex != index {
          tick.turnIndex = index
          tick.identifier = NSUserInterfaceItemIdentifier(turn.id)
          tick.setAccessibilityLabel("跳到第 \(index + 1) 轮，" + TimelineScale.question(turn.prompt))
        }
      }
      if let previewIndex, !sampled.contains(previewIndex) { dismissPreview() }
      if changed { needsLayout = true }
    }
    guard available else {
      reset()
      return
    }
    if !near { ensureVisible(current) }
    placeTicks()
    updateHover()
    if reload, let previewIndex { showPreview(previewIndex) }
  }

  private func ensureVisible(_ index: Int?) {
    guard let index, let pos = indices.firstIndex(of: index) else { return }
    let top = start + CGFloat(pos) * TimelineScale.pitch
    let bottom = top + TimelineScale.pitch
    if top < 10 {
      offset = max(0, offset + top - 10)
    } else if bottom > bounds.height - 10 {
      offset = min(maxOffset, offset + bottom - bounds.height + 10)
    }
  }

  private func placeTicks() {
    let x = reduced ? 4 : 4 * column.alphaValue
    let frame = NSRect(x: x, y: 0, width: 20, height: bounds.height)
    if column.frame != frame { column.frame = frame }
    for (i, tick) in ticks.enumerated() {
      let y = (start + CGFloat(i) * TimelineScale.pitch).rounded()
      let frame = NSRect(x: 0, y: y, width: 20, height: TimelineScale.pitch)
      if tick.frame != frame { tick.frame = frame }
      let fade = min(1, max(0, (y + 5) / 48))
      if tick.alphaValue != fade { tick.alphaValue = fade }
    }
    positionPreview()
  }
  private func index(at point: NSPoint) -> Int? {
    guard (4..<24).contains(point.x), bounds.contains(point) else { return nil }
    let i = Int(floor((point.y - start) / TimelineScale.pitch))
    return indices.indices.contains(i) ? i : nil
  }
  @objc private func selectTick(_ tick: TimelineTick) {
    guard indices.indices.contains(tick.tag), let scroll else { return }
    let index = indices[tick.tag]
    guard turns.indices.contains(index), turns[index].id == tick.identifier?.rawValue else {
      return
    }
    scroll.selectTurn(at: index)
  }
  func focus(_ tick: TimelineTick?) {
    focused = tick
    if let tick, indices.indices.contains(tick.tag) {
      ensureVisible(indices[tick.tag])
      placeTicks()
    }
    updateHover()
  }
  func focusNeighbor(of tick: TimelineTick, delta: Int) {
    let next = tick.tag + delta
    if ticks.indices.contains(next) { window?.makeFirstResponder(ticks[next]) }
  }

  override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }
  override func mouseMoved(with event: NSEvent) {
    track(convert(event.locationInWindow, from: nil))
  }
  override func mouseExited(with event: NSEvent) { track(nil) }
  func track(_ location: NSPoint?) {
    let next = location.flatMap { available && $0.x <= 100 && bounds.contains($0) ? $0 : nil }
    guard point != next else { return }
    point = next
    if !near {
      ensureVisible(active)
      placeTicks()
    }
    updateHover()
  }
  override func scrollWheel(with event: NSEvent) {
    guard maxOffset > 0 else {
      scroll?.scrollWheel(with: event)
      return
    }
    let delta = event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : TimelineScale.pitch)
    offset = min(maxOffset, max(0, offset - delta))
    placeTicks()
    updateHover()
  }

  private func updateHover() {
    hover = point.flatMap { index(at: $0) }
    edgeSpeed = 0
    if let point, (4..<24).contains(point.x), maxOffset > 0 {
      let speed = TimelineScale.edgeSpeed(at: point.y, height: bounds.height)
      if speed < 0 ? offset > 0 : offset < maxOffset { edgeSpeed = speed }
    }
    let target = hover ?? focused?.tag
    let next = target.flatMap { indices.indices.contains($0) ? indices[$0] : nil }
    if next != (pendingIndex ?? previewIndex) {
      dismissPreview()
      if let next { schedulePreview(next) }
    }
    if !near && reveal == 0 { return }
    if reduced || window?.isVisible != true {
      _ = advance(0, immediate: true)
      if edgeSpeed == 0 || window?.isVisible != true { return }
    }
    frames.start(in: self) { [weak self] dt in self?.advance(dt) ?? false }
  }

  @discardableResult func advance(_ dt: TimeInterval, immediate: Bool = false) -> Bool {
    let snap = immediate || reduced
    if edgeSpeed != 0 {
      let next = min(maxOffset, max(0, offset + edgeSpeed * dt))
      if next != offset {
        offset = next
        placeTicks()
        updateHover()
      }
    }
    let goal: CGFloat = near ? 1 : 0
    let previous = reveal
    let nextReveal = snap ? goal : reveal + (goal - reveal) * (1 - exp(-dt / 0.055))
    reveal = abs(nextReveal - goal) < 0.01 ? goal : nextReveal
    if previous != reveal {
      column.alphaValue = reveal
      column.setFrameOrigin(NSPoint(x: snap ? 4 : 4 * column.alphaValue, y: 0))
    }
    let factor = snap ? 1 : 1 - exp(-dt / 0.055)
    let pointer = hover == nil ? nil : point?.y
    let currentSlot = active.flatMap { indices.firstIndex(of: $0) }
    var moving = false
    for (i, tick) in ticks.enumerated() {
      let current = currentSlot == i
      let highlight = hover == i || focused === tick
      let distance =
        pointer.map { $0 - tick.frame.midY }
        ?? CGFloat(i - (currentSlot ?? -100)) * TimelineScale.pitch
      let goal: CGFloat =
        current || focused === tick ? 1 : TimelineScale.strength(distance: distance)
      let value = tick.strength + (goal - tick.strength) * factor
      let settled = abs(goal - value) < 0.001
      let next = settled ? goal : value
      if !settled { moving = true }
      if next != tick.strength || current != tick.current || highlight != tick.emphasized {
        tick.strength = next
        tick.current = current
        tick.emphasized = highlight
        tick.needsDisplay = true
      }
    }
    return edgeSpeed != 0 || reveal != goal || (moving && reveal > 0)
  }

  private var pendingIndex: Int?
  private func cancelPending() {
    previewTask?.cancel()
    previewTask = nil
    pendingIndex = nil
  }
  private func dismissPreview() {
    cancelPending()
    preview?.isHidden = true
    previewIndex = nil
  }
  private func schedulePreview(_ index: Int) {
    cancelPending()
    pendingIndex = index
    previewTask = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
      guard let self, self.pendingIndex == index else { return }
      self.pendingIndex = nil
      self.showPreview(index)
    }
  }
  private func showPreview(_ index: Int) {
    guard turns.indices.contains(index) else {
      dismissPreview()
      return
    }
    let turn = turns[index]
    let content = TimelinePreview(
      question: TimelineScale.question(turn.prompt), answer: TimelineScale.answer(turn))
    if let preview {
      preview.rootView = content
    } else {
      let host = NSHostingView(rootView: content)
      host.sizingOptions = [.intrinsicContentSize]
      preview = host
      addSubview(host)
    }
    previewIndex = index
    preview?.isHidden = false
    positionPreview()
  }
  private func positionPreview() {
    guard let preview, let previewIndex, let pos = indices.firstIndex(of: previewIndex) else {
      return
    }
    let size = preview.fittingSize
    let y = max(4, min(bounds.height - size.height - 4, ticks[pos].frame.midY - size.height / 2))
    let frame = NSRect(origin: NSPoint(x: 30, y: y.rounded()), size: size)
    if preview.frame != frame { preview.frame = frame }
  }
}
