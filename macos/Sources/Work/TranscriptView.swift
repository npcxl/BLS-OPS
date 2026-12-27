import SwiftUI

final class TranscriptView: NSTextView {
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
    if let index, index >= 0, index < storage.length {
      let line = (storage.string as NSString).paragraphRange(
        for: NSRange(location: index, length: 0))
      let tail = NSMaxRange(line) - 2
      if tail >= line.location,
        let key = storage.attribute(.link, at: tail, effectiveRange: nil) as? String,
        key.hasPrefix("work:step")
      {
        next = NSRange(location: tail, length: 1)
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
    bar.spacing = 4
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
      let button = NSButton(image: icon, target: self, action: #selector(performPrompt(_:)))
      button.tag = tag
      button.toolTip = title
      button.isBordered = true
      button.bezelStyle = .accessoryBarAction
      button.showsBorderOnlyWhileMouseInside = true
      button.contentTintColor = .secondaryLabelColor
      button.widthAnchor.constraint(equalToConstant: 23).isActive = true
      button.heightAnchor.constraint(equalToConstant: 20).isActive = true
      bar.addArrangedSubview(button)
    }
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
  override func mouseMoved(with event: NSEvent) {
    super.mouseMoved(with: event)
    let pt = convert(event.locationInWindow, from: nil)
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
      guard NSMaxRange(prompt) <= length else { continue }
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
        responseControls.frame = NSRect(
          x: origin.x + container.lineFragmentPadding, y: rect.midY - size.height / 2,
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
    case 3: store?.copyInChat(turn.displayAnswer)
    default:
      store?.reference(
        TextReference(id: "quote:" + turn.id, kind: "引用文本", text: turn.displayAnswer))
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

      let topY = origin.y + firstLine.minY + firstLoc.y - firstFont.ascender - 9
      let bottomY = origin.y + lastLine.minY + lastLoc.y - lastFont.descender + 9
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
