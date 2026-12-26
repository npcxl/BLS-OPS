import AppKit

// Keep the rendered text in a single TextKit document, including list markers.
@MainActor struct ReplyText {
  let size: CGFloat
  let normal: NSFont
  let code: NSFont
  init(size: CGFloat) {
    self.size = size
    normal = .systemFont(ofSize: size)
    code = .monospacedSystemFont(ofSize: size * 0.85, weight: .regular)
  }
  func render(_ prose: String) -> NSAttributedString {
    let result = NSMutableAttributedString()
    var blank = false
    for line in prose.components(separatedBy: "\n") {
      let content = String(line.drop(while: { $0.isWhitespace }))
      if content.isEmpty {
        blank = true
        continue
      }
      let depth = content.prefix(while: { $0 == "#" }).count
      let heading = (1...6).contains(depth) && content.dropFirst(depth).first == " "
      let bullet = ["- ", "* ", "+ "].contains(String(content.prefix(2)))
      let quote = content.hasPrefix("> ")
      let numbered = content.prefix(while: { $0.isNumber })
      let ordered = (!numbered.isEmpty && content.dropFirst(numbered.count).hasPrefix(". "))
      let level = max(0, min(5, (line.count - content.count) / 2))
      var source = content
      if heading { source = String(content.dropFirst(depth + 1)) }
      if quote { source = String(content.dropFirst(2)) }
      if bullet { source = "•\t" + content.dropFirst(2) }
      if ordered { source = String(numbered) + ".\t" + content.dropFirst(numbered.count + 2) }
      let native = inlineText(source, heading: heading ? depth : 0, quote: quote)
      let paragraph = NSMutableParagraphStyle()
      paragraph.minimumLineHeight = size * 2
      paragraph.paragraphSpacingBefore = blank && result.length > 0 ? size * 0.65 : 0
      paragraph.paragraphSpacing = bullet || ordered ? size * 0.65 : 0
      if bullet || ordered {
        let indent = CGFloat(level) * size + size * 0.65
        let stop = indent + (ordered ? size * 1.9 : size * 1.3)
        paragraph.firstLineHeadIndent = indent
        paragraph.headIndent = stop
        paragraph.tabStops = [NSTextTab(textAlignment: .left, location: stop)]
      } else if quote {
        paragraph.firstLineHeadIndent = size
        paragraph.headIndent = size
      }
      native.append(NSAttributedString(string: "\n", attributes: [.font: normal]))
      native.addAttribute(
        .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: native.length))
      result.append(native)
      blank = false
    }
    return result
  }
  func inlineText(_ source: String, heading: Int, quote: Bool) -> NSMutableAttributedString {
    let md =
      (try? AttributedString(
        markdown: source, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
      ?? AttributedString(source)
    let native = NSMutableAttributedString(attributedString: NSAttributedString(md))
    native.enumerateAttribute(.link, in: NSRange(location: 0, length: native.length)) {
      value, range, _ in
      guard let value else { return }
      guard let url = URL(string: String(describing: value)),
        ["http", "https"].contains(url.scheme?.lowercased()), url.user == nil, url.password == nil,
        url.host != nil
      else {
        native.removeAttribute(.link, range: range)
        return
      }
      native.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: range)
    }
    var start = 0
    for run in md.runs {
      let intent = run.inlinePresentationIntent
      let length = String(md[run.range].characters).utf16.count
      var font = normal
      if heading > 0 {
        font = .systemFont(ofSize: size + (heading < 3 ? 3 : 1), weight: .semibold)
      } else if intent?.contains(.stronglyEmphasized) == true {
        font = .systemFont(ofSize: size, weight: .semibold)
      }
      if intent?.contains(.emphasized) == true {
        font = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask)
      }
      var attrs: [NSAttributedString.Key: Any] = [
        .font: font, .foregroundColor: quote ? NSColor.secondaryLabelColor : NSColor.labelColor,
      ]
      if intent?.contains(.code) == true {
        attrs[.font] = code
        attrs[.backgroundColor] = NSColor.labelColor.withAlphaComponent(0.065)
      }
      if intent?.contains(.strikethrough) == true {
        attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
      }
      native.addAttributes(attrs, range: NSRange(location: start, length: length))
      start += length
    }
    return native
  }
}

// Suppress only a fully repeated name/status table. Keep diagnostic or
// comparison columns and every row that differs from the verified snapshot.
extension Turn {
  var displayAnswer: String {
    guard !services.isEmpty, answer.contains("|") else { return answer }
    let names: Set<String> = [
      "服务", "服务名", "名称", "服务名称", "service", "name", "unit", "容器", "容器名", "container",
    ]
    let states: Set<String> = ["状态", "运行状态", "当前状态", "status", "state"]
    func clean(_ value: String) -> String {
      value.trimmingCharacters(in: .whitespaces).trimmingCharacters(
        in: CharacterSet(charactersIn: "*`")
      ).lowercased()
    }
    func fields(_ line: String) -> [String] {
      let line = line.trimmingCharacters(in: .whitespaces).trimmingCharacters(
        in: CharacterSet(charactersIn: "|"))
      return line.split(separator: "|", omittingEmptySubsequences: false).map { clean(String($0)) }
    }
    let lines = answer.components(separatedBy: "\n")
    var kept = [String]()
    var index = 0
    var fence = false
    while index < lines.count {
      let current = lines[index]
      if current.hasPrefix("```") { fence.toggle() }
      let header = fields(current)
      if !fence, header.count == 2, index + 2 < lines.count,
        let name = header.firstIndex(where: names.contains),
        states.contains(header[1 - name]), fields(lines[index + 1]).count == 2,
        fields(lines[index + 1]).allSatisfy({
          $0.count >= 3 && $0.contains("-") && $0.allSatisfy { $0 == "-" || $0 == ":" }
        })
      {
        var end = index + 2
        var duplicate = true
        while end < lines.count && lines[end].contains("|") {
          let row = fields(lines[end])
          if row.count != 2
            || !services.contains(where: { item in
              clean(item["name"].text) == row[name] && !row[1 - name].isEmpty
                && [clean(item["status"].text), clean(item["statusText"].text)].contains(
                  row[1 - name])
            })
          {
            duplicate = false
          }
          end += 1
        }
        if duplicate && end > index + 2 {
          index = end
          continue
        }
      }
      kept.append(current)
      index += 1
    }
    return kept.joined(separator: "\n")
  }
}
