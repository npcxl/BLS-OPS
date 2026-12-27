import SwiftUI

extension RemoteFile {
  // Keep double-click in sync with dev's isEditableKind. Unknown file types
  // can still be opened explicitly. The SFTP reader validates the actual bytes.
  private static let textSuffixes: Set<String> = [
    "sql", "html", "htm", "xml", "vue", "js", "mjs", "cjs", "jsx", "ts", "tsx", "json", "java",
    "css", "scss", "less", "py", "sh", "bash", "yml", "yaml", "toml", "ini", "conf", "cfg", "env",
    "properties", "go", "rs", "c", "h", "cpp", "hpp", "cs", "php", "rb", "lock", "pub", "pem",
    "key", "crt", "cer", "pfx", "p12", "service", "socket", "timer", "md", "markdown", "txt",
    "log", "csv", "ssh",
  ]
  private static let textNames: Set<String> = [
    ".ssh", ".env", ".gitignore", ".gitattributes", ".dockerignore", ".bashrc", ".zshrc",
    ".profile",
    "makefile", "ssh_config", "sshd_config", "authorized_keys", "known_hosts", "go.mod", "go.sum",
    "build.gradle", "build.gradle.kts", "dockerfile",
  ]
  var opensInEditor: Bool {
    guard kind == "file", size <= RemoteEditor.limit else { return false }
    let lower = name.lowercased()
    return Self.textNames.contains(lower)
      || Self.textSuffixes.contains((lower as NSString).pathExtension)
      || lower.hasPrefix("dockerfile.") || lower.hasPrefix(".env.")
      || lower.wholeMatch(of: /id_(rsa|dsa|ecdsa|ed25519)(_[a-z0-9]+)?/) != nil
  }
}

@MainActor @Observable final class RemoteEditor: Identifiable {
  enum SaveMode { case normal, overwrite, copy }
  nonisolated static let limit = 2 * 1024 * 1024
  let id = UUID()
  let owner, session, serverID, serverName: String
  let preview: RemoteFilePreviewData?
  private(set) var path: String
  var editing: Bool
  var text = ""
  private(set) var baseline = ""
  private(set) var version: JSON = .null
  private(set) var conflict: JSON?
  private(set) var saving = false
  private(set) var loading = false
  private(set) var notice = ""
  private(set) var saved = false
  private(set) var history: [JSON]?
  var failure: String?
  var loaded: Bool { version != .null }
  // Swift String equality normalizes Unicode. Files must compare byte for byte.
  var dirty: Bool { loaded && !text.utf8.elementsEqual(baseline.utf8) }
  var busy: Bool { saving || loading }
  var name: String { (path as NSString).lastPathComponent }

  init(store: Workspace, session: String, path: String, preview: RemoteFilePreviewData? = nil) {
    owner = store.selected
    serverID = store.server?.id ?? ""
    serverName = store.server?.name ?? ""
    self.session = session
    self.path = path
    self.preview = preview
    editing = preview == nil
  }

  func connected(_ store: Workspace) -> Bool {
    !serverID.isEmpty && !owner.isEmpty && !session.isEmpty && store.selected == owner
      && store.server?.id == serverID && store.session == session
  }
  func writable(_ store: Workspace) -> Bool {
    connected(store) && store.permission != "readonly" && !store.locked
  }
  func canSave(_ store: Workspace) -> Bool {
    writable(store) && loaded && !busy && text.utf8.count <= Self.limit && !text.utf8.contains(0)
  }

  func load(_ store: Workspace) async {
    guard connected(store), !busy else { return }
    loading = true
    failure = nil
    defer { loading = false }
    do {
      // Never seed the editor from a preview. It may be truncated, lossy or stale.
      let file = try await store.runtime.call(
        "sftp_read_file", ["sessionId": .string(session), "path": .string(path)])
      guard connected(store), !Task.isCancelled else { return }
      guard !file["binary"].flag, case .string(let content) = file["content"] else {
        throw WorkError("只能编辑 UTF-8 文本文件，无法编辑二进制文件。")
      }
      guard file["path"].text.hasPrefix("/"), !file["version"]["sha256"].text.isEmpty else {
        throw WorkError("无法确认远程文件的路径或版本，请重新读取。")
      }
      saved = false
      notice = loaded ? "已重新加载服务器版本" : ""
      path = file["path"].text
      text = content
      baseline = content
      version = file["version"]
      conflict = nil
      history = nil
    } catch { failure = error.localizedDescription }
  }

