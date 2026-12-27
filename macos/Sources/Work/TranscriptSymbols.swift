import AppKit

extension NSAttributedString.Key {
  static let workDisclosure = NSAttributedString.Key("BLSWork.disclosure")
}

/// Layout slots are shared by the selectable text, its hover controls and hit testing.
enum TranscriptMetrics {
  static let leadingWidth: CGFloat = 20
  static let arrowWidth: CGFloat = 18
  static let actionWidth: CGFloat = 26
  static let actionHeight: CGFloat = 20
  static let actionIcon: CGFloat = 13
  @MainActor static var actionFont: NSFont { .preferredFont(forTextStyle: .subheadline) }
  static func inset(_ width: CGFloat) -> CGFloat { min(14, max(4, width * 0.016)) }
  static func actionInset(_ width: CGFloat) -> CGFloat {
    max(0, inset(width) - (actionWidth - actionIcon) / 2)
  }
}

private final class TranscriptDisclosure: NSTextAttachment {
  var highlighted: NSImage?
  override func image(
    forBounds bounds: CGRect, textContainer: NSTextContainer?, characterIndex: Int
  )
    -> NSImage?
  {
    if let manager = textContainer?.layoutManager,
      manager.temporaryAttribute(
        .foregroundColor, atCharacterIndex: characterIndex, effectiveRange: nil) != nil
    {
      return highlighted
    }
    return image
  }
}

@MainActor final class TranscriptSymbols {
  enum Role { case leading, disclosure, action, inline }
  private var cache = [String: NSTextAttachment]()

  /// alignmentRect represents the typographic bounds of a symbol. Its bitmap
  /// can have different margins above and below, especially on the two chevrons.
  private func image(
    _ name: String, label: String, font: NSFont, role: Role, color: NSColor
  ) -> NSImage? {
    guard let source = NSImage(systemSymbolName: name, accessibilityDescription: label) else {
      return nil
    }
    let pointSize: CGFloat
    let slot: NSSize
    let gap: CGFloat
    switch role {
    case .leading:
      pointSize = min(13, font.pointSize)
      slot = NSSize(width: TranscriptMetrics.leadingWidth, height: 18)
      gap = -3
    case .disclosure:
      pointSize = 9
      slot = NSSize(width: TranscriptMetrics.arrowWidth, height: 15)
      gap = 2
    case .action:
      pointSize = TranscriptMetrics.actionIcon
      slot = NSSize(width: TranscriptMetrics.actionWidth, height: TranscriptMetrics.actionHeight)
      gap = 0
    case .inline:
      pointSize = font.pointSize
      slot = NSSize(width: 16, height: 18)
      gap = 0
    }
    // AppKit applies the alpha of a translucent palette color twice for
    // template images. Apply it once when compositing the opaque symbol.
    let opaque = NSColor(name: nil) { _ in color.withAlphaComponent(1) }
    let config = NSImage.SymbolConfiguration(
      pointSize: pointSize, weight: role == .disclosure ? .semibold : .regular
    )
    .applying(.init(paletteColors: [opaque]))
    guard let symbol = source.withSymbolConfiguration(config) else { return nil }
    let alignment = symbol.alignmentRect
    let scale = min(
      1, (slot.width - 2 * abs(gap)) / symbol.size.width,
      slot.height / (2 * max(alignment.midY, symbol.size.height - alignment.midY)))
    let rect = NSRect(
      x: slot.width / 2 + gap - alignment.midX * scale,
      y: slot.height / 2 - alignment.midY * scale,
      width: symbol.size.width * scale, height: symbol.size.height * scale)
    let result = NSImage(size: slot, flipped: false) { _ in
      symbol.draw(in: rect, from: .zero, operation: .sourceOver, fraction: color.alphaComponent)
      return true
    }
    result.accessibilityDescription = label
    return result
  }

  func append(
    _ name: String, label: String, role: Role, font: NSFont, color: NSColor,
    link: Any?, dark: Bool, to doc: NSMutableAttributedString
  ) {
    let id = "\(dark)/\(role)/\(font.pointSize)/\(font.capHeight)/\(color)/\(name)/\(label)"
    let attachment: NSTextAttachment
    if let existing = cache[id] {
      attachment = existing
    } else {
      guard let icon = image(name, label: label, font: font, role: role, color: color) else {
        return
      }
      if role == .disclosure {
        let arrow = TranscriptDisclosure()
        arrow.highlighted = image(name, label: label, font: font, role: role, color: .labelColor)
        attachment = arrow
      } else {
        attachment = NSTextAttachment()
      }
      attachment.image = icon
      attachment.bounds = NSRect(
        x: 0, y: (font.capHeight - icon.size.height) / 2,
        width: icon.size.width, height: icon.size.height)
      cache[id] = attachment
    }
    let span = NSMutableAttributedString(attachment: attachment)
    let range = NSRange(location: 0, length: span.length)
    span.addAttributes([.font: font, .toolTip: label], range: range)
    if let link { span.addAttribute(.link, value: link, range: range) }
    if role == .disclosure {
      span.addAttribute(.workDisclosure, value: name, range: range)
    }
    doc.append(span)
  }

  func chevron(
    _ key: String, open: Bool, font: NSFont, dark: Bool, to doc: NSMutableAttributedString
  ) {
    append(
      open ? "chevron.down" : "chevron.right", label: open ? "收起" : "展开",
      role: .disclosure, font: font, color: .secondaryLabelColor, link: key, dark: dark, to: doc)
  }
}
