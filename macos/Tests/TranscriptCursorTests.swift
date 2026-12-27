import AppKit
import XCTest

@testable import BLSWork

extension TranscriptTests {
  // Exercise the two AppKit callbacks directly, without moving the user's mouse.
  // Verifying resetCursorRects alone misses NSTextView's full-view tracking area.
  private func checkPointer(
    _ cursor: NSCursor, at location: NSPoint, in view: TranscriptView,
    file: StaticString = #filePath, line: UInt = #line
  ) throws {
    let window = try XCTUnwrap(view.window)
    let event = try XCTUnwrap(
      NSEvent.mouseEvent(
        with: .mouseMoved, location: location, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 1, clickCount: 0, pressure: 0))
    XCTAssertEqual(
      view.transcriptCursor(at: view.convert(location, from: nil)), cursor, file: file, line: line)
    let previous = NSCursor.current
    defer { previous.set() }
    let other: NSCursor = cursor == .iBeam ? .pointingHand : .iBeam
    other.set()
    view.mouseMoved(with: event)
    XCTAssertEqual(NSCursor.current, cursor, "mouseMoved", file: file, line: line)
    other.set()
    view.cursorUpdate(with: event)
    XCTAssertEqual(NSCursor.current, cursor, "cursorUpdate", file: file, line: line)
  }

  private func descendants<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
    if let match = view as? T { return [match] }
    return view.subviews.flatMap { descendants(type, in: $0) }
  }

  func testTranscriptCursorMovesBetweenTextServiceControlsAndLatest() async throws {
    let store = Workspace()
    _ = try seedDockerCard(store)
    store.permission = "ask"
    let w = window(store)
    defer { w.close() }
    w.setContentSize(.init(width: 1050, height: 710))
    w.orderFront(nil)
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let doc = try XCTUnwrap(scroll.documentView as? TranscriptView)
    let card = try XCTUnwrap(doc.subviews.first { $0 is CardHostingView })
    scroll.contentView.scroll(to: .init(x: 0, y: max(0, card.frame.minY - 140)))
    try await settle(w)
    let bounds = card.convert(card.bounds, to: nil)
    let field = try XCTUnwrap(descendants(NSSearchField.self, in: card).first)
    let search = field.convert(field.bounds, to: nil)
    let header = NSPoint(x: search.midX, y: bounds.maxY - 18)
    let selection = doc.selectedRange()
    var text: NSPoint?
    var link: NSPoint?
    doc.forEachCursorRect { rect, cursor in
      let center = doc.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
      guard center.y > bounds.maxY, rect.width >= 24, rect.height >= 8 else { return }
      if cursor == .iBeam { text = center }
      if cursor == .pointingHand { link = center }
    }
    let prompt = try XCTUnwrap(text)
    try checkPointer(.iBeam, at: prompt, in: doc)
    let buttons = doc.subviews.compactMap { $0 as? NSStackView }.filter { !$0.isHidden }
    let copy = try XCTUnwrap(buttons.flatMap { $0.arrangedSubviews }.first { $0.toolTip == "复制" })
    copy.superview?.layoutSubtreeIfNeeded()
    let icon = copy.convert(copy.bounds, to: nil)
    XCTAssertGreaterThanOrEqual(icon.height, 20)
    try checkPointer(.pointingHand, at: .init(x: icon.midX, y: icon.midY), in: doc)
    try checkPointer(.pointingHand, at: header, in: doc)
    try checkPointer(.iBeam, at: .init(x: search.midX, y: search.midY), in: doc)
    try checkPointer(.pointingHand, at: .init(x: bounds.maxX - 80, y: search.midY), in: doc)
    try checkPointer(.pointingHand, at: try XCTUnwrap(link), in: doc)
    try checkPointer(.arrow, at: .init(x: bounds.minX + 14, y: bounds.maxY + 15), in: doc)
    try checkPointer(.pointingHand, at: .init(x: bounds.minX + 62, y: search.midY - 37), in: doc)
    let restart = NSPoint(x: bounds.maxX - 123, y: search.midY - 66)
    try checkPointer(.pointingHand, at: restart, in: doc)
    let latest = try XCTUnwrap(scroll.navigation?.latestButton)
    let button = latest.convert(latest.bounds, to: nil)
    try checkPointer(.pointingHand, at: .init(x: button.midX, y: button.midY), in: doc)
    try checkPointer(.iBeam, at: prompt, in: doc)
    try checkPointer(.pointingHand, at: header, in: doc)
    XCTAssertEqual(doc.selectedRange(), selection)

    // The same window coordinate must follow what scrolled under it.
    let offset = scroll.offset
    scroll.move(offset + header.y - search.midY)
    try await settle(w)
    XCTAssertTrue(
      field.convert(field.bounds, to: nil).contains(header),
      "header=\(header) field=\(field.convert(field.bounds, to: nil)) offset=\(offset) -> \(scroll.offset)"
    )
    try checkPointer(.iBeam, at: header, in: doc)
    scroll.move(offset)
    try await settle(w)
    try checkPointer(.pointingHand, at: header, in: doc)
    store.permission = "readonly"
    try await settle(w)
    try checkPointer(.arrow, at: restart, in: doc)
  }

  func testTranscriptQuestionUsesHandOnlyOverActions() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
    let w = window(store)
    defer { w.close() }
    w.orderFront(nil)
    try await settle(w)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(w.contentView)))
    let doc = try XCTUnwrap(scroll.documentView as? TranscriptView)
    let card = try XCTUnwrap(doc.subviews.first { $0 is CardHostingView })
    let choice = try XCTUnwrap(
      descendants(NSButton.self, in: card).first { $0.title.contains("7 天") })
    let option = choice.convert(choice.bounds, to: nil)
    try checkPointer(.pointingHand, at: .init(x: option.midX, y: option.midY), in: doc)
    let frame = card.convert(card.bounds, to: nil)
    try checkPointer(.arrow, at: .init(x: frame.minX + 2, y: frame.maxY - 3), in: doc)
  }
}
