import AppKit

struct TranscriptRevision: Equatable {
  let steps: [JSON]
  let dbID: UUID?
  let streaming, batch: Bool?
  let outcome: JSON?
  let failureReason: String?
  init(turn: Turn, dbID: UUID?) {
    steps = turn.steps
    self.dbID = dbID
    streaming = turn.streamingText
    batch = turn.batchOpen
    outcome = turn.outcome
    failureReason = turn.failureReason
  }
  /// A stream normally changes the tail. Keep previously laid out paragraphs in TextKit.
  @MainActor static func replaceChangedText(in storage: NSTextStorage, with doc: NSAttributedString)
  {
    let end = min(storage.length, doc.length)
    var start = 0
    while start < end {
      var a = NSRange()
      var b = NSRange()
      let attrs = storage.attributes(at: start, effectiveRange: &a)
      let next = doc.attributes(at: start, effectiveRange: &b)
      let limit = min(NSMaxRange(a), NSMaxRange(b))
      if limit <= start || !(attrs as NSDictionary).isEqual(to: next) { break }
      let range = NSRange(location: start, length: limit - start)
      if (storage.string as NSString).substring(with: range)
        != (doc.string as NSString).substring(with: range)
      {
        break
      }
      start = limit
    }
    if start == storage.length && start == doc.length { return }
    storage.replaceCharacters(
      in: NSRange(location: start, length: storage.length - start),
      with: doc.attributedSubstring(from: NSRange(location: start, length: doc.length - start)))
  }
}
enum PromptPreview {
  @MainActor static func measure(
    _ text: String, width: CGFloat, font: NSFont, paragraph: NSParagraphStyle
  ) -> String? {
    let store = NSTextStorage(attributedString: PromptPreview.attributed(text, font: font))
    store.addAttribute(
      .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: store.length))
    let manager = NSLayoutManager()
    let container = NSTextContainer(size: NSSize(width: width, height: .greatestFiniteMagnitude))
    container.lineFragmentPadding = 0
    store.addLayoutManager(manager)
    manager.addTextContainer(container)
    var index = 0
    for _ in 0..<5 {
      guard index < manager.numberOfGlyphs else { return nil }
      var range = NSRange()
      _ = manager.lineFragmentRect(forGlyphAt: index, effectiveRange: &range)
      index = NSMaxRange(range)
    }
    guard index < manager.numberOfGlyphs else { return nil }
    let end = manager.characterIndexForGlyph(at: index)
    let prefix = (text as NSString).substring(to: end).trimmingCharacters(in: .newlines)
    return String(prefix.dropLast()) + "…"
  }
}

// Use TextKit's own cell geometry so selection still spans prompts, answers and tables,
// while painting an Antigravity-style floating pill card with crisp hairline borders.
private final class PromptBlock: NSTextTableBlock {
  override func drawBackground(
    withFrame frame: NSRect, in view: NSView?, characterRange range: NSRange,
    layoutManager manager: NSLayoutManager
  ) {
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    let indent = width(for: .margin, edge: .minX)
    let box = frame.divided(atDistance: indent, from: .minXEdge).remainder
    let radius = min(14, box.height / 2)
    let path = NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: radius, yRadius: radius)
    WorkChatColor.bubbleFill.setFill()
    path.fill()
    WorkChatColor.bubbleBorder.setStroke()
    path.lineWidth = 1
    path.stroke()
  }
}

extension PromptPreview {
  static func maximumWidth(_ width: CGFloat) -> CGFloat {
    min(640, width * (width < 420 ? 0.88 : 0.78))
  }

