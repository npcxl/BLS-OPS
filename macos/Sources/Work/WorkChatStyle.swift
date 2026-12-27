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
  static let cardFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.labelColor.withAlphaComponent(dark ? 0.045 : 0.025)
  }
  static let cardWarnFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemOrange.withAlphaComponent(dark ? 0.12 : 0.065)
  }
  static let cardWarnBorder = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemOrange.withAlphaComponent(dark ? 0.34 : 0.28)
  }
  static let cardVerifiedFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemGreen.withAlphaComponent(dark ? 0.11 : 0.055)
  }
  static let cardVerifiedBorder = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemGreen.withAlphaComponent(dark ? 0.30 : 0.22)
  }
  static let pillNeutralFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.labelColor.withAlphaComponent(dark ? 0.11 : 0.06)
  }
  static let pillGoodFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemGreen.withAlphaComponent(dark ? 0.20 : 0.12)
  }
  static let pillWarnFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemOrange.withAlphaComponent(dark ? 0.20 : 0.12)
  }
  static let pillBadFill = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.systemRed.withAlphaComponent(dark ? 0.20 : 0.12)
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

/// Keep grouped macOS Form text inputs left-aligned inside clear bounded fields
/// rather than floating flush-right with trailing cursor alignment.
struct WorkFormField: View {
  let label: String
  @Binding var text: String
  var prompt = ""
  var width: CGFloat = 250

  init(_ label: String, text: Binding<String>, prompt: String = "", width: CGFloat = 250) {
    self.label = label
    _text = text
    self.prompt = prompt
    self.width = width
  }

  var body: some View {
    LabeledContent(label) {
      TextField(label, text: $text, prompt: Text(prompt.isEmpty ? label : prompt))
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: width, alignment: .leading)
    }
  }
}

struct WorkFormSecureField: View {
  let label: String
  @Binding var text: String
  var prompt = ""
  var width: CGFloat = 250

  init(_ label: String, text: Binding<String>, prompt: String = "", width: CGFloat = 250) {
    self.label = label
    _text = text
    self.prompt = prompt
    self.width = width
  }

  var body: some View {
    LabeledContent(label) {
      SecureField(label, text: $text, prompt: Text(prompt.isEmpty ? label : prompt))
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: width, alignment: .leading)
    }
  }
}

struct WorkFormNumberField: View {
  let label: String
  @Binding var value: Int
  var width: CGFloat = 140

  init(_ label: String, value: Binding<Int>, width: CGFloat = 140) {
    self.label = label
    _value = value
    self.width = width
  }

  var body: some View {
    LabeledContent(label) {
      TextField(label, value: $value, format: .number.grouping(.never))
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: width, alignment: .leading)
    }
  }
}

struct WorkFormTextArea: View {
  let label: String
  @Binding var text: String
  var prompt = ""
  var lines: ClosedRange<Int> = 2...5

  init(
    _ label: String, text: Binding<String>, prompt: String = "", lines: ClosedRange<Int> = 2...5
  ) {
    self.label = label
    _text = text
    self.prompt = prompt
    self.lines = lines
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(label)
        .font(.callout)
        .foregroundStyle(.secondary)
      TextField(label, text: $text, prompt: prompt.isEmpty ? nil : Text(prompt), axis: .vertical)
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
        .lineLimit(lines)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .padding(.vertical, 2)
  }
}

struct WorkHoverCardButtonStyle: ButtonStyle {
  var cornerRadius: CGFloat = 12
  var fillOpacity: Double = 0.045
  var hoverFillOpacity: Double = 0.09
  var borderOpacity: Double = 0.09
  var hoverBorderOpacity: Double = 0.18
  var selected = false

  func makeBody(configuration: Configuration) -> some View {
    HoverCardBody(
      configuration: configuration,
      cornerRadius: cornerRadius,
      fillOpacity: fillOpacity,
      hoverFillOpacity: hoverFillOpacity,
      borderOpacity: borderOpacity,
      hoverBorderOpacity: hoverBorderOpacity,
      selected: selected)
  }

