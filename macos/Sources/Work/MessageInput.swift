import SwiftUI

final class DraftEditor: NSTextView {
  weak var owner: Workspace?
  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    guard window?.firstResponder === self, !hasMarkedText(), isEditable,
      [36, 76].contains(event.keyCode),
      !event.modifierFlags.intersection([.command, .control]).isEmpty,
      !event.modifierFlags.contains(.shift), let co = delegate as? MessageInput.Coordinator
    else { return super.performKeyEquivalent(with: event) }
    if co.panel != nil { co.pick(co.index) } else { co.owner.submit() }
    return true
  }
  override func paste(_ sender: Any?) {
    guard !hasMarkedText(), let owner, let row = owner.chat,
      let text = NSPasteboard.general.string(forType: .string), let card = TextReference.paste(text)
    else {
      let previous = string
      super.paste(sender)
      if let owner, string != previous, !string.isEmpty {
        if let row = owner.chat { owner.edit(row.id) { $0.pasted = true } }
        else { owner.pastedWelcome = true }
      }
      return
    }
    addReference(card, ownerID: row.id)
  }
  func addReference(_ card: TextReference, ownerID: String) {
    guard ownerID == owner?.selected else { return }
    owner?.reference(card, owner: ownerID)
    undoManager?.registerUndo(withTarget: self) { editor in
      editor.owner?.removeReference(card.id, owner: ownerID)
      editor.undoManager?.registerUndo(withTarget: editor) {
        $0.addReference(card, ownerID: ownerID)
      }
    }
  }
  override func becomeFirstResponder() -> Bool {
    let result = super.becomeFirstResponder()
    if result {
      alignment = .left
      baseWritingDirection = .leftToRight
      if string.isEmpty {
        setSelectedRange(NSRange(location: 0, length: 0))
        scrollRangeToVisible(NSRange(location: 0, length: 0))
      }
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
      guard row.database == nil, !owner.uploading.contains(row.id) else {
        return false
      }
      owner.confirmUpload(urls, row: row)
      return true
    }
    return super.performDragOperation(sender)
  }
}
private final class DraftScrollView: NSScrollView {
  override func layout() {
    super.layout()
    guard let textView = documentView as? NSTextView else { return }
    let w = max(1, contentSize.width)
    let h = max(1, contentSize.height)
    if abs(textView.minSize.width - w) > 0.5 || abs(textView.minSize.height - h) > 0.5 {
      textView.minSize = NSSize(width: w, height: h)
    }
    if abs(textView.frame.width - w) > 0.5 {
      textView.frame = NSRect(x: 0, y: 0, width: w, height: max(h, textView.frame.height))
    }
    if let container = textView.textContainer, abs(container.containerSize.width - w) > 0.5 {
      container.containerSize = NSSize(width: w, height: .greatestFiniteMagnitude)
    }
    if contentView.bounds.origin.x != 0 {
      contentView.scroll(to: NSPoint(x: 0, y: contentView.bounds.origin.y))
    }
  }
}

