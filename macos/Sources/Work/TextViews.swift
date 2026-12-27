import SwiftUI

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
      context.coordinator.windowEnd = pos.windowEnd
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
    if turns.last?.active == true, context.coordinator.turns.last?.id != turns.last?.id,
      !context.coordinator.turns.isEmpty
    {
      context.coordinator.windowEnd = nil
    }
    context.coordinator.turns = turns
    context.coordinator.render(target: focus)
    if let focus, context.coordinator.positions[focus] != nil {
      scroll.jump(focus)
      DispatchQueue.main.async { if store.turnFocus == focus { store.turnFocus = nil } }
    }
  }
  static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
    guard let view = scroll as? TranscriptScrollView else { return }
    view.stopMotion()
    view.timeline.reset()
    view.remember()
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
        if key.hasPrefix("work:step-result-"), expanded.contains(key), let range = positions[key] {
          textView.scrollRangeToVisible(range)
        }
      } else if key.hasPrefix("work:file-") {
        let raw = String(key.dropFirst("work:file-".count))
        let path = raw.components(separatedBy: "#L").first?.components(separatedBy: ":").first ?? raw
        if let store, let session = store.session, path.hasPrefix("/") {
          store.remoteFolder = (store.selected, session, (path as NSString).deletingLastPathComponent)
          store.inspect(.files)
        } else {
          copyText(path)
          store?.showFeedback("已复制路径")
        }
      } else if let url = URL(string: key), ["http", "https"].contains(url.scheme?.lowercased()) {
        guard let store, url.host != nil, url.user == nil, url.password == nil else { return true }
        store.openBrowser(url)
      }
      return true
    }
    var columnWidth: CGFloat = 0
    var margin: CGFloat = 0
    var size: CGFloat = 14
    var showInternal = false
    var decision: JSON?
    var windowSize = 32
    var windowEnd: Int?
    var dark = false
    var knownPlans = Set<String>()
    private let symbols = TranscriptSymbols()
    func render(force: Bool = false, target: String? = nil, reflow: Bool = false) {
      guard let view, let storage = view.textStorage else { return }
      if let target,
        let i = turns.firstIndex(where: {
          $0.id == target || target.hasPrefix("work:step-" + $0.id + "-")
        })
      {
        mount(i)
      }
      if let target, target.hasPrefix("work:step-"), expanded.insert(target).inserted {
        previous = ""
      }
      let visibleTurns = mountedTurns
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
      let inset = TranscriptMetrics.inset(available)
      let contentIndent = inset + TranscriptMetrics.leadingWidth
      func glyph(
        _ icon: String, _ label: String, _ key: Any?, role: TranscriptSymbols.Role = .leading,
        font: NSFont? = nil, tint: NSColor = .secondaryLabelColor
      ) {
        symbols.append(icon, label: label, role: role, font: font ?? small, color: tint,
                       link: key, dark: dark, to: doc)
      }
      func arrow(_ key: String, open: Bool, font: NSFont? = nil) {
        symbols.chevron(key, open: open, font: font ?? small, dark: dark, to: doc)
      }
      func iconLink(_ icon: String, _ label: String, _ action: @escaping () -> Void) {
        let key = "work:action-" + String(actions.count)
        actions[key] = action
        glyph(icon, label, key, role: .action, font: TranscriptMetrics.actionFont)
      }
      func disclosure(
        _ key: String, title: String, meta: String, elapsed: String, icon: String?, hint: String,
        indent: CGFloat = 0, alert: Bool = false, open: Bool = false, first: Bool = false,
        lastSection: Bool = false, cardID: String? = nil
      ) {
        let start = doc.length
        let compact = indent > 0
        let paddedIndent = compact ? indent + inset : inset
        let style = NSMutableParagraphStyle()
        style.firstLineHeadIndent = paddedIndent
        style.headIndent = paddedIndent + (icon == nil ? 0 : TranscriptMetrics.leadingWidth)
        style.tailIndent = -12
        style.minimumLineHeight = 23
        style.paragraphSpacingBefore = compact ? 2 : (first ? 8 : 10)
        style.paragraphSpacing = compact ? (lastSection ? 14 : 6) : (open ? 8 : 18)
        style.lineBreakMode = .byTruncatingTail
        var attr: [NSAttributedString.Key: Any] = [.link: key, .toolTip: hint]
        if let cardID { attr[.workCardGroup] = cardID }
        let font = compact || !open ? small : NSFont.systemFont(ofSize: size * 0.94, weight: .medium)
        if let icon { glyph(icon, "操作", key, font: font) }
        let metaFont = small
        let secondary = WorkChatColor.muted
        // Reserve the trailing controls before truncating the label. TextKit
        // otherwise ellipsizes the disclosure itself on narrow columns.
        let suffix = elapsed.isEmpty ? "" : "   " + elapsed
        let usable = available - style.headIndent + style.tailIndent
        let maxLabel = usable - TranscriptMetrics.arrowWidth
          - (suffix as NSString).size(withAttributes: [.font: metaFont]).width - 2
        let label = (title as NSString).size(withAttributes: [.font: font]).width
        let limit = max(0, min(maxLabel, usable * 0.78))
        let text = title.shortened(to: limit, font: font)
        add(text, font, open ? WorkChatColor.body : secondary, extra: attr)
        let room = maxLabel - label - ("   " as NSString).size(withAttributes: [.font: metaFont]).width
        if !meta.isEmpty && room > 16 {
          add("   ", small, secondary, extra: attr)
          var pillAttr = attr
          let pillTone =
            meta.contains("失败") || meta.contains("拒绝")
            ? "bad"
            : meta.contains("待确认") || meta.contains("待核实") || meta.contains("部分")
              ? "warn"
              : ["已完成", "已通过"].contains(where: { meta.contains($0) }) ? "good" : "neutral"
          pillAttr[.workStatusPill] = pillTone
          let pillColor: NSColor =
            pillTone == "bad" ? .systemRed : pillTone == "warn" ? .systemOrange : pillTone == "good" ? .systemGreen : secondary
          add(meta.shortened(to: room, font: metaFont), metaFont, pillColor, extra: pillAttr)
        }
        if !elapsed.isEmpty {
          add("   ", small, secondary, extra: attr)
          var timeAttr = attr
          timeAttr[.workStatusPill] = "neutral"
          add(elapsed, metaFont, secondary, extra: timeAttr)
        }
        arrow(key, open: open, font: font)
        add("\n", small, extra: cardID.map { [.workCardGroup: $0] } ?? [:])
        doc.addAttribute(
          .paragraphStyle, value: style, range: NSRange(location: start, length: doc.length - start)
        )
      }
      let store = self.store
      if visibleTurns.startIndex > 0 {
        link("载入更早的对话 · 还有 \(visibleTurns.startIndex) 轮") { [weak self] in
          guard let self else { return }
          let anchor = self.mountedTurns.first?.id
          self.loadEarlier()
          if let anchor { (self.view?.enclosingScrollView as? TranscriptScrollView)?.jump(anchor) }
        }
        add("\n\n", normal)
      }
      for turn in visibleTurns {

        footers.append(NSRange(location: 0, length: 0))
        positions[turn.id] = NSRange(location: doc.length, length: 1)
        if turn.local == true && turn.prompt.isEmpty {
          prompts.append(NSRange(location: doc.length, length: 0))
        } else {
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
        }
        if !turn.planSteps.isEmpty {
          let key = "work:step-plan-" + turn.id
          if available > 528 && knownPlans.insert(key).inserted && turn.active
            && UserDefaults.standard.object(forKey: "collapsePlans") as? Bool == false
          {
            expanded.insert(key)
          }
          let planOpen = expanded.contains(key)
          let planStart = doc.length
          let planHead = NSMutableParagraphStyle()
          planHead.firstLineHeadIndent = inset
          planHead.headIndent = contentIndent
          planHead.tailIndent = -12
          planHead.minimumLineHeight = 23
          planHead.paragraphSpacingBefore = 8
          planHead.paragraphSpacing = planOpen ? 6 : 16
          let headStart = doc.length
          let planFont = NSFont.systemFont(ofSize: size * 0.94, weight: .medium)
          glyph("list.bullet.clipboard", "执行计划", key, font: planFont)
          add("执行计划   ", planFont, WorkChatColor.body, extra: [.link: key])
          add(turn.planProgress, NSFont.preferredFont(forTextStyle: .caption1), WorkChatColor.muted, extra: [.link: key, .workStatusPill: "neutral"])
          arrow(key, open: planOpen, font: planFont)
          if let planSummary = turn.plan?["summary"].text, !planSummary.isEmpty {
            add("   " + planSummary, small, .secondaryLabelColor, extra: [.link: key])
          }
          add("     ", small)
          link("查看详情") { store?.showHistory(turn, tab: .plan) }
          add("\n", small)
          doc.addAttribute(.paragraphStyle, value: planHead, range: NSRange(location: headStart, length: doc.length - headStart))
          if expanded.contains(key) {
            for (stepIdx, step) in turn.planSteps.enumerated() {
              let rowStart = doc.length
              let rowStyle = NSMutableParagraphStyle()
              rowStyle.firstLineHeadIndent = contentIndent
              rowStyle.headIndent = contentIndent
              rowStyle.tailIndent = -12
              rowStyle.minimumLineHeight = 21
              rowStyle.paragraphSpacing = stepIdx == turn.planSteps.count - 1 ? 16 : 4
              let state = Turn.stepLabel(step["state"].text)
              let label = state + "  ·  " + step["title"].text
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
              doc.addAttribute(.paragraphStyle, value: rowStyle, range: NSRange(location: rowStart, length: doc.length - rowStart))
            }
          }
          doc.addAttribute(.workCardGroup, value: key, range: NSRange(location: planStart, length: doc.length - planStart))
          if !planOpen {
            doc.addAttribute(.workCardStyle, value: "pill", range: NSRange(location: planStart, length: doc.length - planStart))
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
              glyph("doc.on.doc", "复制代码", key, role: .inline)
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
            let noteCardID = "work:card-note-\(turn.id)-\(index)-\(note.id)"
            let paragraph = NSMutableParagraphStyle()
            paragraph.minimumLineHeight = 22
            paragraph.firstLineHeadIndent = inset
            paragraph.headIndent = contentIndent
            paragraph.tailIndent = -12
            paragraph.paragraphSpacingBefore = 8
            paragraph.paragraphSpacing = 14
            let start = doc.length
            if note.kind == "url", let url = URL(string: note.detail),
              ["https", "http"].contains(url.scheme?.lowercased()), url.host != nil,
              url.user == nil, url.password == nil
            {
              glyph("link", "在右栏预览网页", url)
              add(note.title + "   ", small, .secondaryLabelColor)
              add(note.detail + "\n", small, .linkColor, extra: [.link: url, .toolTip: "在右栏预览网页"])
            } else if note.kind == "approve" {
              let key = "work:step-note-" + turn.id + "-" + note.id
              let title = note.approvalLabel(in: turn)
              let denied = title.contains("拒绝") || title.contains("失败")
              let canOpen = !note.detail.isEmpty
              let open = canOpen && expanded.contains(key)
              let font = NSFont.preferredFont(forTextStyle: .caption1)
              let tint = denied ? NSColor.systemRed : .systemGreen
              if open { paragraph.paragraphSpacing = 4 }
              glyph(denied ? "xmark.circle" : "checkmark.circle", "审批记录",
                    canOpen ? key : nil, font: font, tint: tint)
              var attrs: [NSAttributedString.Key: Any] = [.workStatusPill: denied ? "bad" : "good"]
              if canOpen {
                attrs[.link] = key
                attrs[.toolTip] = note.detail
              }
              add(title, font, tint, extra: attrs)
              if canOpen { arrow(key, open: open, font: font) }
              add("\n", small)
              if open {
                let dStart = doc.length
                let dStyle = NSMutableParagraphStyle()
                dStyle.firstLineHeadIndent = contentIndent
                dStyle.headIndent = contentIndent
                dStyle.tailIndent = -12
                dStyle.paragraphSpacing = 14
                add(note.detail + "\n", small, .secondaryLabelColor, extra: [.paragraphStyle: dStyle])
                doc.addAttribute(.paragraphStyle, value: dStyle, range: NSRange(location: dStart, length: doc.length - dStart))
              }
            } else {
              add(note.title + "  ·  " + note.detail + "\n", small, .secondaryLabelColor)
            }
            let noteRange = NSRange(location: start, length: doc.length - start)
            doc.addAttribute(.paragraphStyle, value: paragraph, range: NSRange(location: start, length: min(doc.length - start, (doc.string as NSString).paragraphRange(for: NSRange(location: start, length: 0)).length)))
            doc.addAttribute(.workCardGroup, value: noteCardID, range: noteRange)
            if note.kind != "approve"
              || !expanded.contains("work:step-note-" + turn.id + "-" + note.id)
              || note.detail.isEmpty
            {
              doc.addAttribute(.workCardStyle, value: "pill", range: noteRange)
            }
          }
        }
        var prose = ""
        let answer = turn.visibleReply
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
          let thinkStart = doc.length
          disclosure(
            thinkKey, title: label, meta: "", elapsed: "", icon: "sparkles",
            hint: "展开或收起思考过程", open: expanded.contains(thinkKey), first: true,
            cardID: thinkKey)
          if expanded.contains(thinkKey) {
            let thinkStyle = NSMutableParagraphStyle()
            thinkStyle.firstLineHeadIndent = contentIndent
            thinkStyle.headIndent = contentIndent
            thinkStyle.tailIndent = -12
            thinkStyle.minimumLineHeight = size * 1.55
            thinkStyle.paragraphSpacing = 16
            let tStart = doc.length
            add(reasoning + "\n", small, .secondaryLabelColor, extra: [.paragraphStyle: thinkStyle])
            doc.addAttribute(
              .workQuoteBar, value: true,
              range: NSRange(location: tStart, length: doc.length - tStart))
          }
          doc.addAttribute(
            .workCardGroup, value: thinkKey,
            range: NSRange(location: thinkStart, length: doc.length - thinkStart))
          if !expanded.contains(thinkKey) {
            doc.addAttribute(
              .workCardStyle, value: "pill",
              range: NSRange(location: thinkStart, length: doc.length - thinkStart))
          }
        }
        let deciding = turn.id == turns.last?.id && decision != nil
        let blocks = turn.blocks(
          showInternal: showInternal, decision: deciding, result: store?.dbReplies[turn.id] != nil)
        for (blockIndex, block) in blocks.enumerated() {
          switch block {
          case .text(let text):
            prose = text
            if blockIndex > 0, case .phase = blocks[blockIndex - 1] {
              markdown(text, afterPhase: true)
            } else {
              markdown(text)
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
            let phaseAlert = ["待确认", "待核实", "失败"].contains(group.status(turn))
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
            let phaseStart = doc.length
            disclosure(
              group.id, title: header.title, meta: header.meta, elapsed: group.elapsed(turn),
              icon: header.icon,
              hint: header.tip, alert: phaseAlert,
              open: open, first: blockIndex == 0, cardID: group.id)
            if !open {
              if let liveIdx = indices.last(where: { turn.steps[$0].liveState == "running" }) {
                let liveStep = turn.steps[liveIdx]
                let preview = liveStep.livePreviewLine
                if !preview.isEmpty {
                  let liveStyle = NSMutableParagraphStyle()
                  liveStyle.firstLineHeadIndent = contentIndent
                  liveStyle.headIndent = contentIndent + TranscriptMetrics.leadingWidth
                  liveStyle.tailIndent = -12
                  liveStyle.paragraphSpacing = 14
                  let liveStart = doc.length
                  glyph("chevron.forward", "输出", nil, font: mono)
                  add(preview + "  ", mono, .secondaryLabelColor)
                  if store?.chat?.database == nil {
                    link("实时输出") { store?.showOutput(turn, turn.stepKey(liveIdx)) }
                  }
                  add("\n", small)
                  doc.addAttribute(
                    .paragraphStyle, value: liveStyle,
                    range: NSRange(location: liveStart, length: doc.length - liveStart))
                }
              }
              let phaseRange = NSRange(location: phaseStart, length: doc.length - phaseStart)
              doc.addAttribute(.workCardGroup, value: group.id, range: phaseRange)
              if !indices.contains(where: { turn.steps[$0].liveState == "running" && !turn.steps[$0].livePreviewLine.isEmpty }) {
                doc.addAttribute(.workCardStyle, value: "pill", range: phaseRange)
              }
              if phaseAlert { doc.addAttribute(.workCardTone, value: "warn", range: phaseRange) }
              continue
            }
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
                  icon: nil, hint: info.tip, indent: 12, open: display,
                  lastSection: batch == group.sections.count - 1 && !display, cardID: group.id)
                if !display { continue }
              }
              for (itemIdx, i) in section.enumerated() {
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
                let stepOpen = expanded.contains(key)
                let isLastRow = batch == group.sections.count - 1 && itemIdx == section.count - 1
                disclosure(
                  key, title: prefix + step.actionTitle, meta: state, elapsed: single.elapsed(turn),
                  icon: nil, hint: step.actionTitle, indent: nested ? 26 : 12,
                  alert: state == "失败" || state == "待核实",
                  open: stepOpen, lastSection: isLastRow && !stepOpen, cardID: group.id)
                if stepOpen {
                  let fieldIndent: CGFloat = inset + (nested ? 26 : 12) + 10
                  if !step["command"].text.isEmpty && store?.chat?.database == nil {
                    let actStart = doc.length
                    let actStyle = NSMutableParagraphStyle()
                    actStyle.firstLineHeadIndent = fieldIndent
                    actStyle.headIndent = fieldIndent
                    actStyle.tailIndent = -14
                    actStyle.paragraphSpacing = 4
                    link("查看执行输出") { store?.showOutput(turn, key) }
                    add("\n", small)
                    doc.addAttribute(.paragraphStyle, value: actStyle, range: NSRange(location: actStart, length: doc.length - actStart))
                  }
                  let detailFields = [
                    ("command", "命令"), ("script", "脚本"), ("path", "路径"), ("cwd", "工作目录"),
                    ("stdout", "标准输出"), ("stderr", "错误输出"), ("exitCode", "退出码"),
                    ("backupPath", "备份路径"), ("rollback", "回滚"),
                  ].filter { !step[$0.0].text.isEmpty }
                  for (fieldIdx, (name, caption)) in detailFields.enumerated() {
                    let value = step[name].text
                    let isLastField = fieldIdx == detailFields.count - 1
                      && step["childRun"] == .null && !step["truncated"].flag && step["changeId"].text.isEmpty
                    let labelStart = doc.length
                    let labelStyle = NSMutableParagraphStyle()
                    labelStyle.firstLineHeadIndent = fieldIndent
                    labelStyle.headIndent = fieldIndent
                    labelStyle.tailIndent = -14
                    labelStyle.paragraphSpacingBefore = 2
                    labelStyle.paragraphSpacing = 2
                    add(caption + "   ", small, .secondaryLabelColor)
                    link("复制") { store?.copyInChat(value) }
                    if ["stdout", "stderr"].contains(name) {
                      let clipped = value.clippedStepPreview()
                      if clipped.truncated {
                        if store?.chat?.database == nil {
                          add("   ", small)
                          link("查看完整输出") { store?.showOutput(turn, key) }
                        }
                        add("\n", small)
                        doc.addAttribute(.paragraphStyle, value: labelStyle, range: NSRange(location: labelStart, length: doc.length - labelStart))
                        let boxStart = doc.length
                        let boxStyle = NSMutableParagraphStyle()
                        boxStyle.firstLineHeadIndent = fieldIndent + 8
                        boxStyle.headIndent = fieldIndent + 8
                        boxStyle.tailIndent = -20
                        boxStyle.minimumLineHeight = size * 1.4
                        boxStyle.paragraphSpacingBefore = 5
                        boxStyle.paragraphSpacing = isLastField ? 16 : 8
                        let notice = clipped.hiddenLines > 0 ? "… 前面省略 \(clipped.hiddenLines) 行 …\n" : "… 已截取尾部预览 …\n"
                        add(
                          notice + clipped.preview + "\n",
                          mono, name == "stderr" ? .systemRed : .labelColor)
                        let boxRange = NSRange(location: boxStart, length: doc.length - boxStart)
                        doc.addAttribute(.paragraphStyle, value: boxStyle, range: boxRange)
                        doc.addAttribute(.workInnerCode, value: "\(key)-\(name)", range: boxRange)
                      } else {
                        add("\n", small)
                        doc.addAttribute(.paragraphStyle, value: labelStyle, range: NSRange(location: labelStart, length: doc.length - labelStart))
                        let boxStart = doc.length
                        let boxStyle = NSMutableParagraphStyle()
                        boxStyle.firstLineHeadIndent = fieldIndent + 8
                        boxStyle.headIndent = fieldIndent + 8
                        boxStyle.tailIndent = -20
                        boxStyle.minimumLineHeight = size * 1.4
                        boxStyle.paragraphSpacingBefore = 5
                        boxStyle.paragraphSpacing = isLastField ? 16 : 8
                        add(value + "\n", mono, name == "stderr" ? .systemRed : .labelColor)
                        let boxRange = NSRange(location: boxStart, length: doc.length - boxStart)
                        doc.addAttribute(.paragraphStyle, value: boxStyle, range: boxRange)
                        doc.addAttribute(.workInnerCode, value: "\(key)-\(name)", range: boxRange)
                      }
                    } else {
                      add("\n", small)
                      doc.addAttribute(.paragraphStyle, value: labelStyle, range: NSRange(location: labelStart, length: doc.length - labelStart))
                      let valStart = doc.length
                      let valStyle = NSMutableParagraphStyle()
                      valStyle.firstLineHeadIndent = fieldIndent + 8
                      valStyle.headIndent = fieldIndent + 8
                      valStyle.tailIndent = -20
                      valStyle.minimumLineHeight = size * 1.4
                      valStyle.paragraphSpacingBefore = 5
                      valStyle.paragraphSpacing = isLastField ? 16 : 8
                      add(value + "\n", mono, .labelColor)
                      let valRange = NSRange(location: valStart, length: doc.length - valStart)
                      doc.addAttribute(.paragraphStyle, value: valStyle, range: valRange)
                      doc.addAttribute(.workInnerCode, value: "\(key)-\(name)", range: valRange)
                    }
                  }
                  if step["childRun"] != .null {
                    let cStart = doc.length
                    let cStyle = NSMutableParagraphStyle()
                    cStyle.firstLineHeadIndent = fieldIndent
                    cStyle.headIndent = fieldIndent
                    cStyle.tailIndent = -14
                    cStyle.paragraphSpacing = 6
                    for line in step.childSummaryLines {
                      add(line + "\n", small, .secondaryLabelColor)
                    }
                    link("子任务详情与控制") { store?.review = turn }
                    add("\n", small)
                    doc.addAttribute(.paragraphStyle, value: cStyle, range: NSRange(location: cStart, length: doc.length - cStart))
                  }
                  if step["truncated"].flag {
                    let tStart = doc.length
                    let tStyle = NSMutableParagraphStyle()
                    tStyle.firstLineHeadIndent = fieldIndent
                    tStyle.headIndent = fieldIndent
                    tStyle.paragraphSpacing = 8
                    add("输出已截断\n", small, .secondaryLabelColor, extra: [.paragraphStyle: tStyle])
                    doc.addAttribute(.paragraphStyle, value: tStyle, range: NSRange(location: tStart, length: doc.length - tStart))
                  }
                  if !step["changeId"].text.isEmpty {
                    let fStart = doc.length
                    let fStyle = NSMutableParagraphStyle()
                    fStyle.firstLineHeadIndent = fieldIndent
                    fStyle.headIndent = fieldIndent
                    fStyle.paragraphSpacing = 12
                    link("查看文件变更") { store?.showHistory(turn, tab: .changes) }
                    add("\n", small)
                    doc.addAttribute(.paragraphStyle, value: fStyle, range: NSRange(location: fStart, length: doc.length - fStart))
                  }
                } else if step.liveState == "failed" {
                  let reason = [step["stderr"].text, step["stdout"].text]
                    .joined(separator: "\n")
                    .split(whereSeparator: \.isNewline)
                    .map { $0.trimmingCharacters(in: .whitespaces) }
                    .first { !$0.isEmpty } ?? ""
                  if !reason.isEmpty {
                    let rStyle = NSMutableParagraphStyle()
                    rStyle.firstLineHeadIndent = (nested ? 26 : 12) + 22
                    rStyle.headIndent = (nested ? 26 : 12) + 22
                    rStyle.tailIndent = -14
                    rStyle.paragraphSpacing = isLastRow ? 14 : 6
                    add(
                      String(reason.prefix(160)) + "\n", small, .systemRed,
                      extra: [.paragraphStyle: rStyle])
                  }
                }
              }
            }
            let phaseRange = NSRange(location: phaseStart, length: doc.length - phaseStart)
            doc.addAttribute(.workCardGroup, value: group.id, range: phaseRange)
            if phaseAlert { doc.addAttribute(.workCardTone, value: "warn", range: phaseRange) }
          case .result: cards.result(turn, to: doc, co: self)
          case .decision: cards.pending(turn, to: doc, co: self)
          case .feedback:
            if turn.status == "cancelled" && !turn.canResume && turn.failureReason == nil {
              add("已停止\n", small, .secondaryLabelColor)
            } else if failed {
              cards.feedback(turn, to: doc, co: self)
            }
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
        if !failed, let info = turn.outcomeDisplay() {
          let key = "work:step-result-" + turn.id
          let canOpen = info.canExpand
          let resultOpen = canOpen && expanded.contains(key)
          let hint = resultOpen ? "收起核验依据" : "展开核验依据"
          let header: [NSAttributedString.Key: Any] = canOpen ? [.link: key, .toolTip: hint] : [:]
          let shield = info.verified ? "checkmark.shield" : "exclamationmark.shield"
          let outStart = doc.length
          let outStyle = NSMutableParagraphStyle()
          outStyle.firstLineHeadIndent = inset
          outStyle.headIndent = contentIndent
          outStyle.tailIndent = -12
          outStyle.minimumLineHeight = 23
          outStyle.paragraphSpacingBefore = 8
          outStyle.paragraphSpacing = resultOpen ? 6 : 14
          glyph(
            shield, canOpen ? hint : "核验结论", canOpen ? key : nil,
            tint: info.verified ? .systemGreen : .systemOrange)
          add(
            info.headline,
            NSFont.preferredFont(forTextStyle: .callout),
            info.verified ? .systemGreen : .systemOrange,
            extra: header)
          if canOpen { arrow(key, open: resultOpen) }
          if !info.verified, turn.id == turns.last?.id,
            store?.session != nil || store?.chat?.database != nil
          {
            add("   ", small)
            link("继续只读核验") {
              store?.submit(override: "请对刚才的操作与未核实项执行只读检查并验证结果。")
            }
          }
          add("\n", small)
          doc.addAttribute(.paragraphStyle, value: outStyle, range: NSRange(location: outStart, length: doc.length - outStart))
          if resultOpen {
            let rows = turn.conclusionRows(info, serverID: store?.chat?.serverId)
            for (idx, row) in rows.enumerated() {
              let evStart = doc.length
              let evStyle = NSMutableParagraphStyle()
              evStyle.firstLineHeadIndent = contentIndent
              evStyle.headIndent = contentIndent
              evStyle.tailIndent = -12
              evStyle.minimumLineHeight = 20
              evStyle.paragraphSpacing = idx == rows.count - 1 ? 14 : 4
              if let dest = row.target {
                let action = "work:action-" + String(actions.count)
                actions[action] = { [weak store] in
                  guard let store else { return }
                  switch dest {
                  case .output(let key): store.showOutput(turn, key)
                  case .services(let id):
                    if let list = turn.serviceCards.first(where: { $0.id == id }) {
                      store.inspectServices(store.panel(for: list, turn: turn))
                    }
                  }
                }
                add(row.text, small, .linkColor, extra: [.link: action, .toolTip: row.text])
                add("\n", small)
              } else {
                add(row.text + "\n", small, .secondaryLabelColor)
              }
              doc.addAttribute(.paragraphStyle, value: evStyle, range: NSRange(location: evStart, length: doc.length - evStart))
            }
          }
          let outRange = NSRange(location: outStart, length: doc.length - outStart)
          positions[key] = outRange
          doc.addAttribute(.workCardGroup, value: key, range: outRange)
          if !resultOpen { doc.addAttribute(.workCardStyle, value: "pill", range: outRange) }
          doc.addAttribute(.workCardTone, value: info.verified ? "good" : "warn", range: outRange)
        }
        if failed && answer.isEmpty { continue }
        let footerStart = doc.length
        let latest = turn.id == turns.last?.id
        let foot = NSMutableParagraphStyle()
        foot.minimumLineHeight = 24
        foot.paragraphSpacingBefore = 6
        foot.paragraphSpacing = latest ? 8 : 22
        foot.firstLineHeadIndent = TranscriptMetrics.actionInset(available)
        foot.headIndent = foot.firstLineHeadIndent
        foot.tabStops = [NSTextTab(textAlignment: .right, location: max(90, available - inset))]
        let info = TranscriptMetrics.actionFont
        if !answer.isEmpty {
          if latest {
            iconLink("doc.on.doc", "复制") { store?.copyInChat(answer) }
            iconLink("text.quote", "引用") {
              store?.reference(TextReference(id: "quote:" + turn.id, kind: "引用文本", text: answer))
            }
          } else {
            foot.addTabStop(NSTextTab(textAlignment: .left,
              location: foot.firstLineHeadIndent + 2 * TranscriptMetrics.actionWidth))
            add("\t", info)
            footers[footers.count - 1] = NSRange(location: footerStart, length: 1)
          }
        }
        if !turn.steps.isEmpty || turn.outcome != nil {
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
      view.window?.invalidateCursorRects(for: view)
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