  @MainActor static func style(_ text: String, width: CGFloat, font: NSFont)
    -> NSMutableParagraphStyle
  {
    let padding: CGFloat = 14
    let limit = maximumWidth(width)
    var measured: CGFloat = 0
    for line in text.split(whereSeparator: \.isNewline) {
      if line.utf16.count > 512 {
        measured = limit
        break
      }
      let size = (String(line) as NSString).size(withAttributes: [.font: font])
      measured = max(measured, ceil(size.width))
      if measured >= limit { break }
    }
    let table = NSTextTable()
    table.numberOfColumns = 1
    table.layoutAlgorithm = .fixedLayoutAlgorithm
    let block = PromptBlock(
      table: table, startingRow: 0, rowSpan: 1, startingColumn: 0, columnSpan: 1)
    block.backgroundColor = WorkChatColor.prompt
    block.setWidth(7, type: .absoluteValueType, for: .padding, edge: .minY)
    block.setWidth(9, type: .absoluteValueType, for: .padding, edge: .maxY)
    for edge in [NSRectEdge.minX, .maxX] {
      block.setWidth(padding, type: .absoluteValueType, for: .padding, edge: edge)
    }
    let bubbleWidth = min(limit, measured + padding * 2 + 3)
    block.setWidth(max(0, width - bubbleWidth), type: .absoluteValueType, for: .margin, edge: .minX)
    let paragraph = NSMutableParagraphStyle()
    paragraph.alignment = .left
    paragraph.textBlocks = [block]
    paragraph.minimumLineHeight = ceil(font.pointSize * 1.5)
    return paragraph
  }
}

extension Turn {
  var chatTime: String {
    started.map {
      Date(timeIntervalSince1970: Double($0) / 1000).formatted(date: .omitted, time: .shortened)
    } ?? ""
  }
}

extension Workspace {
  func editPrompt(_ prompt: String) {
    let current = draft.trimmingCharacters(in: .whitespacesAndNewlines)
    guard current.isEmpty || current == prompt.trimmingCharacters(in: .whitespacesAndNewlines)
    else {
      error = "输入框里还有未发送的草稿：先发送或清空，再编辑这条消息。"
      return
    }
    draft = prompt
    let owner = selected
    Task {
      await Task.yield()
      if selected == owner { focusInput() }
    }
  }
}

extension String {
  func shortened(to width: CGFloat, font: NSFont) -> String {
    func fits(_ value: String) -> Bool {
      (value as NSString).size(withAttributes: [.font: font]).width <= width
    }
    if fits(self) { return self }
    var lo = 0
    var hi = count
    while lo < hi {
      let m = (lo + hi + 1) / 2
      if fits(String(prefix(m)) + "…") { lo = m } else { hi = m - 1 }
    }
    return String(prefix(lo)) + "…"
  }
}

/// A disclosure can insert new lines inside the same turn. A turn offset alone
/// would move the selection from a paragraph into unrelated command output.
struct TranscriptSelection {
  let text: String
  let oldRange: NSRange
  let anchor: String
  let origin: Int

  init?(
    _ selection: NSRange, in storage: NSAttributedString, positions: [String: NSRange],
    turns: [Turn]
  ) {
    guard selection.length > 0, NSMaxRange(selection) <= storage.length,
      let turn = turns.last(where: { (positions[$0.id]?.location ?? Int.max) <= selection.location }
      ),
      let start = positions[turn.id]?.location
    else { return nil }
    anchor = turn.id
    origin = start
    text = (storage.string as NSString).substring(with: selection)
    oldRange = selection
  }
  func locate(in storage: NSAttributedString, positions: [String: NSRange], turns: [Turn])
    -> NSRange?
  {
    guard let start = positions[anchor]?.location else { return nil }
    let expected = start + (oldRange.location - origin)
    let guess = NSRange(location: expected, length: oldRange.length)
    let string = storage.string as NSString
    if NSMaxRange(guess) <= storage.length && string.substring(with: guess) == text { return guess }
    let end =
      turns.lazy.compactMap { positions[$0.id]?.location }.first { $0 > start } ?? storage.length
    var cursor = start
    var best: NSRange?
    let limit = min(storage.length, end + oldRange.length)
    while cursor < end {
      let match = string.range(
        of: text, options: .literal, range: NSRange(location: cursor, length: limit - cursor))
      guard match.location != NSNotFound, match.location < end else { break }
      if best == nil
        || abs(match.location - expected) < abs((best?.location ?? expected) - expected)
      {
        best = match
      }
      if match.location >= expected { break }
      cursor = NSMaxRange(match)
    }
    return best
  }
}