struct MessageInput: NSViewRepresentable {
  @Binding var text: String
  let store: Workspace
  var welcome = false
  var maxRows = 8
  static var font: NSFont { .preferredFont(forTextStyle: .body) }
  let submit: () -> Void
  static var paragraph: NSParagraphStyle {
    let p = NSMutableParagraphStyle()
    p.alignment = .left
    p.baseWritingDirection = .leftToRight
    p.minimumLineHeight = WorkChatMetrics.line
    p.maximumLineHeight = WorkChatMetrics.line
    return p
  }
  func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize?
  {
    guard let width = proposal.width, width.isFinite, width > 32 else { return nil }
    return CGSize(
      width: width, height: Self.height(text, at: width, welcome: welcome, maxRows: maxRows))
  }
  static func height(_ draft: String, at width: CGFloat, welcome: Bool, maxRows: Int = 8) -> CGFloat
  {
    let line = WorkChatMetrics.line
    let lower = welcome ? line : line * 2
    let upper = CGFloat(welcome ? min(6, maxRows) : maxRows) * line
    guard !draft.isEmpty else { return lower }
    let input = String(draft.prefix(6000)) + (draft.hasSuffix("\n") ? " " : "")
    // Count TextKit line fragments, not rounded font bounds. A CJK fallback
    // may add fractional leading that would incorrectly grow the editor.
    let storage = NSTextStorage(
      string: input,
      attributes: [
        .font: Self.font, .paragraphStyle: paragraph,
      ])
    let layout = NSLayoutManager()
    let container = NSTextContainer(size: NSSize(width: max(12, width), height: upper + line))
    container.lineFragmentPadding = 0
    storage.addLayoutManager(layout)
    layout.addTextContainer(container)
    let glyphs = layout.glyphRange(for: container)
    var rows = 0
    layout.enumerateLineFragments(forGlyphRange: glyphs) { _, _, _, _, _ in rows += 1 }
    return min(upper, max(lower, CGFloat(rows) * line))
  }
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = DraftScrollView(frame: NSRect(x: 0, y: 0, width: 320, height: WorkChatMetrics.line))
    scroll.userInterfaceLayoutDirection = .leftToRight
    let field = DraftEditor(frame: NSRect(x: 0, y: 0, width: 320, height: WorkChatMetrics.line))
    field.isVerticallyResizable = true
    field.isHorizontallyResizable = false
    field.autoresizingMask = [.width]
    field.minSize = NSSize(width: 1, height: WorkChatMetrics.line)
    field.maxSize = NSSize(
      width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    field.textContainerInset = .zero
    field.textContainer?.lineFragmentPadding = 0
    field.textContainer?.widthTracksTextView = true
    field.textContainer?.containerSize = NSSize(
      width: 320, height: CGFloat.greatestFiniteMagnitude)
    field.owner = store
    scroll.documentView = field
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    field.delegate = context.coordinator
    store.messageEditor = field
    field.drawsBackground = false
    scroll.drawsBackground = false
    field.alignment = .left
    field.baseWritingDirection = .leftToRight
    field.font = Self.font
    field.textColor = .textColor
    field.insertionPointColor = .textColor
    field.defaultParagraphStyle = Self.paragraph
    field.typingAttributes = [
      .font: Self.font, .foregroundColor: NSColor.textColor, .paragraphStyle: Self.paragraph,
    ]
    field.isRichText = false
    field.allowsUndo = true
    field.isAutomaticQuoteSubstitutionEnabled = false
    field.isAutomaticDashSubstitutionEnabled = false
    field.string = text
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.owner = self
    let field = scroll.documentView as! NSTextView
    guard !field.hasMarkedText() else { return }
    let color = context.environment.isEnabled ? NSColor.textColor : .disabledControlTextColor
    if field.textColor != color {
      field.textColor = color
      field.insertionPointColor = color
    }
    if field.alignment != .left { field.alignment = .left }
    if field.baseWritingDirection != .leftToRight { field.baseWritingDirection = .leftToRight }
    field.typingAttributes[.paragraphStyle] = Self.paragraph
    field.typingAttributes[.font] = Self.font
    field.typingAttributes[.foregroundColor] = color
    if scroll.contentSize.width > 1 && abs(field.frame.width - scroll.contentSize.width) > 0.5 {
      scroll.needsLayout = true
    }
    field.setAccessibilityLabel("对话输入")
    field.setAccessibilityHelp(
      UserDefaults.standard.bool(forKey: "work.sendWithCommand")
        ? "⌘↩ 发送，↩ 换行" : "↩ 发送，⇧↩ 换行")
    if field.isEditable != context.environment.isEnabled {
      field.isEditable = context.environment.isEnabled
      if !field.isEditable {
        context.coordinator.close()
        if field.window?.firstResponder === field { field.window?.makeFirstResponder(nil) }
      }
    }
    if field.string != text {
      if text.isEmpty { scroll.contentView.scroll(to: .zero) }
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
    var materials = [String: TextReference]()
    var terminal: TerminalContext?
    private let terminalTitle = "@ 终端输出 · 最近 120 行"
    var range = NSRange()
    var index = 0
    weak var field: NSTextView?
    func close() {
      if let panel { panel.parent?.removeChildWindow(panel) }
      panel?.orderOut(nil)
      panel = nil
      suggestions = []
      terminal = nil
      index = 0
    }
    func textViewDidChangeSelection(_ note: Notification) {
      guard panel != nil, let editor = note.object as? NSTextView else { return }
      let selection = editor.selectedRange()
      if selection.length != 0 || selection.location != NSMaxRange(range) { close() }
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
      var values = WorkCommand.suggestions(owner.store.chat)
      materials.removeAll()
      if token.first == "@" {
        values = owner.store.availableMaterials.enumerated().map { i, card in
          let title = "@" + String(i + 1) + " " + card.label
          materials[title] = card
          return title
        }
        if let row = owner.store.chat, let target = owner.store.terminalContext(for: row) {
          terminal = target
          values.insert(terminalTitle, at: 0)
        }
        if values.isEmpty { values = ["@ 暂无可选材料"] }
      }
      suggestions = Array(
        values.filter {
          $0.localizedCaseInsensitiveContains(String(token.dropFirst())) || token.count == 1
        }.prefix(7))
      guard !suggestions.isEmpty else { return }
      range = NSRange(location: cursor - token.utf16.count, length: token.utf16.count)
      let p = NSPanel(
        contentRect: .zero, styleMask: [.nonactivatingPanel, .borderless],
        backing: .buffered, defer: false)
      p.isOpaque = false
      p.backgroundColor = .clear
      p.hasShadow = true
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
        rootView: CompletionMenuView(
          suggestions: suggestions,
          current: current,
          choose: choose
        )
      )
      panel?.contentView = v
      panel?.setContentSize(v.fittingSize)
      panel?.invalidateShadow()
    }
    func pick(_ n: Int) {
      guard suggestions.indices.contains(n), let field, field.isEditable, !field.hasMarkedText()
      else { return }
      let value = suggestions[n]
      let r = range
      let material = materials[value]
      let capture = terminal
      close()
      if value == terminalTitle, let capture, capture.owner == owner.store.selected {
        field.insertText("", replacementRange: r)
        owner.store.quoteTerminal(capture)
        return
      }
      if value.hasPrefix("@") {
        guard let material else { return }
        field.insertText("", replacementRange: r)
        owner.store.reference(material)
        return
      }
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
      if selector == #selector(NSResponder.insertNewline(_:)),
        NSApp.currentEvent?.modifierFlags.contains(.shift) == true
      {
        close()
        return false
      }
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
      if selector == #selector(NSResponder.cancelOperation(_:)),
        textView.string.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        owner.store.chat?.context.references.isEmpty == true,
        owner.store.media[owner.store.selected]?.isEmpty != false,
        owner.store.chat?.current?.active == true
      {
        owner.store.decide("cancel")
        return true
      }
      if selector == #selector(NSResponder.insertNewline(_:))
        || (selector == #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:))
          && NSApp.currentEvent?.modifierFlags.contains(.option) == true)
      {
        let flags = NSApp.currentEvent?.modifierFlags ?? []
        if flags.contains(.shift)
          || (UserDefaults.standard.bool(forKey: "work.sendWithCommand")
            && flags.intersection([.command, .control]).isEmpty)
        {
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

private struct CompletionMenuView: View {
  let suggestions: [String]
  let current: Int
  let choose: (Int) -> Void
  @State private var hovered: Int?

  private func iconFor(_ value: String) -> String {
    if value.hasPrefix("@") {
      if value.contains("远程路径") { return "folder" }
      if value.contains("命令输出") || value.contains("终端输出") { return "terminal" }
      if value.contains("附件") { return "paperclip" }
      if value.contains("计划") { return "list.bullet" }
      return "text.quote"
    }
    return "command"
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      ForEach(Array(suggestions.enumerated()), id: \.offset) { i, s in
        let selected = i == current
        let isHovered = hovered == i
        let isEmptyNotice = s == "@ 暂无可选材料"
        Button {
          choose(i)
        } label: {
          HStack(spacing: 8) {
            Image(systemName: iconFor(s))
              .font(.system(size: 11, weight: .semibold))
              .foregroundStyle(selected && !isEmptyNotice ? Color.accentColor : .secondary)
              .frame(width: 16)
            Text(s)
              .font(.callout)
              .foregroundStyle(isEmptyNotice ? .secondary : .primary)
              .frame(maxWidth: .infinity, alignment: .leading)
              .lineLimit(1)
              .truncationMode(.middle)
          }
          .padding(.horizontal, 10)
          .padding(.vertical, 6)
          .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
              .fill(
                isEmptyNotice
                  ? Color.clear
                  : selected
                    ? Color.primary.opacity(0.09)
                    : isHovered ? Color.primary.opacity(0.05) : Color.clear)
          )
          .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(isEmptyNotice)
        .onHover { inside in hovered = inside ? i : (hovered == i ? nil : hovered) }
        .help(s)
      }
    }
    .padding(5)
    .frame(width: 344, alignment: .leading)
    .fixedSize(horizontal: false, vertical: true)
    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    .overlay(
      RoundedRectangle(cornerRadius: 10, style: .continuous)
        .stroke(Color.primary.opacity(0.12), lineWidth: 1)
    )
  }
}
