import SwiftUI

final class DraftEditor: NSTextView {
  weak var owner: Workspace?
  override func becomeFirstResponder() -> Bool {
    let result = super.becomeFirstResponder()
    if result {
      Task { @MainActor [weak self] in
        if let self, self.window?.firstResponder === self { self.owner?.inputFocused = true }
      }
    }
    return result
  }
  override func resignFirstResponder() -> Bool {
    let result = super.resignFirstResponder()
    if result {
      Task { @MainActor [weak self] in
        if let self, self.owner?.messageEditor === self, self.window?.firstResponder !== self {
          self.owner?.inputFocused = false
        }
      }
    }
    return result
  }
  override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
    if let urls = sender.draggingPasteboard.readObjects(
      forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty,
      let owner, let row = owner.chat
    {
      guard !row.isDemo, row.database == nil, !owner.uploading.contains(row.id) else {
        return false
      }
      owner.confirmUpload(urls, row: row)
      return true
    }
    return super.performDragOperation(sender)
  }
}
struct MessageInput: NSViewRepresentable {
  @Binding var text: String
  let store: Workspace
  let servers: [String]
  let submit: () -> Void
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSScrollView()
    let field = DraftEditor(frame: scroll.contentView.bounds)
    field.isVerticallyResizable = true
    field.isHorizontallyResizable = false
    field.autoresizingMask = [.width]
    field.maxSize = NSSize(
      width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    field.textContainer?.widthTracksTextView = true
    field.textContainer?.containerSize = NSSize(
      width: scroll.contentSize.width, height: CGFloat.greatestFiniteMagnitude)
    field.owner = store
    scroll.documentView = field
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    field.delegate = context.coordinator
    store.messageEditor = field
    field.drawsBackground = false
    scroll.drawsBackground = false
    field.font = .systemFont(ofSize: 14)
    field.isRichText = false
    field.isAutomaticQuoteSubstitutionEnabled = false
    field.isAutomaticDashSubstitutionEnabled = false
    field.isAutomaticTextReplacementEnabled = false
    field.isAutomaticSpellingCorrectionEnabled = false
    field.string = text
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.owner = self
    let field = scroll.documentView as! NSTextView
    guard !field.hasMarkedText() else { return }
    if field.isEditable != context.environment.isEnabled {
      field.isEditable = context.environment.isEnabled
      if !field.isEditable {
        context.coordinator.close()
        if field.window?.firstResponder === field { field.window?.makeFirstResponder(nil) }
      }
    }
    if field.string != text {
      field.string = text
      context.coordinator.close()
    }
  }
  static func dismantleNSView(_ view: NSScrollView, coordinator: Coordinator) {
    if coordinator.owner.store.messageEditor === view.documentView {
      coordinator.owner.store.inputFocused = false
    }
    coordinator.close()
  }
  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    var owner: MessageInput
    init(_ owner: MessageInput) { self.owner = owner }
    var panel: NSPanel?
    var suggestions = [String]()
    var range = NSRange()
    var index = 0
    weak var field: NSTextView?
    func close() {
      if let panel { panel.parent?.removeChildWindow(panel) }
      panel?.orderOut(nil)
      panel = nil
      suggestions = []
      index = 0
    }
    func textDidBeginEditing(_ notification: Notification) { owner.store.inputFocused = true }
    func textDidEndEditing(_ notification: Notification) {
      owner.store.inputFocused = false
      close()
    }
    func textDidChange(_ note: Notification) {
      guard let f = note.object as? NSTextView, !f.hasMarkedText() else { return }
      owner.text = f.string
      field = f
      close()
      let cursor = f.selectedRange().location
      let before = (f.string as NSString).substring(to: cursor)
      guard let token = before.split(whereSeparator: { $0.isWhitespace }).last,
        before.last?.isWhitespace == false,
        token.first == "@" || token.first == "/"
      else { return }
      let values =
        token.first == "@"
        ? owner.servers.map { "@" + $0 } : WorkCommand.suggestions(owner.store.chat)
      suggestions = Array(
        values.filter {
          $0.localizedCaseInsensitiveContains(String(token.dropFirst())) || token.count == 1
        }.prefix(7))
      guard !suggestions.isEmpty else { return }
      range = NSRange(location: cursor - token.utf16.count, length: token.utf16.count)
      let p = NSPanel(
        contentRect: .zero, styleMask: [.nonactivatingPanel, .titled, .fullSizeContentView],
        backing: .buffered, defer: false)
      p.titleVisibility = .hidden
      p.titlebarAppearsTransparent = true
      p.hidesOnDeactivate = true
      panel = p
      render()
      let r = f.firstRect(forCharacterRange: f.selectedRange(), actualRange: nil)
      let screen = f.window?.screen?.visibleFrame ?? r
      let origin = NSPoint(
        x: min(max(r.minX, screen.minX), screen.maxX - p.frame.width),
        y: r.maxY + p.frame.height + 5 < screen.maxY
          ? r.maxY + 5 : max(screen.minY, r.minY - p.frame.height - 5))
      p.setFrameOrigin(origin)
      f.window?.addChildWindow(p, ordered: .above)
      p.orderFront(nil)
    }
    func render() {
      let current = index
      let choose: (Int) -> Void = { [weak self] position in self?.pick(position) }
      let v = NSHostingView(
        rootView: VStack(alignment: .leading, spacing: 4) {
          ForEach(Array(suggestions.enumerated()), id: \.offset) { i, s in
            Button {
              choose(i)
            } label: {
              Text(s).frame(maxWidth: .infinity, alignment: .leading).padding(5)
            }
            .buttonStyle(.plain).background(
              i == current ? Color.accentColor.opacity(0.16) : Color.clear)
          }
        }.frame(width: 240).padding(8))
      panel?.contentView = v
      panel?.setContentSize(v.fittingSize)
    }
    func pick(_ n: Int) {
      guard suggestions.indices.contains(n), let field, !field.hasMarkedText() else { return }
      let value = suggestions[n]
      let r = range
      close()
      if value.hasPrefix("/"), let key = value.dropFirst().split(separator: " ").first,
        let cmd = WorkCommand(rawValue: String(key))
      {
        field.insertText("", replacementRange: r)
        let prompt = cmd.apply(owner.store)
        if !prompt.isEmpty { field.insertText(prompt, replacementRange: field.selectedRange()) }
      } else {
        field.insertText(value + " ", replacementRange: r)
      }
    }
    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
      guard !textView.hasMarkedText() else { return false }
      if panel != nil {
        switch selector {
        case #selector(NSResponder.moveDown(_:)):
          index = (index + 1) % suggestions.count
          render()
          return true
        case #selector(NSResponder.moveUp(_:)):
          index = (index + suggestions.count - 1) % suggestions.count
          render()
          return true
        case #selector(NSResponder.cancelOperation(_:)):
          close()
          return true
        case #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertTab(_:)):
          pick(index)
          return true
        default: break
        }
      }
      if selector == #selector(NSResponder.cancelOperation(_:)), textView.string.isEmpty,
        owner.store.chat?.current?.active == true
      {
        owner.store.decide("cancel")
        return true
      }
      if selector == #selector(NSResponder.insertNewline(_:))
        || (selector == #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:))
          && NSApp.currentEvent?.modifierFlags.contains(.option) == true)
      {
        if NSApp.currentEvent?.modifierFlags.contains(.shift) == true {
          textView.insertNewlineIgnoringFieldEditor(nil)
        } else {
          owner.submit()
        }
        return true
      }
      return false
    }
  }
}

