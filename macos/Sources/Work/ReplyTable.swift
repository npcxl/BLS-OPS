import AppKit

/// Keep cell text inside the same selectable document as the rest of the reply.
struct ReplyTable {
  let rows: [[String]]
  let columns: [NSTextAlignment]
  let next: Int

  static func cells(_ line: String) -> [String] {
    var input = line.trimmingCharacters(in: .whitespacesAndNewlines)[...]
    if input.first == "|" { input.removeFirst() }
    var row = [String]()
    var item = ""
    var ticks = 0
    var separator = false
    while let c = input.popFirst() {
      separator = false
      if c == "\\", input.first == "|" {
        input.removeFirst()
        item.append("|")
      } else if c == "\u{60}" {
        var n = 1
        while input.first == c {
          n += 1
          input.removeFirst()
        }
        if n == ticks { ticks = 0 } else if ticks == 0 { ticks = n }
        item += String(repeating: "\u{60}", count: n)
      } else if c == "|", ticks == 0 {
        row.append(item.trimmingCharacters(in: .whitespaces))
        item = ""
        separator = true
      } else {
        item.append(c)
      }
    }
    if !separator { row.append(item.trimmingCharacters(in: .whitespaces)) }
    return row
  }
  init?(_ lines: [String], at start: Int) {
    guard start + 1 < lines.count, lines[start].contains("|"), lines[start + 1].contains("-") else {
      return nil
    }
    let header = Self.cells(lines[start])
    let markers = Self.cells(lines[start + 1])
    guard header.count > 1, header.count == markers.count,
      markers.allSatisfy({ $0.wholeMatch(of: /:?-+:?/) != nil })
    else { return nil }
    columns = markers.map { $0.hasSuffix(":") ? ($0.hasPrefix(":") ? .center : .right) : .left }
    var content = [header]
    var end = start + 2
    while end < lines.count, lines[end].contains("|") {
      var fields = Self.cells(lines[end])
      guard fields.count <= header.count else { break }
      while fields.count < header.count { fields.append("") }
      content.append(fields)
      end += 1
    }
    rows = content
    next = end
  }

  @MainActor func render(_ renderer: ReplyText) -> NSAttributedString {
    let result = NSMutableAttributedString()
    let table = NSTextTable()
    table.numberOfColumns = columns.count
    table.layoutAlgorithm = .fixedLayoutAlgorithm
    table.collapsesBorders = true
    table.hidesEmptyCells = false
    table.setContentWidth(100, type: .percentageValueType)
    let widths = columns.indices.map { column in
      rows.prefix(24).reduce(CGFloat(55)) { width, row in
        let natural = (row[column] as NSString).size(withAttributes: [.font: renderer.normal]).width
        return max(width, min(340, natural + 24))
      }
    }
    let sum = widths.reduce(0, +)
    for (r, row) in rows.enumerated() {
      for (c, value) in row.enumerated() {
        let block = NSTextTableBlock(
          table: table, startingRow: r, rowSpan: 1, startingColumn: c, columnSpan: 1)
        block.setContentWidth(100 * widths[c] / sum, type: .percentageValueType)
        block.setWidth(8, type: .absoluteValueType, for: .padding)
        block.verticalAlignment = .topAlignment
        let style = NSMutableParagraphStyle()
        style.textBlocks = [block]
        style.minimumLineHeight = renderer.size * 1.5
        style.alignment = columns[c]
        style.lineBreakMode = .byCharWrapping
        let text = renderer.inlineText(value, heading: 0, quote: false)
        if !value.isEmpty && text.length == 0 {
          text.append(NSAttributedString(string: value, attributes: [.font: renderer.normal]))
        }
        if r == 0 {
          text.addAttribute(
            .font, value: NSFont.systemFont(ofSize: renderer.size, weight: .semibold),
            range: NSRange(location: 0, length: text.length))
        }
        text.append(NSAttributedString(string: "\n", attributes: [.font: renderer.normal]))
        let range = NSRange(location: 0, length: text.length)
        text.addAttribute(.paragraphStyle, value: style, range: range)
        if value.isEmpty { text.addAttribute(.emptyWorkCell, value: true, range: range) }
        result.append(text)
      }
    }
    return result
  }
}

extension NSAttributedString.Key {
  static let emptyWorkCell = NSAttributedString.Key("BLSWork.emptyTableCell")
}

extension TranscriptView {
  // The placeholder is visual only. Selecting or copying an empty cell stays lossless.
  func drawEmptyCells(in range: NSRange, storage: NSTextStorage, manager: NSLayoutManager) {
    storage.enumerateAttribute(.emptyWorkCell, in: range) { mark, chars, _ in
      guard mark != nil else { return }
      for index in chars.location..<NSMaxRange(chars) {
        let glyph = manager.glyphIndexForCharacter(at: index)
        let rect = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let point = NSPoint(
          x: textContainerOrigin.x + rect.minX, y: textContainerOrigin.y + rect.midY - 8)
        ("—" as NSString).draw(
          at: point,
          withAttributes: [
            .foregroundColor: NSColor.tertiaryLabelColor, .font: NSFont.systemFont(ofSize: 12),
          ])
      }
    }
  }
}
