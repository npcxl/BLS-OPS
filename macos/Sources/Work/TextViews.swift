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
    var replyIndex: Int?
    let char = characterIndexForInsertion(at: pt)
    highlightDisclosure(at: char)
    for (i, prompt) in prompts.enumerated()
    where NSMaxRange(prompt) <= length && i < promptTurns.count {
      let turn = promptTurns[i]
      if char >= NSMaxRange(prompt) { replyIndex = i }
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
    }
    return menu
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
    manager.ensureLayout(for: container)
    let origin = textContainerOrigin
    let colLeft = origin.x + container.lineFragmentPadding
    let colWidth = max(40, container.containerSize.width - 2 * container.lineFragmentPadding)

    // 1. Code block rounded cards
    storage.enumerateAttribute(.workCodeBlock, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      let glyphs = manager.glyphRange(forCharacterRange: chars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container)
      guard !rect.isEmpty else { return }
      let topPad =
        (storage.attribute(.paragraphStyle, at: chars.location, effectiveRange: nil)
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

    // 2. Blockquote vertical bars
    storage.enumerateAttribute(.workQuoteBar, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      let glyphs = manager.glyphRange(forCharacterRange: chars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      let rect = manager.boundingRect(forGlyphRange: glyphs, in: container)
      guard !rect.isEmpty else { return }
      let topPad =
        (storage.attribute(.paragraphStyle, at: chars.location, effectiveRange: nil)
          as? NSParagraphStyle)?.paragraphSpacingBefore ?? 0
      let bar = NSRect(
        x: colLeft + 4, y: rect.minY + origin.y + topPad + 2, width: 2.5,
        height: max(8, rect.height - topPad - 4))
      WorkChatColor.quoteBar.setFill()
      NSBezierPath(roundedRect: bar, xRadius: 1.25, yRadius: 1.25).fill()
    }

    // 3. Inline code & Antigravity file pills
    storage.enumerateAttribute(.workInlineCode, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      let isFile = storage.attribute(.workFilePill, at: chars.location, effectiveRange: nil) != nil
      let glyphs = manager.glyphRange(forCharacterRange: chars, actualCharacterRange: nil)
      guard glyphs.length > 0 else { return }
      manager.enumerateEnclosingRects(
        forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0),
        in: container
      ) { rect, _ in
        guard !rect.isEmpty else { return }
        let pill = rect.offsetBy(dx: origin.x, dy: origin.y).insetBy(dx: -3.5, dy: -1)
        let path = NSBezierPath(roundedRect: pill, xRadius: 5, yRadius: 5)
        (isFile ? WorkChatColor.pillAccent : WorkChatColor.inlineCodeFill).setFill()
        path.fill()
      }
    }
  }
}