// Draw behind the user text, keeping the original glyphs selectable. AppKit
// recomputes glyph positions when the inspector or window changes width.
final class TranscriptView: NSTextView {
  var prompts = [NSRange]()
  weak var store: Workspace?
  var promptTurns = [Turn]()
  private var hoverArea: NSTrackingArea?
  private var hovered: Turn?
  private lazy var controls: NSStackView = {
    let bar = NSStackView()
    bar.spacing = 4
    for (i, action) in [("doc.on.doc", "复制"), ("pencil", "编辑"), ("arrow.clockwise", "重新发送")]
      .enumerated()
    {
      guard let icon = NSImage(systemSymbolName: action.0, accessibilityDescription: action.1)
      else { continue }
      let button = NSButton(image: icon, target: self, action: #selector(performPrompt(_:)))
      button.tag = i
      button.toolTip = action.1
      button.isBordered = false
      button.contentTintColor = .secondaryLabelColor
      button.widthAnchor.constraint(equalToConstant: 22).isActive = true
      bar.addArrangedSubview(button)
    }
    bar.isHidden = true
    addSubview(bar)
    return bar
  }()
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
    for (prompt, turn) in zip(prompts, promptTurns) where NSMaxRange(prompt) <= length {
      let glyphs = manager.glyphRange(forCharacterRange: prompt, actualCharacterRange: nil)
      var rect = manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
        dx: origin.x, dy: origin.y)
      let bottom = rect.maxY
      rect.size.height += 27
      if rect.insetBy(dx: -70, dy: -5).contains(pt) {
        hovered = turn
        controls.arrangedSubviews.last?.isHidden =
          turn.deployment == true || turn.filenames?.isEmpty == false
        controls.frame = NSRect(x: rect.maxX - 72, y: bottom + 7, width: 74, height: 19)
        controls.isHidden = false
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
  }
  override func mouseExited(with event: NSEvent) {
    hideControls()
    super.mouseExited(with: event)
  }
  @objc private func performPrompt(_ sender: NSButton) {
    guard let turn = hovered else { return }
    switch sender.tag {
    case 0: copyText(turn.prompt)
    case 1:
      store?.appendDraft(turn.prompt)
      store?.focusInput()
    default: store?.submit(override: turn.prompt)
    }
  }
  override func draw(_ dirtyRect: NSRect) {
    if let manager = layoutManager, let container = textContainer, let storage = textStorage {
      let origin = textContainerOrigin
      let visible = manager.glyphRange(
        forBoundingRect: dirtyRect.offsetBy(dx: -origin.x, dy: -origin.y).insetBy(dx: -12, dy: -8),
        in: container)
      let chars = manager.characterRange(forGlyphRange: visible, actualGlyphRange: nil)
      NSColor.textBackgroundColor.setFill()
      NSColor.separatorColor.setStroke()
      for prompt in prompts
      where NSMaxRange(prompt) <= storage.length && NSIntersectionRange(prompt, chars).length > 0 {
        let glyphs = manager.glyphRange(forCharacterRange: prompt, actualCharacterRange: nil)
        let bounds = manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
          dx: origin.x, dy: origin.y)
        let path = NSBezierPath(
          roundedRect: bounds.insetBy(dx: -14, dy: -9), xRadius: 12, yRadius: 12)
        path.fill()
        path.lineWidth = 0.7
        path.stroke()
      }
    }
    super.draw(dirtyRect)
  }
}