  func save(_ store: Workspace, mode: SaveMode = .normal) async {
    guard canSave(store) else { return }
    let target: String
    let expected: JSON
    switch mode {
    case .normal:
      guard conflict == nil else { return }
      target = path
      expected = version
    case .overwrite:
      guard let conflict, !conflict["sha256"].text.isEmpty else { return }
      target = path
      expected = conflict
    case .copy:
      guard conflict != nil else { return }
      let stamp = Date.now.ISO8601Format().filter(\.isNumber)
      target = path + ".bls-conflict-" + stamp + "-" + UUID().uuidString.prefix(8)
      expected = .null
    }
    saving = true
    failure = nil
    notice = ""
    saved = false
    defer { saving = false }
    // Typing is allowed during I/O. A reply acknowledges only this revision.
    let submitted = text
    do {
      let reply = try await store.runtime.call(
        "sftp_save_editor_file",
        [
          "sessionId": .string(session), "path": .string(target), "content": .string(submitted),
          "expected": expected, "workspaceId": .string(owner),
          "serverId": .string(serverID), "server": .string(serverName),
        ])
      if reply["status"] == "conflict" {
        if mode == .copy { throw WorkError("副本路径已被占用，请重试。") }
        conflict = reply["current"]
        return
      }
      guard reply["status"] == "saved", !reply["version"]["sha256"].text.isEmpty else {
        throw WorkError("未能确认保存结果。请核对远程文件。")
      }
      if mode == .copy {
        notice = "已另存到 \(target)，原文件未修改。"
      } else {
        baseline = submitted
        version = reply["version"]
        saved = true
      }
      conflict = nil
      history = nil
      if connected(store) { store.remoteFileRevision += 1 }
    } catch { failure = error.localizedDescription }
  }

  func listHistory(_ store: Workspace) async {
    history = nil
    failure = nil
    do {
      history = try await store.runtime.call("editor_history_list", ["path": .string(path)]).list
    } catch {
      failure = error.localizedDescription
      history = []
    }
  }

  func restore(_ item: JSON, store: Workspace) async {
    guard !busy, writable(store), loaded else { return }
    loading = true
    failure = nil
    defer { loading = false }
    do {
      let content = try await store.runtime.call(
        "editor_history_read", ["path": .string(path), "id": item["id"]])
      guard writable(store), case .string(let draft) = content else { return }
      text = draft
      saved = false
      notice = "已载入历史版本，保存后才会写入服务器。"
    } catch { failure = error.localizedDescription }
  }
}

struct RemoteEditorSheet: View {
  let store: Workspace
  @Bindable var editor: RemoteEditor
  @Environment(\.dismiss) private var dismiss
  @State private var showHistory = false
  @State private var discard = false
  @State private var find = 0
  @State private var restoreItem: JSON?

  var body: some View {
    Group {
      if !editor.editing, let preview = editor.preview {
        RemoteFilePreviewSheet(store: store, data: preview, editor: editor)
      } else {
        editingView
      }
    }
    .onDisappear {
      if let preview = editor.preview {
        try? FileManager.default.removeItem(at: preview.tempURL.deletingLastPathComponent())
      }
    }
    .interactiveDismissDisabled(editor.dirty || editor.busy)
    .alert("放弃未保存的修改？", isPresented: $discard) {
      Button("继续编辑", role: .cancel) {}
      Button("放弃修改", role: .destructive) { dismiss() }
    } message: {
      Text("关闭后，对「\(editor.name)」的修改将丢失。")
    }
    .alert(
      "用历史版本替换当前草稿？",
      isPresented: Binding(
        get: { restoreItem != nil }, set: { if !$0 { restoreItem = nil } }
      ), presenting: restoreItem
    ) { item in
      Button("取消", role: .cancel) {}
      Button("载入历史版本") { Task { await editor.restore(item, store: store) } }
    } message: { _ in
      Text("替换后仍需手动保存到服务器。")
    }
  }

