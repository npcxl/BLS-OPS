import SwiftUI

private final class TranscriptActionButton: NSButton {
  override func resetCursorRects() {
    if isEnabled { addCursorRect(visibleRect, cursor: .pointingHand) }
  }
}

final class TranscriptView: NSTextView {
  // NSTextView normally assigns an I-beam to its entire bounds. Only register
  // visible text runs. This leaves whitespace and the hosted controls to AppKit.
  override func resetCursorRects() {
    forEachCursorRect { rect, cursor in self.addCursorRect(rect, cursor: cursor) }
  }

  private var latestRect: NSRect {
    guard let button = (enclosingScrollView as? TranscriptScrollView)?.navigation?.latestButton,
      let window, button.window === window, !button.isHiddenOrHasHiddenAncestor else { return .zero }
    return convert(button.bounds, from: button).intersection(visibleRect)
  }

  func forEachCursorRect(in region: NSRect? = nil, _ register: @escaping (NSRect, NSCursor) -> Void) {
    let visible = region.map { $0.intersection(visibleRect) } ?? visibleRect
    guard !visible.isEmpty, let storage = textStorage, storage.length > 0,
      let manager = layoutManager, let container = textContainer else { return }
    let overlay = latestRect.intersection(visible)
    if !overlay.isEmpty { register(overlay, .pointingHand) }
    let origin = textContainerOrigin
    let glyphs = manager.glyphRange(
      forBoundingRect: visible.offsetBy(dx: -origin.x, dy: -origin.y), in: container)
    let text = storage.string as NSString
    let ink = CharacterSet.whitespacesAndNewlines.inverted
    manager.enumerateLineFragments(forGlyphRange: glyphs) { _, used, _, line, _ in
      let chars = manager.characterRange(forGlyphRange: line, actualGlyphRange: nil)
      storage.enumerateAttribute(.link, in: chars) { link, range, _ in
        var span = range
        if link == nil {
          let start = text.rangeOfCharacter(from: ink, options: [], range: range)
          guard start.location != NSNotFound else { return }
          let end = text.rangeOfCharacter(from: ink, options: .backwards, range: range)
          span = NSRange(location: start.location, length: NSMaxRange(end) - start.location)
        }
        let run = manager.glyphRange(forCharacterRange: span, actualCharacterRange: nil)
        let rect = manager.boundingRect(forGlyphRange: run, in: container)
          .intersection(used).offsetBy(dx: origin.x, dy: origin.y).intersection(visible)
        guard !rect.isEmpty else { return }
        let covered = rect.intersection(overlay)
        let cursor: NSCursor = link == nil ? .iBeam : .pointingHand
        guard !covered.isEmpty else { register(rect, cursor); return }
        // Keep text selectable immediately on either side of the button.
        for part in [
          NSRect(x: rect.minX, y: rect.minY, width: rect.width, height: covered.minY - rect.minY),
          NSRect(x: rect.minX, y: covered.maxY, width: rect.width, height: rect.maxY - covered.maxY),
          NSRect(x: rect.minX, y: covered.minY, width: covered.minX - rect.minX, height: covered.height),
          NSRect(x: covered.maxX, y: covered.minY, width: rect.maxX - covered.maxX, height: covered.height),
        ] where !part.isEmpty { register(part, cursor) }
      }
    }
  }

  // AppKit resets the text view's minimum size when the inspector resizes.
  // Leave just enough room after the last reply to keep the visible filter still.
  var serviceOffset: CGFloat?
  override func setFrameSize(_ newSize: NSSize) {
    var size = newSize
    if let serviceOffset, let scroll = enclosingScrollView {
      size.height = max(size.height, serviceOffset + scroll.contentSize.height)
    }
    super.setFrameSize(size)
  }