private final class TranscriptScrollView: NSScrollView {
  override func setFrameSize(_ newSize: NSSize) {
    let atEnd = (documentView?.frame.maxY ?? 0) - documentVisibleRect.maxY < 35
    super.setFrameSize(newSize)
    if atEnd, let view = documentView, view.frame.height > contentSize.height {
      contentView.scroll(to: NSPoint(x: 0, y: view.frame.height - contentSize.height))
      reflectScrolledClipView(contentView)
    }
  }
}

// A single selectable document keeps selection intact across turns and code.
struct Transcript: NSViewRepresentable {
  let turns: [Turn]
  let store: Workspace
  let focus: String?
  var width: CGFloat = 0
  var measured: ((CGFloat) -> Void)? = nil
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
    v.textContainer?.widthTracksTextView = true
    v.textContainer?.heightTracksTextView = false
    v.textContainer?.containerSize = NSSize(
      width: scroll.contentSize.width, height: CGFloat.greatestFiniteMagnitude)
    scroll.documentView = v
    v.delegate = context.coordinator
    v.isEditable = false
    v.isSelectable = true
    v.isRichText = true
    v.drawsBackground = false
    scroll.drawsBackground = false
    v.textContainerInset = NSSize(width: 30, height: 16)
    v.linkTextAttributes = [
      .foregroundColor: NSColor.secondaryLabelColor, .cursor: NSCursor.pointingHand,
    ]
    context.coordinator.view = v
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.layoutWidth = width
    context.coordinator.measured = measured
    context.coordinator.view?.store = store
    context.coordinator.store = store
    context.coordinator.turns = turns
    context.coordinator.render(target: focus)
    if let focus, let range = context.coordinator.positions[focus] {
      context.coordinator.view?.scrollRangeToVisible(range)
      DispatchQueue.main.async { if store.turnFocus == focus { store.turnFocus = nil } }
    }
  }
  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    weak var store: Workspace?
    weak var view: TranscriptView?
    var positions = [String: NSRange]()
    var actions = [String: () -> Void]()
    var turns = [Turn](), expanded = Set<String>(), codes = [String: String]()
    var previous = ""
    func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
      let key = (link as? URL)?.absoluteString ?? (link as? String ?? "")
      if let action = actions[key] {
        action()
      } else if let code = codes[key] {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(code, forType: .string)
      } else if key.hasPrefix("work:step") {
        if !expanded.insert(key).inserted { expanded.remove(key) }
        render(force: true)
      } else if let url = URL(string: key), ["http", "https"].contains(url.scheme?.lowercased()) {
        guard let store, url.host != nil, url.user == nil, url.password == nil else { return true }
        store.browserURLs[store.selected] = url
        store.inspect(.browser)
      }
      return true
    }
    var layoutWidth: CGFloat = 0
    var measured: ((CGFloat) -> Void)?
    var windowSize = 32
    var knownPlans = Set<String>()
    func render(force: Bool = false, target: String? = nil) {
      guard let view, let storage = view.textStorage else { return }
      if let target, let i = turns.firstIndex(where: { $0.id == target }) {
        windowSize = max(windowSize, turns.count - i)
      }
      if let target, target.hasPrefix("work:step-"), expanded.insert(target).inserted {
        previous = ""
      }
      let visibleTurns = turns.suffix(windowSize)
      let actualWidth = layoutWidth > 0 ? layoutWidth : view.bounds.width
      let token =
        String(visibleTurns.count) + String(Int(actualWidth))
        + visibleTurns.map {
          "\($0.id)\($0.answer.hashValue)\($0.status)\($0.steps.compactMap{$0["state"]=="running" ? $0["stdout"].text.utf16.count+$0["stderr"].text.utf16.count:nil})\($0.steps.last?["state"].text ?? "")\($0.steps.count)\($0.notes?.count ?? 0)\($0.phase ?? "")\($0.plan?.serialized.hashValue ?? 0)\($0.services.count)"
        }.joined()
      if !force && token == previous { return }
      previous = token
      let follow = view.visibleRect.maxY >= view.bounds.height - 45
      let previousOrigin = view.enclosingScrollView?.contentView.bounds.origin
      let selection = view.selectedRange()
      let doc = NSMutableAttributedString()
      var prompts = [NSRange]()
      codes.removeAll()
      positions.removeAll()
      actions.removeAll()
      let mono = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
      let normal = NSFont.systemFont(ofSize: 14)
      func add(
        _ text: String, _ font: NSFont, _ color: NSColor = .labelColor,
        extra: [NSAttributedString.Key: Any] = [:]
      ) {
        doc.append(
          NSAttributedString(
            string: text,
            attributes: extra.merging([.font: font, .foregroundColor: color]) { a, _ in a }))
      }
      let small = NSFont.systemFont(ofSize: 12)
      func link(_ label: String, _ action: @escaping () -> Void) {
        let key = "work:action-" + String(actions.count)
        actions[key] = action
        add(label, small, extra: [.link: key])
      }
      func iconLink(_ icon: String, _ label: String, _ action: @escaping () -> Void) {
        guard let image = NSImage(systemSymbolName: icon, accessibilityDescription: label) else {
          link(label, action)
          return
        }
        let key = "work:action-" + String(actions.count)
        actions[key] = action
        let item = NSTextAttachment()
        item.image = image
        item.bounds = NSRect(x: 0, y: -2, width: 15, height: 14)
        let span = NSMutableAttributedString(attachment: item)
        span.addAttributes(
          [.link: key, .toolTip: label], range: NSRange(location: 0, length: span.length))
        doc.append(span)
      }
      let store = self.store
      if turns.count > windowSize {
        link("载入更早的对话 · 还有 \(turns.count-windowSize) 轮") { [weak self] in
          guard let self else { return }
          let anchor = self.turns.suffix(self.windowSize).first?.id
          self.windowSize += 32
          self.render(force: true)
          if let anchor, let r = self.positions[anchor] { self.view?.scrollRangeToVisible(r) }
        }
        add("\n\n", normal)
      }
      for turn in visibleTurns {
        positions[turn.id] = NSRange(location: doc.length, length: 1)
        let para = NSMutableParagraphStyle()
        para.alignment = .right
        para.paragraphSpacing = 11
        let lines = turn.prompt.components(separatedBy: "\n")
        let wide = turn.prompt.count > 120 || lines.count > 3
        let long = turn.prompt.count > 900 || lines.count > 12
        let collapse = "work:step-prompt-" + turn.id
        let body =
          long && !expanded.contains(collapse)
          ? String(lines.prefix(8).joined(separator: "\n").prefix(450)) + "…" : turn.prompt
        para.headIndent = max(0, actualWidth - 62) * (wide ? 0.10 : 0.21)
        para.firstLineHeadIndent = para.headIndent
        para.lineSpacing = 3
        prompts.append(NSRange(location: doc.length, length: body.utf16.count))
        add(body, normal, extra: [.paragraphStyle: para])
        add("\n", normal, extra: [.paragraphStyle: para])
        let trailing = NSMutableParagraphStyle()
        trailing.alignment = .right
        trailing.paragraphSpacing = 11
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
          add("                       ", small)
        }
        add("\n", small, extra: [.paragraphStyle: trailing])
        doc.addAttribute(
          .paragraphStyle, value: trailing,
          range: NSRange(location: actionStart, length: doc.length - actionStart))
        if !turn.planSteps.isEmpty && turn.id != turns.last?.id {
          let key = "work:step-plan-" + turn.id
          if actualWidth > 560 && knownPlans.insert(key).inserted && turn.active
            && !UserDefaults.standard.bool(forKey: "collapsePlans")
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
                let dest = "work:step-\(turn.id)-\(i)"
                link(label) { [weak self] in
                  guard let self else { return }
                  self.expanded.insert(dest)
                  self.render(force: true)
                  if let range = self.positions[dest] { self.view?.scrollRangeToVisible(range) }
                }
                add("\n", small)
              } else {
                add(label + "\n", small, .secondaryLabelColor)
              }
            }
          }
        }
        func markdown(_ prose: String) {
          for (i, part) in prose.components(separatedBy: "```").enumerated() {
            if i % 2 == 1 {
              let lines = part.split(
                separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
              let code = lines.count > 1 ? String(lines[1]) : part
              let key = "work:copy-\(turn.id)-\(codes.count)"
              codes[key] = code
              add("复制代码", .systemFont(ofSize: 12), extra: [.link: key])
              if let language = lines.first,
                ["sql", "mysql", "postgresql", "sqlite"].contains(language.lowercased())
              {
                add("     ", small)
                link("放入查询编辑器") {
                  guard let store, !store.isDemo else { return }
                  store.dbSQL[store.selected] = code
                  store.inspect(.database)
                }
              }
              add("\n", small)
              add(
                code + "\n", mono,
                extra: [.backgroundColor: NSColor.labelColor.withAlphaComponent(0.045)])
            } else {
              for line in part.components(separatedBy: "\n") {
                let title = line.hasPrefix("#")
                let source = title ? String(line.drop(while: { $0 == "#" })) : line
                let md =
                  (try? AttributedString(
                    markdown: source,
                    options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
                  ?? AttributedString(source)
                let native = NSMutableAttributedString(attributedString: NSAttributedString(md))
                native.enumerateAttribute(.link, in: NSRange(location: 0, length: native.length)) {
                  value, range, _ in
                  if let value,
                    !["http", "https"].contains(URL(string: String(describing: value))?.scheme)
                  {
                    native.removeAttribute(.link, range: range)
                  }
                }
                var start = 0
                for run in md.runs {
                  let intent = run.inlinePresentationIntent
                  let font =
                    title || intent?.contains(.stronglyEmphasized) == true
                    ? NSFont.boldSystemFont(ofSize: title ? 17 : 14) : normal
                  let length = String(md[run.range].characters).utf16.count
                  native.addAttributes(
                    [
                      .font: intent?.contains(.code) == true ? mono : font,
                      .foregroundColor: NSColor.labelColor,
                    ], range: NSRange(location: start, length: length))
                  start += length
                }
                let paragraph = NSMutableParagraphStyle()
                paragraph.lineSpacing = 3
                paragraph.paragraphSpacing = title ? 7 : 5
                native.addAttribute(
                  .paragraphStyle, value: paragraph,
                  range: NSRange(location: 0, length: native.length))
                doc.append(native)
                add("\n", normal, extra: [.paragraphStyle: paragraph])
              }
            }
          }
        }
        func notes(at index: Int) {
          for note in turn.notes ?? [] where min(note.position, turn.steps.count) == index {
            let paragraph = NSMutableParagraphStyle()
            paragraph.paragraphSpacing = 6
            if note.kind == "url", let url = URL(string: note.detail),
              ["https", "http"].contains(url.scheme?.lowercased()), url.host != nil,
              url.user == nil, url.password == nil
            {
              add(note.title + "   ", small, .secondaryLabelColor)
              add(
                note.detail + "\n", small,
                extra: [.link: url, .paragraphStyle: paragraph, .toolTip: "在右栏预览网页"])
              continue
            }
            add(
              "↳  " + note.title + "  ·  " + note.detail + "\n", small,
              note.kind == "approve" ? .systemOrange : .secondaryLabelColor,
              extra: [.paragraphStyle: paragraph])
          }
        }
        for (i, step) in turn.steps.enumerated() {
          for segment in turn.preceding ?? [] where String(segment.before) == step["index"].text {
            markdown(segment.text)
          }
          notes(at: i)
          if step["category"] == "internal" && !UserDefaults.standard.bool(forKey: "showInternal") {
            continue
          }
          let key = "work:step-\(turn.id)-\(i)"
          positions[key] = NSRange(location: doc.length, length: 1)
          let line = step["summary"].text.isEmpty ? step["tool"].text : step["summary"].text
          let tight = NSMutableParagraphStyle()
          tight.lineBreakMode = .byTruncatingTail
          tight.paragraphSpacing = 6
          let duration =
            (Int(step["elapsedMs"].text) ?? 0) <= 0 ? "" : "    " + step["elapsedMs"].text + " ms"
          let state =
            step["category"] == "denied"
            ? "未执行"
            : step["childRun"]["partial"].flag
              ? "部分完成" : step["stale"].flag ? "需重新核实" : Turn.stepLabel(step["state"].text)
          add(
            (expanded.contains(key) ? "⌄  " : "›  ") + state + "    " + String(line.prefix(110))
              + duration + "\n", small, extra: [.link: key, .paragraphStyle: tight])
          if expanded.contains(key) {
            for name in ["command", "stdout", "stderr", "exitCode", "backupPath", "rollback"]
            where !step[name].text.isEmpty {
              let value = step[name].text
              add("    " + name + "    ", small, .secondaryLabelColor)
              link("复制") { copyText(value) }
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
          }
        }
        for segment in turn.preceding ?? []
        where !turn.steps.contains(where: { $0["index"].text == String(segment.before) }) {
          markdown(segment.text)
        }
        notes(at: turn.steps.count)
        if !turn.services.isEmpty {
          link("服务与监控 · \(turn.services.count)") { store?.showHistory(turn, tab: .services) }
          add("\n", normal)
          for service in turn.services.prefix(8) {
            link("    " + service["name"].text + "      " + service["statusText"].text) {
              store?.showHistory(turn, tab: .services)
            }
            add("    ", small)
            link("追问") { store?.appendDraft("请继续检查服务 " + service["name"].text + "。") }
            add("\n", small)
          }
        }
        if !turn.answer.isEmpty { markdown(turn.answer) }
        if let outcome = turn.outcome, !outcome["reason"].text.isEmpty {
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
        if let result = store?.dbReplies[turn.id] {
          link("查看查询结果 · " + result.note) { store?.review = turn }
          add("\n", small)
        }
        if turn.status == "waiting" { continue }
        let stamp =
          turn.started.map {
            Date(timeIntervalSince1970: Double($0) / 1000).formatted(
              date: .omitted, time: .shortened)
          } ?? ""
        let credit = [turn.statusTitle, turn.elapsed].filter {
          !$0.isEmpty
        }
        .joined(separator: "  ·  ")
        add("\n", .systemFont(ofSize: 5))
        add(
          credit, small,
          turn.status == "failed"
            ? .systemRed
            : turn.outcome?["level"] == "verified" ? .systemGreen : .secondaryLabelColor)
        if !turn.steps.isEmpty || turn.outcome != nil {
          add("     ", small)
          iconLink("doc.text.magnifyingglass", "执行回执") { store?.review = turn }
        }
        if !turn.answer.isEmpty {
          add("     ", small)
          iconLink("doc.on.doc", "复制") { copyText(turn.answer) }
          add("     ", small)
          iconLink("text.quote", "引用") {
            store?.appendDraft(
              turn.answer.components(separatedBy: "\n").map { "> " + $0 }.joined(separator: "\n")
                + "\n")
          }
        }
        let metadata = [turn.model ?? "", stamp].filter { !$0.isEmpty }.joined(separator: "  ·  ")
        if !metadata.isEmpty {
          let foot = NSMutableParagraphStyle()
          foot.tabStops = [
            NSTextTab(textAlignment: .right, location: max(265, actualWidth - 76))
          ]
          let line = (doc.string as NSString).lineRange(
            for: NSRange(location: doc.length, length: 0))
          if line.length > 0 { doc.addAttribute(.paragraphStyle, value: foot, range: line) }
          add(
            (actualWidth < 475 ? "      " : "\t") + metadata, small, .secondaryLabelColor,
            extra: [.paragraphStyle: foot])
        }
        add("\n\n", normal)
      }
      storage.setAttributedString(doc)
      if view.promptTurns.last?.id != visibleTurns.last?.id { view.hideControls() }
      view.promptTurns = Array(visibleTurns)
      view.prompts = prompts
      if let measured, let manager = view.layoutManager, let container = view.textContainer {
        manager.ensureLayout(for: container)
        let height =
          ceil(manager.usedRect(for: container).height) + 2 * view.textContainerInset.height
        DispatchQueue.main.async { measured(height) }
      }
      view.needsDisplay = true
      if selection.length > 0 && NSMaxRange(selection) <= storage.length {
        view.setSelectedRange(selection)
      } else if follow && !force {
        view.scrollToEndOfDocument(nil)
      } else if let previousOrigin, let scroll = view.enclosingScrollView {
        scroll.contentView.scroll(to: previousOrigin)
        scroll.reflectScrolledClipView(scroll.contentView)
      }
    }
  }
}