  private var editingView: some View {
    VStack(spacing: 0) {
      HStack(spacing: 10) {
        Image(systemName: "doc.text").font(.title2).foregroundStyle(.secondary)
        VStack(alignment: .leading, spacing: 2) {
          HStack(spacing: 6) {
            Text(editor.name).font(.headline)
            if editor.dirty { Text("未保存").foregroundStyle(.secondary) }
          }
          Text("\(editor.serverName) · \(editor.path)")
            .font(.callout.monospaced()).foregroundStyle(.secondary)
        }.lineLimit(1).truncationMode(.middle).help(editor.path)
        Spacer(minLength: 0)
        Button("查找", systemImage: "magnifyingglass") { find += 1 }
          .labelStyle(.iconOnly).keyboardShortcut("f").help("查找  ⌘F").disabled(!editor.loaded)
        Button("历史版本", systemImage: "clock.arrow.circlepath") { showHistory = true }
          .disabled(!editor.loaded || editor.busy || !editor.writable(store))
          .popover(isPresented: $showHistory) { history }
        Button("保存到服务器") { Task { await editor.save(store) } }
          .buttonStyle(.borderedProminent).keyboardShortcut("s")
          .help("保存到服务器  ⌘S")
          .disabled(!editor.canSave(store) || editor.conflict != nil)
        Button("关闭", systemImage: "xmark") {
          if editor.dirty { discard = true } else { dismiss() }
        }.labelStyle(.iconOnly).keyboardShortcut(.cancelAction).disabled(editor.saving)
      }.padding(14)
      Divider()
      if !editor.connected(store) {
        banner("原连接已断开或切换，请先保存本地副本，重新连接后再打开文件。")
      } else if !editor.writable(store) {
        banner("当前为只读模式，无法编辑或保存远程文件。")
      }
      if let failure = editor.failure, editor.loaded { banner(failure) }
      if let conflict = editor.conflict { conflictView(conflict) }
      if editor.loaded {
        RemoteSourceText(
          value: $editor.text, editable: editor.writable(store) && !editor.loading, find: find
        )
        .clipped()
      } else if let failure = editor.failure {
        ContentUnavailableView {
          Label("无法打开文件", systemImage: "doc.badge.ellipsis")
        } description: {
          Text(failure)
        } actions: {
          Button("重试") { Task { await editor.load(store) } }.disabled(!editor.connected(store))
          if editor.preview != nil { Button("返回预览") { editor.editing = false } }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        Spacer()
        if editor.connected(store) { ProgressView("正在读取远程文件…") }
        Spacer()
      }
      Divider()
      HStack(spacing: 8) {
        if editor.busy {
          ProgressView().controlSize(.small)
          Text(editor.saving ? "正在保存…" : "正在读取…")
        } else if editor.text.utf8.count > RemoteEditor.limit {
          Text("文本超过 2 MiB，无法保存到服务器。").foregroundStyle(.orange)
        } else if editor.text.utf8.contains(0) {
          Text("文本包含空字节，无法保存到服务器。").foregroundStyle(.orange)
        } else if editor.saved && !editor.dirty {
          Label("已保存到服务器", systemImage: "checkmark.circle")
        } else {
          Text(editor.notice).lineLimit(2).truncationMode(.middle).textSelection(.enabled)
        }
        Spacer()
        if editor.loaded {
          Text(
            "UTF-8 · \(ByteCountFormatter.string(fromByteCount: Int64(editor.text.utf8.count), countStyle: .file))"
          )
          Button("保存本地…") { saveLocal() }
        }
      }.foregroundStyle(.secondary).padding(.horizontal, 14).frame(height: 44)
    }
    .background(Color(nsColor: .textBackgroundColor))
    .frame(width: 800, height: 520)
    .task { if !editor.loaded { await editor.load(store) } }
  }

  private func banner(_ message: String) -> some View {
    Label(message, systemImage: "exclamationmark.triangle")
      .foregroundStyle(.orange).textSelection(.enabled)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 14).padding(.vertical, 8)
  }