  private struct HoverCardBody: View {
    let configuration: ButtonStyle.Configuration
    let cornerRadius: CGFloat
    let fillOpacity: Double
    let hoverFillOpacity: Double
    let borderOpacity: Double
    let hoverBorderOpacity: Double
    let selected: Bool
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
      let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
      configuration.label
        .background(
          shape.fill(
            selected
              ? Color.accentColor.opacity(hovering ? 0.14 : 0.09)
              : Color.primary.opacity(
                !isEnabled
                  ? fillOpacity
                  : (configuration.isPressed
                    ? hoverFillOpacity + 0.03
                    : (hovering ? hoverFillOpacity : fillOpacity))))
        )
        .overlay(
          shape.stroke(
            selected
              ? Color.accentColor.opacity(0.45)
              : Color.primary.opacity(hovering && isEnabled ? hoverBorderOpacity : borderOpacity),
            lineWidth: 1)
        )
        .contentShape(shape)
        .workActionCursor()
        .scaleEffect(reduceMotion || !configuration.isPressed || !isEnabled ? 1.0 : 0.985)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovering)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.10), value: configuration.isPressed)
        .onHover { hovering = $0 }
    }
  }
}

struct WorkHoverIconButtonStyle: ButtonStyle {
  var width: CGFloat = 26
  var height: CGFloat = 26
  var cornerRadius: CGFloat = 6
  var horizontalPadding: CGFloat = 0

  func makeBody(configuration: Configuration) -> some View {
    HoverIconBody(
      configuration: configuration,
      width: width,
      height: height,
      cornerRadius: cornerRadius,
      horizontalPadding: horizontalPadding)
  }

  private struct HoverIconBody: View {
    let configuration: ButtonStyle.Configuration
    let width: CGFloat
    let height: CGFloat
    let cornerRadius: CGFloat
    let horizontalPadding: CGFloat
    @State private var hovering = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
      let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
      configuration.label
        .padding(.horizontal, horizontalPadding)
        .frame(minWidth: width, minHeight: height)
        .background(
          shape.fill(
            isEnabled && (hovering || configuration.isPressed)
              ? Color.primary.opacity(configuration.isPressed ? 0.12 : 0.07)
              : Color.clear)
        )
        .contentShape(shape)
        .workActionCursor()
        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hovering)
        .onHover { hovering = $0 }
    }
  }
}

// A control's cursor must end at its hit area, including inside a selectable transcript.
extension View {
  func workActionCursor() -> some View { modifier(WorkActionCursor()) }
}
extension EnvironmentValues {
  @Entry var inTranscriptCard = false
}

private struct WorkActionCursor: ViewModifier {
  @Environment(\.inTranscriptCard) private var inCard
  @Environment(\.isEnabled) private var enabled
  func body(content: Content) -> some View {
    if inCard {
      content.background { ActionCursorArea(enabled: enabled).allowsHitTesting(false) }
    } else if #available(macOS 15, *) {
      content.pointerStyle(enabled ? .link : .default)
    } else {
      content.background { ActionCursorArea(enabled: enabled).allowsHitTesting(false) }
    }
  }
}

// SwiftUI buttons can share a single hosting view. Expose each control's
// measured bounds to the transcript without intercepting clicks or drags.
struct ActionCursorArea: NSViewRepresentable {
  let enabled: Bool
  final class Area: NSView {
    var enabled = true
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func resetCursorRects() {
      addCursorRect(visibleRect, cursor: enabled ? .pointingHand : .arrow)
    }
  }
  func makeNSView(context: Context) -> Area { Area() }
  func updateNSView(_ view: Area, context: Context) {
    guard view.enabled != enabled else { return }
    view.enabled = enabled
    view.window?.invalidateCursorRects(for: view)
  }
}

struct WorkSendButton: View {
  let title: String
  let enabled: Bool
  var queued = false
  let action: () -> Void
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    Button(action: action) {
      Image(systemName: queued ? "plus.circle.fill" : "arrow.up.circle.fill")
        .font(.system(size: 26))
        .symbolRenderingMode(.monochrome)
        .foregroundStyle(enabled ? Color.accentColor : Color(nsColor: .disabledControlTextColor))
        .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
        .animation(reduceMotion ? nil : .smooth(duration: 0.18), value: queued)
        .frame(width: 30, height: 30)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .workActionCursor()
    .disabled(!enabled)
    .accessibilityLabel(title)
  }
}