  var prompts = [NSRange]()
  weak var store: Workspace?
  var promptTurns = [Turn]()
  private var hoverArea: NSTrackingArea?
  private var hovered: Turn?
  private var highlightedArrow: NSRange?
  /// Reveal the disclosure only while hovering its link. A temporary color
  /// avoids replacing TextKit runs or disturbing an existing selection.
  func highlightDisclosure(at index: Int?) {
    guard let storage = textStorage, let manager = layoutManager else { return }
    var next: NSRange?
    if let index, index >= 0, index < storage.length,
      let key = storage.attribute(.link, at: index, effectiveRange: nil) as? String,
      key.hasPrefix("work:step")
    {
      var link = NSRange()
      let line = (storage.string as NSString).paragraphRange(for: NSRange(location: index, length: 0))
      _ = storage.attribute(.link, at: index, longestEffectiveRange: &link, in: line)
      storage.enumerateAttribute(.workDisclosure, in: link) { marker, range, stop in
        guard marker != nil else { return }
        next = range
        stop.pointee = true
      }
    }
    if next == highlightedArrow { return }
    if let old = highlightedArrow, NSMaxRange(old) <= storage.length {
      manager.removeTemporaryAttribute(.foregroundColor, forCharacterRange: old)
    }
    if let next {
      manager.addTemporaryAttribute(
        .foregroundColor, value: NSColor.labelColor, forCharacterRange: next)
    }
    highlightedArrow = next
  }
  private let stamp = NSTextField(labelWithString: "")
  private lazy var controls = actionBar(forPrompt: true)
  private lazy var responseControls = actionBar(forPrompt: false)
  var responseFooters = [NSRange]()
  private var hoveredReply: Turn?
  private func actionBar(forPrompt: Bool) -> NSStackView {
    let bar = NSStackView()
    bar.spacing = forPrompt ? 4 : 0
    if forPrompt {
      stamp.font = .preferredFont(forTextStyle: .subheadline)
      stamp.textColor = .secondaryLabelColor
      bar.addArrangedSubview(stamp)
    }
    let items: [(String, String, Int)] =
      forPrompt
      ? [("doc.on.doc", "复制", 0), ("pencil", "编辑", 1), ("arrow.clockwise", "重发", 2)]
      : [("doc.on.doc", "复制", 3), ("text.quote", "引用", 4)]
    for (iconName, title, tag) in items {
      guard let icon = NSImage(systemSymbolName: iconName, accessibilityDescription: title)
      else { continue }
      let button = TranscriptActionButton(image: icon, target: self, action: #selector(performPrompt(_:)))
      button.tag = tag
      button.toolTip = title
      button.isBordered = true
      button.bezelStyle = .accessoryBarAction
      button.showsBorderOnlyWhileMouseInside = true
      button.contentTintColor = .secondaryLabelColor
      let width = forPrompt ? 23 : TranscriptMetrics.actionWidth
      button.widthAnchor.constraint(equalToConstant: width).isActive = true
      button.heightAnchor.constraint(equalToConstant: TranscriptMetrics.actionHeight).isActive = true
      bar.addArrangedSubview(button)
    }
    // Avoid constraining 20 pt buttons inside a zero-size stack when AppKit
    // performs its first layout during hit testing.
    bar.frame.size = bar.fittingSize
    bar.isHidden = true
    addSubview(bar)
    return bar
  }
  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let hoverArea { removeTrackingArea(hoverArea) }
    let area = NSTrackingArea(
      rect: .zero,
      options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
      owner: self, userInfo: nil)
    addTrackingArea(area)
    hoverArea = area
  }
  // NSTextView also installs a full-view tracking area. Its mouseMoved and
  // cursorUpdate both set the I-beam, even above hosted controls. Resolve the
  // topmost target for both paths without changing selection or click routing.
  func transcriptCursor(at point: NSPoint) -> NSCursor? {
    guard visibleRect.contains(point), let window, let root = window.contentView else { return nil }
    if latestRect.contains(point) { return .pointingHand }
    let location = convert(point, to: nil)
    guard let hit = root.hitTest(root.superview?.convert(location, from: nil) ?? location) else {
      return nil
    }
    if hit !== self {
      if hit is TimelineTick { return .pointingHand }
      guard hit.isDescendant(of: self) else { return nil }
      var current: NSView? = hit
      while let view = current, view !== self {
        if let field = view as? NSTextField, field.isEditable || field.isSelectable {
          return field.isEnabled ? .iBeam : .arrow
        }
        if let text = view as? NSTextView { return text.isSelectable ? .iBeam : .arrow }
        if let control = view as? NSControl, control is NSButton || control is NSSegmentedControl {
          return control.isEnabled ? .pointingHand : .arrow
        }
        if let card = view as? CardHostingView { return card.actionCursor(at: location) }
        current = view.superview
      }
      return .arrow
    }
    var result = NSCursor.arrow
    // Only inspect the line under the pointer, even in a long transcript.
    forEachCursorRect(in: NSRect(x: point.x - 1, y: point.y - 1, width: 2, height: 2)) {
      rect, cursor in
      if rect.contains(point) { result = cursor }
    }
    return result
  }