  private func conflictView(_ version: JSON) -> some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 3) {
        Text("服务器上的文件已变化，未写入。").font(.headline)
        if version == .null {
          Text("原文件已删除或无法读取。")
        } else {
          let time = Double(version["modified_at"].text).map {
            Date(timeIntervalSince1970: $0).formatted()
          }
          Text([version["size"].text + " 字节", time].compactMap { $0 }.joined(separator: " · "))
            .foregroundStyle(.secondary)
        }
      }
      Spacer()
      Button("重新加载") { Task { await editor.load(store) } }.help("放弃草稿，重新读取服务器版本")
      Button("另存为副本") { Task { await editor.save(store, mode: .copy) } }
        .disabled(!editor.canSave(store))
      Button("覆盖远程文件", role: .destructive) { Task { await editor.save(store, mode: .overwrite) } }
        .disabled(!editor.canSave(store) || version["sha256"].text.isEmpty)
    }.padding(14).background(Color.orange.opacity(0.09))
      .disabled(editor.busy || !editor.connected(store))
  }

  private var history: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("历史版本").font(.headline)
      Text("本机按路径保留最近 5 份保存前的内容，可能包含其他服务器的同名文件。")
        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
      if let entries = editor.history {
        if let failure = editor.failure {
          Text(failure)
          Button("重试") { Task { await editor.listHistory(store) } }
        } else if entries.isEmpty {
          Text("首次覆盖保存后会在这里显示历史版本。")
        }
        ForEach(entries.indices, id: \.self) { index in
          let item = entries[index]
          Divider()
          HStack {
            if let ms = Double(item["saved_at"].text) {
              Text(
                Date(timeIntervalSince1970: ms / 1000).formatted(date: .numeric, time: .standard))
            }
            Spacer()
            Text("\(item["size"].text) 字节").foregroundStyle(.secondary)
            Button("载入") {
              showHistory = false
              if editor.dirty {
                restoreItem = item
              } else {
                Task { await editor.restore(item, store: store) }
              }
            }
          }
        }
      } else {
        ProgressView().controlSize(.small)
      }
    }.padding(16).frame(width: 370).task { await editor.listHistory(store) }
  }

  private func saveLocal() {
    let panel = NSSavePanel()
    panel.nameFieldStringValue = editor.name
    guard panel.runModal() == .OK, let url = panel.url else { return }
    do { try editor.text.write(to: url, atomically: true, encoding: .utf8) } catch {
      editor.failure = error.localizedDescription
    }
  }
}

