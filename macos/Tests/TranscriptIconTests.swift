import SwiftUI
import XCTest

@testable import BLSWork

extension TranscriptTests {
  private func iconTurn() -> Turn {
    Turn(
      prompt: "查看所有 Docker 容器", answer: "容器状态和端口映射已在服务卡片中展示。本次仅查询，未修改任何容器或配置。",
      status: "success",
      steps: [
        .object([
          "index": 1, "state": "success", "summary": "核对容器状态和端口映射",
          "risk": "read", "tool": "run_shell", "command": "docker ps -a",
          "stdout": "order-api  Up 4 days  127.0.0.1:8099 → 8099/tcp",
        ])
      ],
      plan: .object(["steps": .array([.object(["state": "done", "title": "查看容器状态"])])]),
      outcome: .object(["level": "verified", "reason": "结论来自只读命令的真实输出。"]),
      model: "gpt-5.4", reasoning: "核对运行状态与端口。", thinkingMs: 2100,
      started: 1_700_000_000_000, finished: 1_700_000_006_000,
      notes: [TurnNote(kind: "approve", title: "已允许本次操作", detail: "仅查看容器状态。")])
  }

  func testTranscriptIconGeometryAcrossSizes() throws {
    _ = NSApplication.shared
    var turn = iconTurn()
    var step = turn.steps[0].object
    step["summary"] = .string(String(repeating: "核对容器状态和端口映射", count: 8))
    turn.steps[0] = .object(step)
    let view = TranscriptView(frame: NSRect(x: 0, y: 0, width: 840, height: 1400))
    let co = Transcript.Coordinator()
    co.view = view
    co.turns = [turn]
    let storage = try XCTUnwrap(view.textStorage)
    let manager = try XCTUnwrap(view.layoutManager)
    let container = try XCTUnwrap(view.textContainer)
    container.widthTracksTextView = false
    func point(_ index: Int) -> NSPoint {
      let glyph = manager.glyphIndexForCharacter(at: index)
      let line = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
      let offset = manager.location(forGlyphAt: glyph)
      return NSPoint(x: line.minX + offset.x, y: line.minY + offset.y)
    }
    func location(_ text: String) throws -> Int {
      let r = (storage.string as NSString).range(of: text)
      return try XCTUnwrap(r.location == NSNotFound ? nil : r.location, text)
    }
    func disclosures() -> [String: Int] {
      var keys: [String: Int] = [:]
      storage.enumerateAttribute(.workDisclosure, in: NSRange(location: 0, length: storage.length))
      {
        marker, range, _ in
        guard marker != nil else { return }
        let i = range.location
        if let key = storage.attribute(.link, at: i, effectiveRange: nil) as? String {
          keys[key] = i
        }
      }
      return keys
    }
    for width: CGFloat in [348, 760] {
      for size: CGFloat in [12, 14, 18] {
        co.size = size
        co.columnWidth = width
        co.expanded = []
        co.render(force: true)
        manager.ensureLayout(for: container)
        let closed = disclosures()
        XCTAssertGreaterThanOrEqual(closed.count, 5)
        let plan = try XCTUnwrap(closed["work:step-plan-" + turn.id])
        view.highlightDisclosure(at: try location("执行计划"))
        XCTAssertNotNil(
          manager.temporaryAttribute(.foregroundColor, atCharacterIndex: plan, effectiveRange: nil))
        view.highlightDisclosure(at: try location("查看详情"))
        XCTAssertNil(
          manager.temporaryAttribute(.foregroundColor, atCharacterIndex: plan, effectiveRange: nil))
        let heading = "结论已通过实测核验"
        let titleX = point(try location(heading)).x
        var anchors: [String: CGFloat] = [:]
        for (key, index) in closed {
          XCTAssertEqual(
            storage.attribute(.workDisclosure, at: index, effectiveRange: nil) as? String,
            "chevron.right")
          anchors[key] = point(index).x
        }
        co.expanded = Set(closed.keys)
        co.render(force: true)
        manager.ensureLayout(for: container)
        let open = disclosures()
        let nested = try XCTUnwrap(open[turn.stepKey(0)])
        let glyph = manager.glyphIndexForCharacter(at: nested)
        let clipped = manager.truncatedGlyphRange(inLineFragmentForGlyphAt: glyph)
        XCTAssertFalse(NSLocationInRange(glyph, clipped))
        XCTAssertLessThan(point(nested).x + TranscriptMetrics.arrowWidth, width)
        for key in closed.keys {
          let i = try XCTUnwrap(open[key])
          XCTAssertEqual(
            storage.attribute(.workDisclosure, at: i, effectiveRange: nil) as? String,
            "chevron.down")
          let icon = try XCTUnwrap(
            storage.attribute(.attachment, at: i, effectiveRange: nil) as? NSTextAttachment)
          let font = try XCTUnwrap(storage.attribute(.font, at: i, effectiveRange: nil) as? NSFont)
          XCTAssertEqual(icon.bounds.midY, font.capHeight / 2, accuracy: 0.1)
          // An attachment's glyph origin is its bottom edge, not a text baseline.
          let center = point(i).y - icon.bounds.height / 2
          XCTAssertEqual(center, point(i - 1).y - font.capHeight / 2, accuracy: 1, key)
          XCTAssertLessThan(point(i).x + icon.bounds.width, width + container.lineFragmentPadding)
          if key.contains("result-") || key.contains("plan-") || key.contains("note-") {
            XCTAssertEqual(point(i).x, try XCTUnwrap(anchors[key]), accuracy: 1, key)
          }
        }
        for text in [heading, "结论来自", "最近检查", "查看依据", "核对运行状态", "仅查看容器", "已完成  ·  查看容器"] {
          XCTAssertEqual(point(try location(text)).x, titleX, accuracy: 1, text)
        }
      }
    }
  }

