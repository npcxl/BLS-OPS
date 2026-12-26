import SwiftUI

/// Search within a card, sheet or pane without relocating its field to the
/// window toolbar. AppKit owns the magnifier, cancel button and field editor.
struct WorkSearchField: NSViewRepresentable {
  let prompt: String
  @Binding var text: String
  var focus: Binding<Bool>?
  var submit: (() -> Void)?
  var move: ((Int) -> Void)?
  var cancel: (() -> Void)?

  init(
    _ prompt: String, text: Binding<String>, focus: Binding<Bool>? = nil,
    submit: (() -> Void)? = nil, move: ((Int) -> Void)? = nil, cancel: (() -> Void)? = nil
  ) {
    self.prompt = prompt
    _text = text
    self.focus = focus
    self.submit = submit
    self.move = move
    self.cancel = cancel
  }

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  func makeNSView(context: Context) -> NSSearchField {
    let field = NSSearchField()
    field.delegate = context.coordinator
    field.target = context.coordinator
    field.action = #selector(Coordinator.change(_:))
    field.alignment = .left
    field.baseWritingDirection = .leftToRight
    field.setContentHuggingPriority(.defaultLow, for: .horizontal)
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    return field
  }

  func updateNSView(_ field: NSSearchField, context: Context) {
    context.coordinator.owner = self
    field.placeholderString = prompt
    field.setAccessibilityLabel(prompt)
    field.isEnabled = context.environment.isEnabled
    field.controlSize = context.environment.controlSize == .large ? .large : .regular
    if (field.currentEditor() as? NSTextView)?.hasMarkedText() != true, field.stringValue != text {
      field.stringValue = text
    }
    let coordinator = context.coordinator
    if focus?.wrappedValue == true && !coordinator.requestedFocus {
      Task { @MainActor [weak field, weak coordinator] in
        guard let field, field.isEnabled, coordinator?.owner.focus?.wrappedValue == true,
          field.currentEditor() == nil
        else { return }
        field.window?.makeFirstResponder(field)
      }
    }
    coordinator.requestedFocus = focus?.wrappedValue == true
  }

  @MainActor final class Coordinator: NSObject, NSSearchFieldDelegate {
    var owner: WorkSearchField
    var requestedFocus = false
    init(_ owner: WorkSearchField) { self.owner = owner }
    @objc func change(_ field: NSSearchField) {
      guard field.isEnabled, (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else {
        return
      }
      if owner.text != field.stringValue { owner.text = field.stringValue }
    }
    func controlTextDidChange(_ notification: Notification) {
      if let field = notification.object as? NSSearchField { change(field) }
    }
    func controlTextDidBeginEditing(_ notification: Notification) {
      owner.focus?.wrappedValue = true
    }
    func controlTextDidEndEditing(_ notification: Notification) {
      owner.focus?.wrappedValue = false
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool
    {
      guard !textView.hasMarkedText(), control.isEnabled else { return false }
      switch selector {
      case #selector(NSResponder.insertNewline(_:)):
        guard let submit = owner.submit else { return false }
        submit()
      case #selector(NSResponder.moveUp(_:)), #selector(NSResponder.moveDown(_:)):
        guard let move = owner.move else { return false }
        move(selector == #selector(NSResponder.moveUp(_:)) ? -1 : 1)
      case #selector(NSResponder.cancelOperation(_:)):
        if !owner.text.isEmpty {
          owner.text = ""
          control.stringValue = ""
        } else if let cancel = owner.cancel {
          cancel()
        } else {
          return false
        }
      default: return false
      }
      return true
    }
  }
}