// A single selectable document keeps selection intact across turns and code.
struct Transcript: NSViewRepresentable {
  let turns: [Turn]
  let store: Workspace
  let focus: String?
  let columnWidth: CGFloat
  let margin: CGFloat
  var decision: JSON? = nil
  var navigation: ChatNavigation? = nil
  var followLatest = true
  var showInternal = false
  var fontSize: CGFloat = 14
  @Environment(\.colorScheme) private var scheme
  func makeCoordinator() -> Coordinator { Coordinator() }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = TranscriptScrollView()
    scroll.autohidesScrollers = true
    scroll.hasVerticalScroller = true
    let v = TranscriptView(frame: scroll.contentView.bounds)
    v.isVerticallyResizable = true
    v.isHorizontallyResizable = false
    v.autoresizingMask = [.width]
    v.maxSize = NSSize(
      width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    // A legacy scroller consumes clip width. Keep the text aligned with the
    // composer in both scroller styles by sizing TextKit's column explicitly.
    v.textContainer?.widthTracksTextView = false
    v.textContainer?.heightTracksTextView = false
    scroll.documentView = v
    v.delegate = context.coordinator
    v.isEditable = false
    v.isSelectable = true
    v.isRichText = true
    v.drawsBackground = false
    scroll.drawsBackground = false
    v.linkTextAttributes = [
      .cursor: NSCursor.pointingHand, .underlineStyle: 0,
    ]
    scroll.setup(context.coordinator, owner: store.selected, navigation: navigation)
    if let pos = store.readingPositions[store.selected] {
      context.coordinator.windowSize = pos.windowSize
    }
    context.coordinator.expanded = store.expandedRows[store.selected] ?? []
    context.coordinator.view = v
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    guard let scroll = scroll as? TranscriptScrollView else { return }
    scroll.followsReplies = followLatest
    context.coordinator.showInternal = showInternal
    context.coordinator.size = fontSize
    context.coordinator.dark = scheme == .dark
    context.coordinator.columnWidth = max(0, columnWidth)
    context.coordinator.margin = margin
    if context.coordinator.decision != decision {
      context.coordinator.decision = decision
      context.coordinator.previous = ""
    }
    context.coordinator.view?.store = store
    context.coordinator.store = store
    context.coordinator.turns = turns
    context.coordinator.render(target: focus)
    if let focus, context.coordinator.positions[focus] != nil {
      scroll.jump(focus)
      DispatchQueue.main.async { if store.turnFocus == focus { store.turnFocus = nil } }
    }
  }
  static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
    (scroll as? TranscriptScrollView)?.remember()
  }
  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    weak var store: Workspace?
    weak var view: TranscriptView?
    var positions = [String: NSRange]()
    var actions = [String: () -> Void]()
    var turns = [Turn](), expanded = Set<String>(), codes = [String: String]()
    let cards = TranscriptCards()
    var revisions = [TranscriptRevision]()
    var previousServices = [[JSON]]()
    var previous = ""
    func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
      let key = (link as? URL)?.absoluteString ?? (link as? String ?? "")
      if let action = actions[key] {
        action()
      } else if let code = codes[key] {
        store?.copyInChat(code)
      } else if key.hasPrefix("work:step") {
        if !expanded.insert(key).inserted { expanded.remove(key) }
        render(force: true)
      } else if key.hasPrefix("work:file-") {
        let raw = String(key.dropFirst("work:file-".count))
        let path = raw.components(separatedBy: "#L").first?.components(separatedBy: ":").first ?? raw
        if let store, let session = store.session, path.hasPrefix("/") {
          store.remoteFolder = (session, (path as NSString).deletingLastPathComponent)
          store.inspect(.files)
        } else {
          copyText(path)
          store?.showFeedback("已复制路径")
        }
      } else if let url = URL(string: key), ["http", "https"].contains(url.scheme?.lowercased()) {
        guard let store, url.host != nil, url.user == nil, url.password == nil else { return true }
        store.browserURLs[store.selected] = url
        store.inspect(.browser)
      }
      return true
    }
    var columnWidth: CGFloat = 0
    var margin: CGFloat = 0
    var size: CGFloat = 14
    var showInternal = false
    var decision: JSON?
    var windowSize = 32
    var dark = false
    var knownPlans = Set<String>()
    private var symbols = [String: NSTextAttachment]()
    private func symbol(_ name: String, label: String, dim: Bool) -> NSTextAttachment? {
      let identifier = "\(dark)\(dim)/\(name)/\(label)"
      if let attachment = symbols[identifier] { return attachment }
      guard let image = NSImage(systemSymbolName: name, accessibilityDescription: label) else {
        return nil
      }
      let gray: NSColor = dim ? .secondaryLabelColor : .labelColor
      let symbol = image.withSymbolConfiguration(.init(paletteColors: [gray])) ?? image
      symbol.isTemplate = false
      let attachment = NSTextAttachment()
      attachment.image = symbol
      let height: CGFloat = dim ? 12 : 14
      let scale = min(15 / max(symbol.size.width, 1), height / max(symbol.size.height, 1))
      attachment.bounds = NSRect(
        x: 0, y: -2, width: symbol.size.width * scale, height: symbol.size.height * scale)
      symbols[identifier] = attachment
      return attachment
    }
    func render(force: Bool = false, target: String? = nil, reflow: Bool = false) {
      guard let view, let storage = view.textStorage else { return }
      if let target,
        let i = turns.firstIndex(where: {
          $0.id == target || target.hasPrefix("work:step-" + $0.id + "-")
        })
      {
        windowSize = max(windowSize, turns.count - i)
      }
      if let target, target.hasPrefix("work:step-"), expanded.insert(target).inserted {
        previous = ""
      }
      let visibleTurns = turns.suffix(windowSize)
      let padding = view.textContainer?.lineFragmentPadding ?? 0
      let available = max(120, columnWidth > 0 ? columnWidth : view.bounds.width - 2 * padding)
      let token =
        "\(visibleTurns.count)/\(available)/\(margin)/\(size)/\(showInternal)/\(dark)"
        + visibleTurns.map {
          "\($0.id)\($0.model ?? "")\($0.started ?? 0)/\($0.finished ?? 0)\($0.answer.hashValue)\($0.reasoning?.hashValue ?? 0)\($0.thinkingMs ?? 0)\($0.status)\($0.steps.compactMap{$0["state"]=="running" ? $0["stdout"].text.utf16.count+$0["stderr"].text.utf16.count:nil})\($0.steps.last?["state"].text ?? "")\($0.steps.count)\($0.notes?.count ?? 0)\($0.phase ?? "")\($0.plan?.serialized.hashValue ?? 0)\($0.services.count)/\($0.serviceGroups?.count ?? 0)"
        }.joined()
      let revisions = visibleTurns.map {
        TranscriptRevision(turn: $0, dbID: self.store?.dbReplies[$0.id]?.id)
      }
      let serviceItems = visibleTurns.map(\.services)
      if !force && token == previous && previousServices == serviceItems
        && self.revisions == revisions
      {
        return
      }
      self.revisions = revisions
      previousServices = serviceItems
      previous = token
      let scroll = view.enclosingScrollView as? TranscriptScrollView
      let old = scroll?.position
      scroll?.startLayout()
      if columnWidth > 0, let container = view.textContainer {
        let inset = NSSize(width: max(0, margin - padding), height: 27)
        if view.textContainerInset != inset {
          view.textContainerInset = inset
          view.hideControls()
        }
        let width = available + 2 * padding
        if container.containerSize.width != width {
          container.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
        }
      }
      let selection = TranscriptSelection(
        view.selectedRange(), in: storage, positions: positions, turns: turns)
      let doc = NSMutableAttributedString()
      var prompts = [NSRange]()
      var footers = [NSRange]()
      cards.begin()
      codes.removeAll()
      positions.removeAll()
      actions.removeAll()
      let mono = NSFont.monospacedSystemFont(ofSize: size * 0.85, weight: .regular)
      let normal = NSFont.systemFont(ofSize: size)
      func add(
        _ text: String, _ font: NSFont, _ color: NSColor = WorkChatColor.body,
        extra: [NSAttributedString.Key: Any] = [:]
      ) {
        doc.append(
          NSAttributedString(
            string: text,
            attributes: extra.merging([.font: font, .foregroundColor: color]) { a, _ in a }))
      }
      let small = NSFont.preferredFont(forTextStyle: .callout)
      func link(_ label: String, _ action: @escaping () -> Void) {
        let key = "work:action-" + String(actions.count)
        actions[key] = action
        add(label, small, .secondaryLabelColor, extra: [.link: key])
      }
      func glyph(_ icon: String, _ label: String, _ key: String, dim: Bool = false) {
        guard let item = symbol(icon, label: label, dim: dim) else { return }
        let span = NSMutableAttributedString(attachment: item)
        span.addAttributes(
          [.link: key, .toolTip: label], range: NSRange(location: 0, length: span.length))
        doc.append(span)
      }
      func iconLink(_ icon: String, _ label: String, _ action: @escaping () -> Void) {
        let key = "work:action-" + String(actions.count)
        actions[key] = action
        glyph(icon, label, key)
      }
      func disclosure(
        _ key: String, title: String, meta: String, elapsed: String, icon: String?, hint: String,
        indent: CGFloat = 0, alert: Bool = false, open: Bool = false, first: Bool = false,
        lastSection: Bool = false
      ) {
        let start = doc.length
        let compact = indent > 0
        let style = NSMutableParagraphStyle()
        style.firstLineHeadIndent = indent
        style.headIndent = indent
        style.minimumLineHeight = 21
        style.paragraphSpacingBefore = first ? 2.4 : 0
        style.paragraphSpacing = compact ? (lastSection ? 19.7 : 6.45) : (open ? 8.7 : 15)
        style.lineBreakMode = .byTruncatingTail
        let attr: [NSAttributedString.Key: Any] = [.link: key, .toolTip: hint]
        if let icon {
          glyph(icon, "操作", key, dim: true)
          add("  ", small, .secondaryLabelColor, extra: attr)
        }
        let font = NSFont.preferredFont(forTextStyle: .body)
        let metaFont = NSFont.preferredFont(forTextStyle: .callout)
        let secondary = WorkChatColor.muted
        let suffix = elapsed.isEmpty ? "" : "    " + elapsed
        let usable = max(
          100,
          available - indent - (icon == nil ? 0 : 22))
        let maxLabel =
          usable - (suffix as NSString).size(withAttributes: [.font: font]).width - 24
        let label = (title as NSString).size(withAttributes: [.font: font]).width
        let detail = meta.isEmpty ? "" : " · " + meta
        let limit = max(65, min(maxLabel, usable * 0.82))
        let text = title.shortened(to: limit, font: font)
        add(text, font, WorkChatColor.muted, extra: attr)
        if !detail.isEmpty && label < limit - 28 {
          add(
            detail.shortened(to: limit - label, font: metaFont), metaFont,
            alert ? .systemOrange : secondary, extra: attr)
        }
        if !suffix.isEmpty { add(suffix, font, WorkChatColor.muted, extra: attr) }
        add(expanded.contains(key) ? "   ⌄" : "   ›", small, .tertiaryLabelColor, extra: attr)
        add("\n", small)
        doc.addAttribute(
          .paragraphStyle, value: style, range: NSRange(location: start, length: doc.length - start)
        )
      }
      let store = self.store
      if turns.count > windowSize {
        link("载入更早的对话 · 还有 \(turns.count-windowSize) 轮") { [weak self] in
          guard let self else { return }
          let anchor = self.turns.suffix(self.windowSize).first?.id
          self.windowSize += 32
          self.render(force: true)
          if let anchor { (self.view?.enclosingScrollView as? TranscriptScrollView)?.jump(anchor) }
        }
        add("\n\n", normal)
      }
      for turn in visibleTurns {

        footers.append(NSRange(location: 0, length: 0))
        positions[turn.id] = NSRange(location: doc.length, length: 1)
        let para = PromptPreview.style(turn.prompt, width: available, font: normal)
        let collapse = "work:step-prompt-" + turn.id
        let preview = PromptPreview.measure(
          turn.prompt, width: available, font: normal, paragraph: para)
        let long = preview != nil
        let body = expanded.contains(collapse) ? turn.prompt : preview ?? turn.prompt
        prompts.append(NSRange(location: doc.length, length: body.utf16.count))
        let text = PromptPreview.attributed(body, font: normal)
        text.addAttribute(
          .paragraphStyle, value: para, range: NSRange(location: 0, length: text.length))
        doc.append(text)
        let finalLine = para.mutableCopy() as! NSMutableParagraphStyle
        finalLine.paragraphSpacing = 4
        add("\n", normal, extra: [.paragraphStyle: finalLine])
        let last = (doc.string as NSString).paragraphRange(
          for: NSRange(location: doc.length - 1, length: 1))
        doc.addAttribute(.paragraphStyle, value: finalLine, range: last)
        let trailing = NSMutableParagraphStyle()
        trailing.alignment = .right
        trailing.paragraphSpacing = 12
        let actionStart = doc.length
        if let filenames = turn.filenames, !filenames.isEmpty {
          add(filenames.joined(separator: "、") + "    ", small, .secondaryLabelColor)
        }
        if long {
          add(expanded.contains(collapse) ? "收起" : "展开全文", small, extra: [.link: collapse])
          add("    ", small)
        }
        if turn.deployment == true, let path = turn.steps.first?["path"].text {
          link("重新审阅部署计划") { store?.prepareCompose(path) }
        } else if turn.filenames?.isEmpty == false {
          link("恢复到输入框") {
            store?.appendDraft(turn.prompt)
            store?.error = "请重新选择媒体附件。"
          }
        }
        if long || turn.deployment == true || turn.filenames?.isEmpty == false {
          trailing.tailIndent = -min(112, available * 0.45)
        }
        add("\n", small, extra: [.paragraphStyle: trailing])
        doc.addAttribute(
          .paragraphStyle, value: trailing,
          range: NSRange(location: actionStart, length: doc.length - actionStart))
        if !turn.planSteps.isEmpty && turn.id != turns.last?.id {
          let key = "work:step-plan-" + turn.id
          if available > 528 && knownPlans.insert(key).inserted && turn.active
            && UserDefaults.standard.object(forKey: "collapsePlans") as? Bool == false
          {
            expanded.insert(key)
          }
          add(
            (expanded.contains(key) ? "⌄  " : "›  ") + "执行计划   " + turn.planProgress + "    "
              + (turn.plan?["summary"].text ?? ""), small, extra: [.link: key])
          add("     ", small)
          link("查看详情") { store?.showHistory(turn, tab: .plan) }
          add("\n", normal)
          if expanded.contains(key) {
            for step in turn.planSteps {
              let label = "    " + Turn.stepLabel(step["state"].text) + "   " + step["title"].text
              if let i = turn.steps.firstIndex(where: {
                !step["id"].text.isEmpty && $0["planStepId"] == step["id"]
              }) {
                let dest = turn.stepKey(i)
                link(label) { [weak self] in
                  guard let self else { return }
                  self.expanded.insert(dest)
                  self.render(force: true, target: dest)
                  (self.view?.enclosingScrollView as? TranscriptScrollView)?.jump(dest)
                }
                add("\n", small)
              } else {
                add(label + "\n", small, .secondaryLabelColor)
              }
            }
          }
        }
        func markdown(_ prose: String, afterPhase: Bool = false) {
          for (i, part) in prose.components(separatedBy: "```").enumerated() {
            if i % 2 == 1 {
              let lines = part.split(
                separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
              let language =
                lines.count > 1
                ? String(lines[0]).trimmingCharacters(in: .whitespacesAndNewlines).lowercased() : ""
              let raw = lines.count > 1 ? String(lines[1]) : part
              let code = raw.hasSuffix("\n") ? String(raw.dropLast()) : raw
              let key = "work:copy-\(turn.id)-\(codes.count)"
              codes[key] = code
              let head = NSMutableParagraphStyle()
              head.tabStops = [NSTextTab(textAlignment: .right, location: available - 10)]
              head.firstLineHeadIndent = 9
              head.paragraphSpacingBefore = 12
              head.paragraphSpacing = 9
              head.minimumLineHeight = 23
              let start = doc.length
              add(
                (language.isEmpty
                  ? "text" : language.shortened(to: max(38, available - 230), font: mono)) + "\t",
                mono, .secondaryLabelColor)
              if ["sql", "mysql", "postgres", "postgresql", "pgsql", "sqlite"].contains(language) {
                link("放入查询编辑器") {
                  guard let store else { return }
                  store.dbSQL[store.selected] = code
                  store.inspect(.database)
                }
                add("     ", small)
              }
              if ["shell", "console", "bash", "zsh", "sh"].contains(language),
                store?.server != nil, store?.chat?.database == nil
              {
                link("打开终端") { store?.inspect(.terminal) }
                add("     ", small)
              }
              glyph("doc.on.doc", "复制代码", key)
              add(" 复制\n", small, .secondaryLabelColor, extra: [.link: key, .toolTip: "复制代码"])
              doc.addAttribute(
                .paragraphStyle, value: head,
                range: NSRange(location: start, length: doc.length - start))
              let style = NSMutableParagraphStyle()
              style.minimumLineHeight = size * 1.5
              style.paragraphSpacing = 0
              style.headIndent = 15
              style.firstLineHeadIndent = 15
              let blockStart = doc.length
              add(
                code + "\n", mono,
                extra: [
                  .paragraphStyle: style,
                ])
              doc.addAttribute(
                .workCodeBlock, value: true,
                range: NSRange(location: start, length: doc.length - start))
              for (offset, extra) in [(blockStart, true), (doc.length - 1, false)] {
                let lineRange = (doc.string as NSString).paragraphRange(
                  for: NSRange(location: offset, length: 1))
                let previous =
                  doc.attribute(.paragraphStyle, at: offset, effectiveRange: nil)
                  as? NSParagraphStyle
                let adjusted =
                  (previous?.mutableCopy() as? NSMutableParagraphStyle) ?? NSMutableParagraphStyle()
                if extra {
                  adjusted.paragraphSpacingBefore = 11
                } else {
                  adjusted.paragraphSpacing = 13
                }
                doc.addAttribute(.paragraphStyle, value: adjusted, range: lineRange)
              }
            } else {
              doc.append(
                ReplyText(size: size, width: available).render(
                  part, afterPhase: afterPhase && i == 0))
            }
          }
        }
        func notes(at index: Int) {
          for note in turn.notes ?? [] where min(note.position, turn.steps.count) == index {
            let paragraph = NSMutableParagraphStyle()
            paragraph.minimumLineHeight = 21
            paragraph.paragraphSpacing = 10
            let start = doc.length
            if note.kind == "url", let url = URL(string: note.detail),
              ["https", "http"].contains(url.scheme?.lowercased()), url.host != nil,
              url.user == nil, url.password == nil
            {
              add(note.title + "   ", small, .secondaryLabelColor)
              add(note.detail + "\n", small, .linkColor, extra: [.link: url, .toolTip: "在右栏预览网页"])
            } else if note.kind == "approve" {
              let key = "work:step-note-" + turn.id + "-" + note.id
              let title = note.approvalLabel(in: turn)
              let denied = title.contains("拒绝") || title.contains("失败")
              let tint = denied ? NSColor.systemRed : NSColor.secondaryLabelColor
              paragraph.firstLineHeadIndent = 19
              paragraph.headIndent = 19
              glyph(denied ? "xmark.circle" : "checkmark.circle", "审批记录", key, dim: true)
              add(
                "  " + title + (note.detail.isEmpty ? "" : expanded.contains(key) ? "   ⌄" : "   ›")
                  + "\n",
                small, tint, extra: [.link: key, .toolTip: note.detail])
              if expanded.contains(key), !note.detail.isEmpty {
                add(note.detail + "\n", small, .secondaryLabelColor)
              }
            } else {
              add(note.title + "  ·  " + note.detail + "\n", small, .secondaryLabelColor)
            }
            doc.addAttribute(
              .paragraphStyle, value: paragraph,
              range: NSRange(location: start, length: doc.length - start))
          }
        }
        var prose = ""
        let answer = turn.displayAnswer
        let failed = ["failed", "interrupted", "cancelled"].contains(turn.status)
        if let reasoning = turn.reasoning?.trimmingCharacters(in: .whitespacesAndNewlines),
          !reasoning.isEmpty
        {
          let thinkKey = "work:step-think-" + turn.id
          let sec = max(1, Int(((turn.thinkingMs ?? 1000) / 1000)))
          let label =
            turn.active && turn.answer.isEmpty && turn.steps.isEmpty
            ? "正在思考 · \(sec) 秒"
            : sec >= 60 ? "用时 \(sec / 60) 分钟 \(sec % 60) 秒" : "已思考 \(sec) 秒"
          disclosure(
            thinkKey, title: label, meta: "", elapsed: "", icon: "sparkles",
            hint: "展开或收起思考过程", open: expanded.contains(thinkKey), first: true)
          if expanded.contains(thinkKey) {
            let thinkStyle = NSMutableParagraphStyle()
            thinkStyle.firstLineHeadIndent = 22
            thinkStyle.headIndent = 22
            thinkStyle.minimumLineHeight = size * 1.55
            thinkStyle.paragraphSpacing = 10
            let tStart = doc.length
            add(reasoning + "\n", small, .secondaryLabelColor, extra: [.paragraphStyle: thinkStyle])
            doc.addAttribute(
              .workQuoteBar, value: true,
              range: NSRange(location: tStart, length: doc.length - tStart))
          }
        }
        let deciding = turn.id == turns.last?.id && decision != nil
        let blocks = turn.blocks(
          showInternal: showInternal, decision: deciding, result: store?.dbReplies[turn.id] != nil)
        for (blockIndex, block) in blocks.enumerated() {
          switch block {
          case .text(let text):
            prose = text
            if !(failed && text == answer && !text.contains("余额不足")) {
              if blockIndex > 0, case .phase = blocks[blockIndex - 1] {
                markdown(text, afterPhase: true)
              } else {
                markdown(text)
              }
            }
          case .service(let list):
            cards.append(list, turn: turn, to: doc, co: self)
            prose = ""
          case .notes(let i):
            notes(at: i)
            prose = ""
          case .phase(let group):
            let open =
              expanded.contains(group.id)
              || group.indices.contains {
                target == turn.stepKey($0) || expanded.contains("work:step-\(turn.id)-\($0)")
              }
            let header = group.caption(turn, after: prose, open: open)
            prose = ""
            let indices = group.indices
            for i in indices {
              let legacy = "work:step-\(turn.id)-\(i)"
              if expanded.remove(legacy) != nil {
                expanded.insert(turn.stepKey(i))
                expanded.insert(group.id)
              }
              if target == turn.stepKey(i) { expanded.insert(group.id) }
              positions[legacy] = NSRange(location: doc.length, length: 1)
            }
            disclosure(
              group.id, title: header.title, meta: header.meta, elapsed: group.elapsed(turn),
              icon: header.icon,
              hint: header.tip, alert: ["待确认", "待核实", "失败"].contains(group.status(turn)),
              open: open, first: blockIndex == 0)
            if !open { continue }
            for (batch, section) in group.sections.enumerated() {
              if section.count > 1, group.sections.count > 1, let first = section.first {
                let sectionKey = "work:step-section-" + turn.stepKey(first)
                if let target, section.contains(where: { turn.stepKey($0) == target }) {
                  expanded.insert(sectionKey)
                }
                let display = expanded.contains(sectionKey)
                var batchGroup = group
                batchGroup.sections = [section]
                let info = batchGroup.caption(turn, after: "", open: display, nested: true)
                disclosure(
                  sectionKey, title: info.title, meta: info.meta, elapsed: batchGroup.elapsed(turn),
                  icon: nil, hint: info.tip, indent: 24,
                  lastSection: batch == group.sections.count - 1 && !display)
                if !display { continue }
              }
              for i in section {
                let step = turn.steps[i]
                let key = turn.stepKey(i)
                positions[key] = NSRange(location: doc.length, length: 1)
                positions["work:step-\(turn.id)-\(i)"] = positions[key]
                let state =
                  step.notRun
                  ? (step["state"] == "skipped" ? "已跳过" : "未执行")
                  : step["stale"].flag ? "待核实" : Turn.stepLabel(step.liveState)
                let prefix = step["tool"] == "child_agent" ? "并行 \(batch+1)  " : ""
                var single = group
                single.sections = [[i]]
                let nested = section.count > 1 && group.sections.count > 1
                disclosure(
                  key, title: prefix + step.actionTitle, meta: state, elapsed: single.elapsed(turn),
                  icon: nil, hint: step.actionTitle, indent: nested ? 42 : 24,
                  alert: state == "失败" || state == "待核实")
                if expanded.contains(key) {
                  if !step["command"].text.isEmpty && store?.chat?.database == nil {
                    link("查看执行输出") { store?.showOutput(turn, key) }
                    add("\n", small)
                  }
                  for (name, caption) in [
                    ("command", "命令"), ("script", "脚本"), ("path", "路径"), ("cwd", "工作目录"),
                    ("stdout", "标准输出"), ("stderr", "错误输出"), ("exitCode", "退出码"),
                    ("backupPath", "备份路径"), ("rollback", "回滚"),
                  ]
                  where !step[name].text.isEmpty {
                    let value = step[name].text
                    add("    " + caption + "    ", small, .secondaryLabelColor)
                    link("复制") { store?.copyInChat(value) }
                    add("\n" + value + "\n", mono, name == "stderr" ? .systemRed : .labelColor)
                  }
                  if step["childRun"] != .null {
                    link("子任务详情与控制") { store?.review = turn }
                    add("\n", small)
                  }
                  if step["truncated"].flag { add("输出已截断\n", small, .secondaryLabelColor) }
                  if !step["changeId"].text.isEmpty {
                    link("查看文件变更") { store?.showHistory(turn, tab: .changes) }
                    add("\n", small)
                  }
                } else if step.liveState == "failed" {
                  let reason = [step["stderr"].text, step["stdout"].text]
                    .joined(separator: "\n")
                    .split(whereSeparator: \.isNewline)
                    .map { $0.trimmingCharacters(in: .whitespaces) }
                    .first { !$0.isEmpty } ?? ""
                  if !reason.isEmpty {
                    let rStyle = NSMutableParagraphStyle()
                    rStyle.firstLineHeadIndent = (nested ? 42 : 24) + 18
                    rStyle.headIndent = (nested ? 42 : 24) + 18
                    rStyle.paragraphSpacing = 6
                    add(
                      String(reason.prefix(160)) + "\n", small, .systemRed,
                      extra: [.paragraphStyle: rStyle])
                  }
                }
              }
            }
          case .result: cards.result(turn, to: doc, co: self)
          case .decision: cards.pending(turn, to: doc, co: self)
          case .feedback: if failed { cards.feedback(turn, to: doc, co: self) }
          }
        }
        if turn.active {
          if let label = turn.waitLabel(decision: deciding) {
            cards.wait(turn, label: label, to: doc, co: self)
          }
          add(
            "\u{200b}\n", .systemFont(ofSize: 1), extra: [.paragraphStyle: NSParagraphStyle.default]
          )
          continue
        }
        if !failed, let outcome = turn.outcome, outcome["level"] != "verified",
          !outcome["reason"].text.isEmpty
        {
          let key = "work:step-result-" + turn.id
          add(
            (expanded.contains(key) ? "⌄  " : "›  ") + outcome["reason"].text + "\n", small,
            extra: [.link: key])
          if expanded.contains(key) {
            for line in outcome["evidence"].list {
              add("   " + line.text + "\n", mono, .secondaryLabelColor)
            }
          }
        }
        let footerStart = doc.length
        let latest = turn.id == turns.last?.id
        let foot = NSMutableParagraphStyle()
        foot.minimumLineHeight = 24
        foot.paragraphSpacingBefore = 6
        foot.paragraphSpacing = latest ? 8 : 14
        foot.tabStops = [NSTextTab(textAlignment: .right, location: max(90, available - 2))]
        let info = NSFont.preferredFont(forTextStyle: .subheadline)
        if !answer.isEmpty {
          if latest {
            iconLink("doc.on.doc", "复制") { store?.copyInChat(answer) }
            add("     ", small)
            iconLink("text.quote", "引用") {
              store?.reference(TextReference(id: "quote:" + turn.id, kind: "引用文本", text: answer))
            }
          } else {
            add("                ", small)
            footers[footers.count - 1] = NSRange(location: footerStart, length: 1)
          }
        }
        if !turn.steps.isEmpty || turn.outcome != nil {
          if !answer.isEmpty { add("     ", small) }
          iconLink("doc.text.magnifyingglass", "执行回执 · " + turn.elapsed) { store?.review = turn }
        }
        let stamp = turn.chatTime
        let model = (turn.model ?? "").isEmpty ? "" : "模型：" + ModelDisplay.name(turn.model ?? "")
        let clipped = model.shortened(to: max(40, available - 175), font: info)
        let metadata = [clipped, stamp].filter { !$0.isEmpty }.joined(separator: "  ·  ")
        add(
          "\t" + metadata + (latest ? "" : "\n"), info, WorkChatColor.muted,
          extra: [.toolTip: model])
        doc.addAttribute(
          .paragraphStyle, value: foot,
          range: NSRange(location: footerStart, length: doc.length - footerStart))
      }
      view.highlightDisclosure(at: nil)
      view.serviceOffset = nil
      TranscriptRevision.replaceChangedText(in: storage, with: doc)
      cards.position(view)
      if view.prompts != prompts || view.responseFooters != footers
        || view.promptTurns.last?.id != visibleTurns.last?.id
      {
        view.hideControls()
      }
      view.responseFooters = footers
      view.promptTurns = Array(visibleTurns)
      view.prompts = prompts
      view.needsDisplay = true
      if let selection {
        if let range = selection.locate(in: storage, positions: positions, turns: turns) {
          view.setSelectedRange(range)
        } else {
          view.setSelectedRange(
            NSRange(location: min(selection.oldRange.location, storage.length), length: 0))
        }
      }
      scroll?.finishLayout(preserving: old, force: force && !reflow)
    }
  }
}