  private func updatePointer(at point: NSPoint) {
    if let cursor = transcriptCursor(at: point), cursor != NSCursor.current { cursor.set() }
  }

  override func cursorUpdate(with event: NSEvent) {
    updatePointer(at: convert(event.locationInWindow, from: nil))
  }

  func refreshPointer() {
    guard let window, window.isKeyWindow, window.attachedSheet == nil,
      !isHiddenOrHasHiddenAncestor, NSEvent.pressedMouseButtons == 0 else { return }
    updatePointer(at: convert(window.mouseLocationOutsideOfEventStream, from: nil))
  }

  override func mouseMoved(with event: NSEvent) {
    // Calling super here would restore the text cursor over the whole document.
    let pt = convert(event.locationInWindow, from: nil)
    updatePointer(at: pt)
    guard let manager = layoutManager, let container = textContainer else { return }
    let origin = textContainerOrigin
    let length = textStorage?.length ?? 0
    let char = characterIndexForInsertion(at: pt)
    highlightDisclosure(at: char)
    // Only the preceding prompt and the next one can be under the pointer.
    // Avoid laying out every offscreen paragraph on each mouse event.
    let replyIndex = prompts.lastIndex { NSMaxRange($0) <= char }
    let candidate = replyIndex ?? 0
    for i in candidate..<min(candidate + 2, prompts.count, promptTurns.count) {
      let prompt = prompts[i]
      guard prompt.length > 0, NSMaxRange(prompt) <= length else { continue }
      let turn = promptTurns[i]
      let glyphs = manager.glyphRange(forCharacterRange: prompt, actualCharacterRange: nil)
      var rect = manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
        dx: origin.x, dy: origin.y)
      let bottom = rect.maxY
      rect.size.height += 27
      if rect.insetBy(dx: -70, dy: -5).contains(pt) {
        if hoveredReply != nil {
          responseControls.isHidden = true
          hoveredReply = nil
        }
        if hovered?.id == turn.id && !controls.isHidden { return }
        hovered = turn
        stamp.stringValue = turn.chatTime
        let width = controls.fittingSize.width
        let right = origin.x + container.containerSize.width - container.lineFragmentPadding
        controls.frame = NSRect(x: right - width, y: bottom + 10, width: width, height: 20)
        controls.isHidden = false
        return
      }
    }
    if let i = replyIndex, i < responseFooters.count, i < promptTurns.count - 1,
      responseFooters[i].length > 0, NSMaxRange(responseFooters[i]) <= length
    {
      let glyphs = manager.glyphRange(
        forCharacterRange: responseFooters[i], actualCharacterRange: nil)
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
        dx: origin.x, dy: origin.y)
      if pt.y <= rect.maxY + 4 {
        if hovered != nil {
          controls.isHidden = true
          hovered = nil
        }
        if hoveredReply?.id == promptTurns[i].id && !responseControls.isHidden { return }
        hoveredReply = promptTurns[i]
        let size = responseControls.fittingSize
        let line = manager.lineFragmentRect(forGlyphAt: glyphs.location, effectiveRange: nil)
        let baseline = origin.y + line.minY + manager.location(forGlyphAt: glyphs.location).y
        let center = baseline - TranscriptMetrics.actionFont.capHeight / 2
        responseControls.frame = NSRect(
          x: rect.minX, y: center - size.height / 2,
          width: size.width, height: size.height)
        responseControls.isHidden = false
        return
      }
    }
    hideControls()
  }
  func hideControls() {
    if hovered != nil {
      controls.isHidden = true
      hovered = nil
    }
    if hoveredReply != nil {
      responseControls.isHidden = true
      hoveredReply = nil
    }
  }
  override func mouseExited(with event: NSEvent) {
    highlightDisclosure(at: nil)
    hideControls()
    super.mouseExited(with: event)
  }
  @objc private func performPrompt(_ sender: NSButton) {
    guard let turn = sender.tag < 3 ? hovered : hoveredReply else { return }
    switch sender.tag {
    case 0: store?.copyInChat(turn.prompt)
    case 1: store?.editPrompt(turn.prompt)
    case 2:
      if !turn.active && turn.deployment != true && store?.chat?.database == nil {
        store?.submit(override: turn.prompt)
      }
    case 3: store?.copyInChat(turn.visibleReply)
    default:
      store?.reference(
        TextReference(id: "quote:" + turn.id, kind: "引用文本", text: turn.visibleReply))
    }
  }
  override func menu(for event: NSEvent) -> NSMenu? {
    guard let menu = super.menu(for: event) else { return nil }
    let range = selectedRange()
    if range.length > 0, NSMaxRange(range) <= (string as NSString).length, let store {
      let entry = NSMenuItem(
        title: "引用选中文本", action: #selector(quoteSelection(_:)), keyEquivalent: "")
      entry.target = self
      entry.representedObject = (store.selected, (string as NSString).substring(with: range))
      menu.insertItem(entry, at: 0)
      if let url = WorkAddress.normalize((string as NSString).substring(with: range), selection: true) {
        let open = NSMenuItem(title: "在右侧浏览器打开", action: #selector(openSelection(_:)), keyEquivalent: "")
        open.target = self
        open.representedObject = (store.selected, url)
        menu.insertItem(open, at: 1)
      }
    }
    return menu
  }
  @objc private func openSelection(_ sender: NSMenuItem) {
    guard let store, let (owner, url) = sender.representedObject as? (String, URL),
      store.selected == owner else { return }
    store.openBrowser(url)
  }
  @objc private func quoteSelection(_ sender: NSMenuItem) {
    guard let store, let (owner, text) = sender.representedObject as? (String, String),
      owner == store.selected
    else { return }
    store.reference(TextReference(kind: "引用文本", text: text), owner: owner)
  }
  override func draw(_ dirtyRect: NSRect) {
    if let manager = layoutManager, let container = textContainer, let storage = textStorage {
      let origin = textContainerOrigin
      let visible = manager.glyphRange(
        forBoundingRect: dirtyRect.offsetBy(dx: -origin.x, dy: -origin.y).insetBy(dx: -16, dy: -16),
        in: container)
      let chars = manager.characterRange(forGlyphRange: visible, actualGlyphRange: nil)
      drawRichDecorations(in: chars, storage: storage, manager: manager, container: container)
      drawEmptyCells(in: chars, storage: storage, manager: manager)
    }
    super.draw(dirtyRect)
  }

  private func drawRichDecorations(
    in range: NSRange, storage: NSTextStorage, manager: NSLayoutManager, container: NSTextContainer
  ) {
    let origin = textContainerOrigin
    let colLeft = origin.x + container.lineFragmentPadding
    let colWidth = max(40, container.containerSize.width - 2 * container.lineFragmentPadding)
    let docRange = NSRange(location: 0, length: storage.length)

    // Collapsed rows share the text baseline. Only expanded groups need an enclosure.
    let source = storage.string as NSString
    var seenCards = Set<Int>()
    storage.enumerateAttribute(.workCardGroup, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      var full = NSRange(location: 0, length: 0)
      _ = storage.attribute(
        .workCardGroup, at: chars.location, longestEffectiveRange: &full, in: docRange)
      guard full.length > 0, seenCards.insert(full.location).inserted else { return }
      guard storage.attribute(.workCardStyle, at: full.location, effectiveRange: nil) as? String != "pill"
      else { return }
      let visibleLen = source.character(at: NSMaxRange(full) - 1) == 10
        ? max(1, full.length - 1) : full.length
      let contentChars = NSRange(location: full.location, length: visibleLen)
      let glyphs = manager.glyphRange(forCharacterRange: contentChars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }

      let firstLine = manager.lineFragmentRect(forGlyphAt: glyphs.location, effectiveRange: nil)
      let firstLoc = manager.location(forGlyphAt: glyphs.location)
      var detectedFirstFont: NSFont?
      storage.enumerateAttribute(.font, in: contentChars) { value, _, stop in
        if let f = value as? NSFont {
          detectedFirstFont = f
          stop.pointee = true
        }
      }
      let firstFont = detectedFirstFont ?? NSFont.preferredFont(forTextStyle: .callout)
      let lastGlyph = NSMaxRange(glyphs) - 1
      let lastChar = min(max(full.location, NSMaxRange(contentChars) - 1), storage.length - 1)
      let lastLine = manager.lineFragmentRect(forGlyphAt: lastGlyph, effectiveRange: nil)
      let lastLoc = manager.location(forGlyphAt: lastGlyph)
      var detectedLastFont: NSFont?
      storage.enumerateAttribute(.font, in: contentChars, options: .reverse) { value, _, stop in
        if let f = value as? NSFont {
          detectedLastFont = f
          stop.pointee = true
        }
      }
      let lastFont =
        (storage.attribute(.font, at: lastChar, effectiveRange: nil) as? NSFont)
        ?? detectedLastFont ?? firstFont

      // TextKit reports the bottom edge for attachments, the baseline for
      // text. Respect the attachment offset when the card starts with an icon.
      func baselineAdjustment(at index: Int) -> CGFloat {
        let icon = storage.attribute(.attachment, at: index, effectiveRange: nil) as? NSTextAttachment
        return icon?.bounds.minY ?? 0
      }
      let topY = origin.y + firstLine.minY + firstLoc.y + baselineAdjustment(at: full.location)
        - firstFont.ascender - 9
      let bottomY = origin.y + lastLine.minY + lastLoc.y + baselineAdjustment(at: lastChar)
        - lastFont.descender + 9
      let box = NSRect(x: colLeft, y: topY, width: colWidth, height: max(30, bottomY - topY))
      let radius: CGFloat = 10
      let path = NSBezierPath(
        roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: radius, yRadius: radius)
      let tone = storage.attribute(.workCardTone, at: full.location, effectiveRange: nil) as? String
      switch tone {
      case "warn":
        WorkChatColor.cardWarnFill.setFill()
        path.fill()
        WorkChatColor.cardWarnBorder.setStroke()
      case "good":
        WorkChatColor.cardVerifiedFill.setFill()
        path.fill()
        WorkChatColor.cardVerifiedBorder.setStroke()
      default:
        WorkChatColor.cardFill.setFill()
        path.fill()
        WorkChatColor.bubbleBorder.setStroke()
      }
      path.lineWidth = 1
      path.stroke()
    }

    // 2. Code block rounded cards
    var seenCode = Set<Int>()
    storage.enumerateAttribute(.workCodeBlock, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      var full = NSRange(location: 0, length: 0)
      _ = storage.attribute(
        .workCodeBlock, at: chars.location, longestEffectiveRange: &full, in: docRange)
      guard full.length > 0, seenCode.insert(full.location).inserted else { return }
      let glyphs = manager.glyphRange(forCharacterRange: full, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container)
      guard !rect.isEmpty else { return }
      let topPad =
        (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil)
          as? NSParagraphStyle)?.paragraphSpacingBefore ?? 0
      let trimTop = max(0, topPad - 5)
      let box = NSRect(
        x: colLeft, y: rect.minY + origin.y + trimTop, width: colWidth,
        height: max(24, rect.height - trimTop + 2))
      let path = NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: 10, yRadius: 10)
      WorkChatColor.codeFill.setFill()
      path.fill()
      WorkChatColor.bubbleBorder.setStroke()
      path.lineWidth = 1
      path.stroke()
    }

    // 3. Inner terminal/output boxes inside expanded step cards
    var seenInner = Set<Int>()
    storage.enumerateAttribute(.workInnerCode, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      var full = NSRange(location: 0, length: 0)
      _ = storage.attribute(
        .workInnerCode, at: chars.location, longestEffectiveRange: &full, in: docRange)
      guard full.length > 0, seenInner.insert(full.location).inserted else { return }
      let glyphs = manager.glyphRange(forCharacterRange: full, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container)
      guard !rect.isEmpty else { return }
      let leftIndent =
        (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil)
          as? NSParagraphStyle)?.headIndent ?? 24
      let topPad =
        (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil)
          as? NSParagraphStyle)?.paragraphSpacingBefore ?? 0
      let bottomPad =
        (storage.attribute(.paragraphStyle, at: NSMaxRange(full) - 1, effectiveRange: nil)
          as? NSParagraphStyle)?.paragraphSpacing ?? 0
      let x = colLeft + max(10, leftIndent - 8)
      let box = NSRect(
        x: x, y: rect.minY + origin.y + max(0, topPad - 4),
        width: max(40, colLeft + colWidth - 12 - x),
        height: max(22, rect.height - max(0, topPad - 4) - max(0, bottomPad - 4)))
      let path = NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: 7, yRadius: 7)
      WorkChatColor.codeFill.setFill()
      path.fill()
      WorkChatColor.bubbleBorder.setStroke()
      path.lineWidth = 1
      path.stroke()
    }

    // 4. Blockquote vertical bars
    var seenQuote = Set<Int>()
    storage.enumerateAttribute(.workQuoteBar, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      var full = NSRange(location: 0, length: 0)
      _ = storage.attribute(
        .workQuoteBar, at: chars.location, longestEffectiveRange: &full, in: docRange)
      guard full.length > 0, seenQuote.insert(full.location).inserted else { return }
      let glyphs = manager.glyphRange(forCharacterRange: full, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container)
      guard !rect.isEmpty else { return }
      let topPad =
        (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil)
          as? NSParagraphStyle)?.paragraphSpacingBefore ?? 0
      let leftOffset =
        (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil)
          as? NSParagraphStyle)?.firstLineHeadIndent ?? 14
      let bar = NSRect(
        x: colLeft + max(4, leftOffset - 8), y: rect.minY + origin.y + topPad + 2, width: 2.5,
        height: max(8, rect.height - topPad - 4))
      WorkChatColor.quoteBar.setFill()
      NSBezierPath(roundedRect: bar, xRadius: 1.25, yRadius: 1.25).fill()
    }

    // 5. Status & elapsed pills inside transcript cards
    storage.enumerateAttribute(.workStatusPill, in: range) { mark, chars, _ in
      guard let tone = mark as? String,
        storage.attribute(.workCardStyle, at: chars.location, effectiveRange: nil) as? String != "pill"
      else { return }
      let glyphs = manager.glyphRange(forCharacterRange: chars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let font =
        (storage.attribute(.font, at: chars.location, effectiveRange: nil) as? NSFont)
        ?? NSFont.preferredFont(forTextStyle: .callout)
      let fill: NSColor
      switch tone {
      case "good": fill = WorkChatColor.pillGoodFill
      case "warn": fill = WorkChatColor.pillWarnFill
      case "bad": fill = WorkChatColor.pillBadFill
      default: fill = WorkChatColor.pillNeutralFill
      }
      manager.enumerateLineFragments(forGlyphRange: glyphs) { lineRect, _, _, lineGlyphRange, _ in
        let subGlyphs = NSIntersectionRange(lineGlyphRange, glyphs)
        guard subGlyphs.length > 0 else { return }
        let baselineY = origin.y + lineRect.minY + manager.location(forGlyphAt: subGlyphs.location).y
        let topY = baselineY - font.ascender - 1.5
        let height = font.ascender - font.descender + 3.0
        manager.enumerateEnclosingRects(
          forGlyphRange: subGlyphs,
          withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0),
          in: container
        ) { rect, _ in
          guard !rect.isEmpty else { return }
          let pill = NSRect(
            x: origin.x + rect.minX - 5.0, y: topY, width: rect.width + 10.0, height: height)
          fill.setFill()
          NSBezierPath(roundedRect: pill, xRadius: height / 2, yRadius: height / 2).fill()
        }
      }
    }

    // 6. Inline code & Antigravity file pills
    storage.enumerateAttribute(.workInlineCode, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      let isFile = storage.attribute(.workFilePill, at: chars.location, effectiveRange: nil) != nil
      let glyphs = manager.glyphRange(forCharacterRange: chars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let font =
        (storage.attribute(.font, at: chars.location, effectiveRange: nil) as? NSFont)
        ?? NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
      let fill = isFile ? WorkChatColor.pillAccent : WorkChatColor.inlineCodeFill
      manager.enumerateLineFragments(forGlyphRange: glyphs) { lineRect, _, _, lineGlyphRange, _ in
        let subGlyphs = NSIntersectionRange(lineGlyphRange, glyphs)
        guard subGlyphs.length > 0 else { return }
        let baselineY = origin.y + lineRect.minY + manager.location(forGlyphAt: subGlyphs.location).y
        let topY = baselineY - font.ascender - 1.5
        let height = font.ascender - font.descender + 3.0
        manager.enumerateEnclosingRects(
          forGlyphRange: subGlyphs,
          withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0),
          in: container
        ) { rect, _ in
          guard !rect.isEmpty else { return }
          let pill = NSRect(
            x: origin.x + rect.minX - 3.5, y: topY, width: rect.width + 7.0, height: height)
          fill.setFill()
          NSBezierPath(roundedRect: pill, xRadius: 5, yRadius: 5).fill()
        }
      }
    }
  }
}
