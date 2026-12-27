import AppKit
import QuartzCore

/// One callback per refresh on the display containing the view. Pointer events only
/// update the destination. A settled or detached view needs no running timer.
@MainActor final class MotionFrames: NSObject {
  private var link: CADisplayLink?
  private var last: CFTimeInterval = 0
  private var draw: ((TimeInterval) -> Bool)?
  var running: Bool { link != nil }

  func start(in view: NSView, _ draw: @escaping (TimeInterval) -> Bool) {
    guard link == nil else { return }
    self.draw = draw
    let link = view.displayLink(target: self, selector: #selector(frame(_:)))
    self.link = link
    last = CACurrentMediaTime()
    link.add(to: .main, forMode: .common)
  }

  @objc private func frame(_ sender: CADisplayLink) {
    let now = sender.targetTimestamp
    let dt = min(0.05, max(0.001, now - last))
    last = now
    if draw?(dt) != true && link === sender { stop() }
  }

  func stop() {
    link?.invalidate()
    link = nil
    draw = nil
  }
}

enum TimelineScale {
  static let pitch: CGFloat = 11
  static let maximum = 100

  static func samples(count: Int, current: Int?) -> [Int] {
    guard count > maximum else { return Array(0..<count) }
    var kept: Set = [0, count - 1]
    if let current, (0..<count).contains(current) { kept.insert(current) }
    let slots = maximum - kept.count
    let step = Double(count - 1) / Double(slots + 1)
    for i in 1...slots { kept.insert(Int((Double(i) * step).rounded())) }
    return kept.sorted()
  }

  static func strength(distance: CGFloat) -> CGFloat {
    let p = max(0, 1 - abs(distance) / 44)
    return p * p * (3 - 2 * p)
  }

  static func edgeSpeed(at y: CGFloat, height: CGFloat) -> CGFloat {
    guard (0...height).contains(y) else { return 0 }
    let distance = min(y, height - y)
    guard distance < 32 else { return 0 }
    return (y < height / 2 ? -1 : 1) * (90 + 540 * (1 - distance / 32))
  }

  static func question(_ text: String) -> String {
    let first = text.prefix { !$0.isNewline }.trimmingCharacters(in: .whitespaces)
    return first.isEmpty ? "新任务" : String(first.prefix(120))
  }

  static func answer(_ turn: Turn) -> String {
    let clean = turn.displayAnswer
      .replacingOccurrences(of: "(?s)```.*?```", with: " ", options: .regularExpression)
      .filter { !"#>*`|".contains($0) }
      .split(whereSeparator: \.isWhitespace).joined(separator: " ")
    if clean.isEmpty { return turn.active ? "回复中" : "" }
    return clean.count > 180 ? String(clean.prefix(180)) + "…" : clean
  }
}
