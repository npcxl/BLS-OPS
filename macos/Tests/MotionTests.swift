import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class MotionTests: XCTestCase {
  func testSamplingAndProximity() {
    XCTAssertEqual(TimelineScale.samples(count: 0, current: nil), [])
    XCTAssertEqual(TimelineScale.samples(count: 4, current: 1), [0, 1, 2, 3])
    let ticks = TimelineScale.samples(count: 5000, current: 1729)
    XCTAssertLessThanOrEqual(ticks.count, 100)
    XCTAssertEqual(ticks.first, 0)
    XCTAssertTrue(ticks.contains(1729))
    XCTAssertEqual(ticks.last, 4999)
    XCTAssertEqual(ticks, Set(ticks).sorted())
    XCTAssertEqual(TimelineScale.strength(distance: 0), 1)
    XCTAssertEqual(TimelineScale.strength(distance: -22), 0.5)
    XCTAssertEqual(TimelineScale.strength(distance: 44), 0)
    XCTAssertLessThan(TimelineScale.edgeSpeed(at: 5, height: 400), 0)
    XCTAssertEqual(TimelineScale.edgeSpeed(at: 200, height: 400), 0)
    XCTAssertGreaterThan(TimelineScale.edgeSpeed(at: 399, height: 400), 0)
  }

  func testPreviewMatchesWork() {
    XCTAssertEqual(TimelineScale.question("  运行状态？\n第二行"), "运行状态？")
    XCTAssertEqual(TimelineScale.answer(Turn(prompt: "问题", status: "running")), "回复中")
    XCTAssertEqual(
      TimelineScale.answer(Turn(prompt: "问题", answer: "**运行**\n```sh\nls\n```\n正常。")),
      "运行 正常。")
  }
}

extension TranscriptTests {
  func testTimelineMotionAndPaging() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
    store.chats[0].turns = (1...5000).map {
      Turn(prompt: "第 \($0) 轮检查", answer: "本轮检查完成。", status: "success")
    }
    let window = window(store)
    defer { window.close() }
    try await settle(window)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(window.contentView)))
    let co = try XCTUnwrap(scroll.transcript)
    let rail = scroll.timeline
    XCTAssertEqual(rail.indices.last, 4999)
    XCTAssertLessThanOrEqual(rail.ticks.count, 100)
    XCTAssertGreaterThan(rail.offset, 0)
    XCTAssertGreaterThan(rail.bounds.width, 360)
    let y = rail.bounds.midY
    let anchor = scroll.offset
    rail.track(.init(x: 60, y: y))
    XCTAssertNil(rail.hitTest(rail.convert(.init(x: 60, y: y), to: scroll)))
    rail.track(.init(x: 10, y: y))
    let hit = try XCTUnwrap(
      rail.hitTest(rail.convert(.init(x: 10, y: y), to: scroll)) as? TimelineTick)
    try await Task.sleep(for: .milliseconds(180))
    XCTAssertEqual(rail.previewIndex, rail.indices[hit.tag])
    XCTAssertGreaterThan(hit.strength, 0.6)
    try save(window, "TimelineHover")
    let edgeOffset = rail.offset
    rail.track(.init(x: 10, y: 6))
    XCTAssertNil(rail.previewIndex)
    rail.advance(1.0 / 60.0)
    XCTAssertLessThan(rail.offset, edgeOffset)
    rail.track(nil)
    XCTAssertNil(rail.previewIndex)
    XCTAssertNil(rail.hitTest(rail.convert(.init(x: 10, y: y), to: scroll)))
    XCTAssertEqual(scroll.offset, anchor, accuracy: 1)
    scroll.selectTurn(at: 0)
    try await settle(window)
    XCTAssertFalse(scroll.pinned)
    XCTAssertEqual(rail.active, 0)
    XCTAssertTrue(co.mountedTurns.indices.contains(0))
    XCTAssertLessThanOrEqual(co.mountedTurns.count, 64)
    XCTAssertTrue(scroll.navigation?.away == true)
    scroll.selectTurn(at: 1729)
    try await settle(window)
    XCTAssertEqual(rail.active, 1729)
    XCTAssertTrue(rail.indices.contains(1729))
    XCTAssertLessThanOrEqual(co.mountedTurns.count, 64)
    scroll.selectTurn(at: 4999)
    try await settle(window)
    XCTAssertTrue(scroll.pinned)
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
    XCTAssertEqual(co.mountedTurns.endIndex, 5000)
    scroll.selectTurn(at: 4991)
    scroll.selectTurn(at: 4972)
    try await Task.sleep(for: .milliseconds(470))
    XCTAssertEqual(rail.active, 4972)
    XCTAssertFalse(scroll.pinned)
  }
}

extension TranscriptTests {
  func testVisibleTimelineClickAndWheelInterruption() async throws {
    let store = Workspace()
    store.ready = true
    seedQuestionDemo(store)
    store.chats[0].turns = (1...24).map {
      Turn(prompt: "核对记录 \($0)", answer: "核验完成。", status: "success")
    }
    let window = window(store)
    defer { window.close() }
    window.orderFront(nil)
    try await settle(window)
    let scroll = try XCTUnwrap(findScroll(try XCTUnwrap(window.contentView)))
    let rail = scroll.timeline
    let tick = try XCTUnwrap(rail.ticks.first)
    let location = tick.convert(NSPoint(x: 10, y: tick.bounds.midY), to: nil)
    let event = try XCTUnwrap(
      NSEvent.mouseEvent(
        with: .mouseMoved, location: location, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0)
    )
    rail.mouseMoved(with: event)
    try await Task.sleep(for: .milliseconds(250))
    let parent = try XCTUnwrap(scroll.superview)
    XCTAssertTrue(scroll.hitTest(parent.convert(location, from: nil)) === tick)
    XCTAssertEqual(rail.previewIndex, 0)
    tick.performClick(nil)
    rail.track(nil)
    try await Task.sleep(for: .milliseconds(75))
    if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      XCTAssertLessThan(scroll.offset, scroll.maxOffset)
      XCTAssertGreaterThan(scroll.offset, 30)
    }
    let eventCG = try XCTUnwrap(
      CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
        wheel1: -44, wheel2: 0, wheel3: 0))
    let beforeWheel = scroll.offset
    scroll.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: eventCG)))
    // AppKit applies precise wheel deltas on the next display update.
    try await Task.sleep(for: .milliseconds(410))
    XCTAssertEqual(scroll.offset, beforeWheel + 44, accuracy: 1)
    XCTAssertFalse(scroll.pinned)
    rail.ticks[1].performClick(nil)
    rail.ticks[9].performClick(nil)
    try await Task.sleep(for: .milliseconds(460))
    XCTAssertEqual(rail.active, 9)
    scroll.navigation?.latest()
    try await Task.sleep(for: .milliseconds(460))
    XCTAssertEqual(scroll.gap, 0, accuracy: 1)
    XCTAssertTrue(scroll.pinned)
    XCTAssertEqual(scroll.navigation?.away, false)
  }
}
