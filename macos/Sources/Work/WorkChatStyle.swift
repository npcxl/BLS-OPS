import SwiftUI

/// Measurements use window content points. TextKit and SwiftUI both use the same
/// column, excluding the title bar and the leading conversation list.
struct WorkChatMetrics: Equatable {
  let width, height: CGFloat
  let welcome: Bool
  var maxRows: Int {
    let limit = max(4, min(16, Int((height * 0.33 / 24).rounded(.down))))
    return welcome ? min(6, limit) : limit
  }
  var column: CGFloat {
    let width = WorkLayout.column(self.width)
    return welcome ? min(width, 840) : width
  }
  var gutter: CGFloat { welcome ? 20 : width < 1180 ? 16 : 32 }
  var bottom: CGFloat { welcome ? 28 : 14 }
  static let line: CGFloat = 22
  static let editorInset: CGFloat = 6
  static let toolbar: CGFloat = 28
  static let toolGap: CGFloat = 8
}

/// Keep system colors unresolved so AppKit can draw the same document in
/// active, inactive, increased contrast and dark windows.
enum WorkChatColor {
  static let canvas = NSColor.textBackgroundColor
  static let body = NSColor.textColor
  static let muted = NSColor.secondaryLabelColor
  static let prompt = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.controlAccentColor.withAlphaComponent(dark ? 0.24 : 0.11)
  }
  static let bubbleFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return dark
      ? NSColor(red: 0.13, green: 0.145, blue: 0.185, alpha: 1.0)
      : NSColor(white: 0.975, alpha: 1.0)
  }
  static let bubbleBorder = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.labelColor.withAlphaComponent(dark ? 0.11 : 0.08)
  }
  static let codeFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return dark
      ? NSColor(red: 0.11, green: 0.125, blue: 0.16, alpha: 1.0)
      : NSColor(white: 0.965, alpha: 1.0)
  }
  static let inlineCodeFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.labelColor.withAlphaComponent(dark ? 0.13 : 0.06)
  }
  static let pillAccent = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.controlAccentColor.withAlphaComponent(dark ? 0.18 : 0.09)
  }
  static let quoteBar = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.controlAccentColor.withAlphaComponent(dark ? 0.50 : 0.42)
  }
}

extension PromptPreview {
  static func attributed(_ source: String, font: NSFont) -> NSMutableAttributedString {
    NSMutableAttributedString(
      string: source, attributes: [.font: font, .foregroundColor: NSColor.textColor])
  }
}

/// A status glyph can use the system warning color. The explanation remains
/// normal, selectable label text even when color differentiation is disabled.
struct WorkIssue: View {
  let message: String
  init(_ message: String) { self.message = message }
  var body: some View {
    if !message.isEmpty {
      Label {
        Text(message).foregroundStyle(.primary).fixedSize(horizontal: false, vertical: true)
      } icon: {
        Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
      }.accessibilityLabel("提示，" + message)
    }
  }
}