// Keep text storage plain. Syntax colors are layout attributes only, so undo,
// selection, pasting and saving operate on the original string.
struct RemoteSourceText: NSViewRepresentable {
  @Binding var value: String
  let editable: Bool
  let find: Int
  func makeCoordinator() -> Coordinator { Coordinator(value: $value) }

  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSTextView.scrollableTextView()
    guard let text = scroll.documentView as? NSTextView else { return scroll }
    text.isRichText = false
    text.importsGraphics = false
    text.allowsUndo = true
    text.isAutomaticQuoteSubstitutionEnabled = false
    text.isAutomaticLinkDetectionEnabled = false
    text.isAutomaticTextReplacementEnabled = false
    text.isAutomaticDashSubstitutionEnabled = false
    text.isAutomaticSpellingCorrectionEnabled = false
    text.isContinuousSpellCheckingEnabled = false
    text.isGrammarCheckingEnabled = false
    text.isAutomaticDataDetectionEnabled = false
    text.isAutomaticTextCompletionEnabled = false
    text.smartInsertDeleteEnabled = false
    text.usesFindBar = true
    text.isIncrementalSearchingEnabled = true
    text.textContainerInset = .init(width: 8, height: 12)
    text.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
    text.textColor = .textColor
    text.isEditable = editable
    text.string = value
    text.delegate = context.coordinator
    text.setAccessibilityLabel("远程文件内容")
    let gutter = SourceGutter(scrollView: scroll, orientation: .verticalRuler)
    gutter.clientView = text
    gutter.ruleThickness = 54
    scroll.verticalRulerView = gutter
    scroll.hasVerticalRuler = true
    scroll.hasHorizontalRuler = false
    scroll.rulersVisible = true
    context.coordinator.text = text
    scroll.contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      context.coordinator, selector: #selector(Coordinator.colorVisibleLines),
      name: NSView.boundsDidChangeNotification, object: scroll.contentView)
    DispatchQueue.main.async { [weak text, weak coordinator = context.coordinator] in
      text?.window?.makeFirstResponder(text)
      coordinator?.colorVisibleLines()
    }
    return scroll
  }

  static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
    NotificationCenter.default.removeObserver(coordinator)
    coordinator.text?.delegate = nil
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    guard let text = context.coordinator.text else { return }
    if text.isEditable != editable { text.isEditable = editable }
    if !text.hasMarkedText(), !text.string.utf8.elementsEqual(value.utf8) {
      text.string = value
      text.undoManager?.removeAllActions(withTarget: text)
      text.setSelectedRange(NSRange(location: 0, length: 0))
      text.scrollRangeToVisible(text.selectedRange())
      context.coordinator.colorVisibleLines()
    }
    if find != context.coordinator.find {
      context.coordinator.find = find
      let sender = NSMenuItem()
      sender.tag = Int(NSFindPanelAction.showFindPanel.rawValue)
      text.performFindPanelAction(sender)
    }
  }

  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    let value: Binding<String>
    var find = 0
    weak var text: NSTextView?
    init(value: Binding<String>) { self.value = value }

    func textDidChange(_ notification: Notification) {
      guard let text else { return }
      value.wrappedValue = text.string
      colorVisibleLines()
    }

    private static let tokens = try? NSRegularExpression(
      pattern:
        #"(?m)(^[ \t]*[#;].*|(?<!:)//.*|-- .*)|("[^"\r\n]*"|'[^'\r\n]*')|(^[ \t]*\[[^\]\r\n]+\]|^[ \t]*[A-Za-z_][\w.-]*|\b(?:true|false|null|on|off|yes|no)\b(?!-))|(\b\d+\b)"#
    )
    @objc func colorVisibleLines() {
      guard let text, !text.hasMarkedText(), let layout = text.layoutManager,
        let container = text.textContainer
      else { return }
      text.enclosingScrollView?.verticalRulerView?.needsDisplay = true
      let rect = text.visibleRect.insetBy(dx: 0, dy: -40)
      let glyphs = layout.glyphRange(forBoundingRect: rect, in: container)
      let range = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
      let source = text.string as NSString
      guard range.length > 0, NSMaxRange(range) <= source.length else { return }
      let lines = source.lineRange(for: range)
      layout.removeTemporaryAttribute(.foregroundColor, forCharacterRange: lines)
      guard lines.length < 64 * 1024 else { return }
      let colors: [NSColor] = [.secondaryLabelColor, .systemRed, .systemBlue, .systemPurple]
      for match in Self.tokens?.matches(in: text.string, range: lines) ?? [] {
        for (index, color) in colors.enumerated()
        where match.range(at: index + 1).location != NSNotFound {
          layout.addTemporaryAttribute(
            .foregroundColor, value: color, forCharacterRange: match.range)
        }
      }
    }
  }
}

private final class SourceGutter: NSRulerView {
  override func drawHashMarksAndLabels(in rect: NSRect) {
    guard let text = clientView as? NSTextView, let layout = text.layoutManager,
      let container = text.textContainer
    else { return }
    let source = text.string as NSString
    let glyphs = layout.glyphRange(
      forBoundingRect: text.visibleRect.insetBy(dx: 0, dy: -30), in: container)
    let first = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil).location
    var position = source.lineRange(for: NSRange(location: first, length: 0)).location
    var line = 1
    source.enumerateSubstrings(
      in: NSRange(location: 0, length: position),
      options: [.byLines, .substringNotRequired]
    ) { _, _, _, _ in line += 1 }
    let attributes: [NSAttributedString.Key: Any] = [
      .font: NSFont.monospacedDigitSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular),
      .foregroundColor: NSColor.secondaryLabelColor,
    ]
    while position <= source.length {
      let fragment: NSRect
      if position == source.length {
        fragment = layout.extraLineFragmentRect
        if fragment.isEmpty { break }
      } else {
        let glyph = layout.glyphIndexForCharacter(at: position)
        guard glyph < NSMaxRange(glyphs) else { break }
        fragment = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
      }
      let y = convert(NSPoint(x: 0, y: fragment.midY + text.textContainerOrigin.y), from: text).y
      let label = String(line) as NSString
      let size = label.size(withAttributes: attributes)
      label.draw(
        at: NSPoint(x: bounds.width - size.width - 6, y: y - size.height / 2),
        withAttributes: attributes)
      guard position < source.length else { break }
      position = NSMaxRange(source.lineRange(for: NSRange(location: position, length: 0)))
      line += 1
    }
  }
}