  func testTranscriptActionAlignmentInLightAndDark() async throws {
    let store = Workspace()
    let turn = iconTurn()
    let old = Turn(
      prompt: "当前连接是否正常？", answer: "连接正常。", status: "success",
      outcome: .object(["level": "verified", "reason": "已连接。"]))
    let turns = [old, turn]
    store.expandedRows[store.selected] = ["work:step-result-" + turn.id]
    for dark in [false, true] {
      let host = NSHostingView(
        rootView:
          Transcript(turns: turns, store: store, focus: nil, columnWidth: 676, margin: 26)
          .background(Color(nsColor: .textBackgroundColor))
          .environment(\.colorScheme, dark ? .dark : .light))
      let w = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 728, height: 740),
        styleMask: [.titled], backing: .buffered, defer: false)
      w.isReleasedWhenClosed = false
      w.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
      w.contentView = host
      defer { w.close() }
      w.orderFront(nil)
      try await settle(w)
      let scroll = try XCTUnwrap(findScroll(host))
      let view = try XCTUnwrap(scroll.documentView as? TranscriptView)
      let storage = try XCTUnwrap(view.textStorage)
      let manager = try XCTUnwrap(view.layoutManager)
      let container = try XCTUnwrap(view.textContainer)
      let foot = try XCTUnwrap(view.responseFooters.first)
      XCTAssertEqual(foot.length, 1)
      func rect(_ i: Int) -> NSRect {
        let range = manager.glyphRange(
          forCharacterRange: NSRange(location: i, length: 1), actualCharacterRange: nil)
        return manager.boundingRect(forGlyphRange: range, in: container)
          .offsetBy(dx: view.textContainerOrigin.x, dy: view.textContainerOrigin.y)
      }
      let history = rect(foot.location)
      var actions = [Int]()
      storage.enumerateAttribute(.toolTip, in: NSRange(location: 0, length: storage.length)) {
        value, range, _ in
        guard let title = value as? String,
          title == "复制" || title == "引用" || title.hasPrefix("执行回执")
        else { return }
        actions.append(range.location)
      }
      guard actions.count == 4 else { return XCTFail("历史回执和最新消息操作图标缺失") }
      let copy = actions[1]
      XCTAssertEqual(rect(copy).minX, history.minX, accuracy: 1)
      XCTAssertEqual(rect(actions[3]).minX, rect(actions[0]).minX, accuracy: 1)
      XCTAssertEqual(
        rect(actions[2]).minX - rect(copy).minX, TranscriptMetrics.actionWidth, accuracy: 1)
      let event = try XCTUnwrap(
        NSEvent.mouseEvent(
          with: .mouseMoved,
          location: view.convert(NSPoint(x: history.midX, y: history.midY), to: nil),
          modifierFlags: [], timestamp: 0, windowNumber: w.windowNumber, context: nil,
          eventNumber: 0, clickCount: 0, pressure: 0))
      view.mouseMoved(with: event)
      let bar = try XCTUnwrap(
        view.subviews.compactMap { $0 as? NSStackView }.first { !$0.isHidden })
      XCTAssertEqual(bar.frame.minX, rect(copy).minX, accuracy: 1)
      XCTAssertEqual(bar.frame.maxX, rect(actions[3]).minX, accuracy: 1)
      let receipt = try XCTUnwrap(
        storage.attribute(.attachment, at: actions[0], effectiveRange: nil) as? NSTextAttachment)
      let g = manager.glyphIndexForCharacter(at: actions[0])
      let center =
        manager.lineFragmentRect(forGlyphAt: g, effectiveRange: nil).minY
        + manager.location(forGlyphAt: g).y - receipt.bounds.height / 2
      XCTAssertEqual(bar.frame.midY, center + view.textContainerOrigin.y, accuracy: 1)
      // Sample the real icon against the window background. This also detects
      // symbols cached with the wrong appearance or with alpha applied twice.
      let bounds = rect(copy)
      let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: bounds))
      view.cacheDisplay(in: bounds, to: bitmap)
      var contrast: CGFloat = 0
      for x in 0..<bitmap.pixelsWide {
        for y in 0..<bitmap.pixelsHigh {
          guard let pixel = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else {
            continue
          }
          let ink = dark ? pixel.redComponent : 1 - pixel.redComponent
          contrast = max(contrast, ink * pixel.alphaComponent)
        }
      }
      XCTAssertGreaterThan(contrast, 0.32)
      try save(w, dark ? "IconAlignmentDark" : "IconAlignmentLight")
    }
  }
}
