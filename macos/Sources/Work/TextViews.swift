import SwiftUI

struct MessageInput: NSViewRepresentable {
  @Binding var text: String
  let servers: [String]
  let submit: () -> Void
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSTextView.scrollableTextView()
    let field = scroll.documentView as! NSTextView
    field.delegate = context.coordinator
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
    func textDidEndEditing(_ notification: Notification) { close() }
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
        ? owner.servers.map { "@" + $0 } : ["/检查服务器状态", "/查看所有服务", "/分析异常日志", "/列出磁盘用量"]
      suggestions = Array(
        values.filter { $0.localizedCaseInsensitiveContains(String(token)) }.prefix(7))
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
      p.setFrameOrigin(NSPoint(x: r.minX, y: r.maxY + 5))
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
      field.insertText(
        (value.hasPrefix("/") ? String(value.dropFirst()) : value) + " ", replacementRange: r)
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
      if selector == #selector(NSResponder.insertNewline(_:)) {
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
  override func draw(_ dirtyRect: NSRect) {
    if let manager = layoutManager, let container = textContainer, let storage = textStorage {
      let origin = textContainerOrigin
      let visible = manager.glyphRange(
        forBoundingRect: dirtyRect.offsetBy(dx: -origin.x, dy: -origin.y).insetBy(dx: -12, dy: -8),
        in: container)
      let chars = manager.characterRange(forGlyphRange: visible, actualGlyphRange: nil)
      NSColor.labelColor.withAlphaComponent(0.075).setFill()
      for prompt in prompts
      where NSMaxRange(prompt) <= storage.length && NSIntersectionRange(prompt, chars).length > 0 {
        let glyphs = manager.glyphRange(forCharacterRange: prompt, actualCharacterRange: nil)
        let bounds = manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
          dx: origin.x, dy: origin.y)
        NSBezierPath(roundedRect: bounds.insetBy(dx: -12, dy: -6), xRadius: 10, yRadius: 10).fill()
      }
    }
    super.draw(dirtyRect)
  }
}

// A single selectable document keeps selection intact across turns and code.
struct Transcript: NSViewRepresentable {
  let turns: [Turn]
  func makeCoordinator() -> Coordinator { Coordinator() }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSScrollView()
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
    v.textContainerInset = NSSize(width: 26, height: 20)
    v.linkTextAttributes = [
      .foregroundColor: NSColor.secondaryLabelColor, .cursor: NSCursor.pointingHand,
    ]
    context.coordinator.view = v
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.turns = turns
    context.coordinator.render()
  }
  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    weak var view: TranscriptView?
    var turns = [Turn](), expanded = Set<String>(), codes = [String: String]()
    var previous = ""
    func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
      let key = (link as? URL)?.absoluteString ?? (link as? String ?? "")
      if let code = codes[key] {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(code, forType: .string)
      } else if key.hasPrefix("work:step") {
        if !expanded.insert(key).inserted { expanded.remove(key) }
        render(force: true)
      } else if let url = URL(string: key), ["http", "https"].contains(url.scheme) {
        NSWorkspace.shared.open(url)
      }
      return true
    }
    func render(force: Bool = false) {
      guard let view, let storage = view.textStorage else { return }
      let token = turns.map {
        "\($0.id)\($0.answer.hashValue)\($0.status)\($0.steps.last?.serialized.hashValue ?? 0)"
      }.joined()
      if !force && token == previous { return }
      previous = token
      let follow = view.visibleRect.maxY >= view.bounds.height - 45
      let selection = view.selectedRange()
      let doc = NSMutableAttributedString()
      var prompts = [NSRange]()
      codes.removeAll()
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
      for turn in turns {
        let para = NSMutableParagraphStyle()
        para.alignment = .right
        para.paragraphSpacing = 19
        para.headIndent = 52
        para.firstLineHeadIndent = 52
        para.lineSpacing = 3
        prompts.append(NSRange(location: doc.length, length: turn.prompt.utf16.count))
        add(turn.prompt, normal, extra: [.paragraphStyle: para])
        add("\n", normal, extra: [.paragraphStyle: para])
        for (i, step) in turn.steps.enumerated() {
          let key = "work:step-\(turn.id)-\(i)"
          let line = step["summary"].text.isEmpty ? step["tool"].text : step["summary"].text
          let tight = NSMutableParagraphStyle()
          tight.lineBreakMode = .byTruncatingTail
          add(
            (expanded.contains(key) ? "⌄ " : "› ") + step["state"].text + "  "
              + String(line.prefix(110)) + "\n", .systemFont(ofSize: 12),
            extra: [.link: key, .paragraphStyle: tight])
          if expanded.contains(key) {
            add(step["command"].text + "\n", mono, .secondaryLabelColor)
            add(step["stdout"].text + "\n", mono)
            add(step["stderr"].text + "\n", mono, .systemRed)
          }
        }
        for (i, part) in turn.answer.components(separatedBy: "```").enumerated() {
          if i % 2 == 1 {
            let lines = part.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
            let code = lines.count > 1 ? String(lines[1]) : part
            let key = "work:copy-\(turn.id)-\(i)"
            codes[key] = code
            add("复制代码\n", .systemFont(ofSize: 12), extra: [.link: key])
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
              doc.append(native)
              add("\n", normal)
            }
          }
        }
        add(
          turn.active ? (turn.status == "waiting" ? "等待确认…\n\n" : "运行中…\n\n") : "\n\n",
          .systemFont(ofSize: 12), .secondaryLabelColor)
      }
      storage.setAttributedString(doc)
      view.prompts = prompts
      view.needsDisplay = true
      if selection.length > 0 && NSMaxRange(selection) <= storage.length {
        view.setSelectedRange(selection)
      } else if follow && !force {
        view.scrollToEndOfDocument(nil)
      }
    }
  }
}
