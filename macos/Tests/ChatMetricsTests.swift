import SwiftUI
import XCTest

@testable import BLSWork

@MainActor final class ChatMetricsTests: XCTestCase {
  func testMeasuredComposerHeights() {
    let chat = WorkChatMetrics(width: 1440, height: 820, welcome: false)
    let intro = WorkChatMetrics(width: 1440, height: 820, welcome: true)
    XCTAssertEqual(chat.column, 864)
    XCTAssertEqual(intro.column, 840)
    XCTAssertEqual(intro.bottom, 28)
    XCTAssertEqual(chat.bottom, 14)
    // The outer GroupBox adds its own system-dependent insets.
    func content(_ rows: Int, _ metrics: WorkChatMetrics) -> CGFloat {
      let draft = Array(repeating: "核对服务", count: rows).joined(separator: "\n")
      return MessageInput.height(
        draft, at: metrics.column - 2 * WorkChatMetrics.editorInset, welcome: metrics.welcome,
        maxRows: metrics.maxRows)
        + WorkChatMetrics.editorInset * 2 + WorkChatMetrics.toolbar + WorkChatMetrics.toolGap
    }
    for (rows, height) in [
      (0, 92), (1, 92), (2, 92), (3, 114), (6, 180), (8, 224), (9, 246), (14, 290),
    ] {
      XCTAssertEqual(content(rows, chat), CGFloat(height))
    }
    XCTAssertEqual(content(0, intro), 70)
    XCTAssertEqual(content(8, intro), 180)
    XCTAssertEqual(
      MessageInput.height("1\n2\n", at: 838, welcome: false, maxRows: chat.maxRows), 66)
    let narrow = WorkChatMetrics(width: 920, height: 600, welcome: false)
    XCTAssertEqual(content(12, narrow), 224)
    XCTAssertEqual(narrow.gutter, 16)
    XCTAssertEqual(
      MessageInput.height(
        String(repeating: "对比一下输入框的文字、字号和间距。", count: 6), at: 622, welcome: false, maxRows: 8), 66)
    XCTAssertEqual(WorkChatMetrics(width: 1920, height: 1400, welcome: false).maxRows, 16)
  }
  func testTranscriptTypographyPreservesCopyAndCode() throws {
    let rendered = ReplyText(size: 14, width: 864).render("正文 hello 42\n\n`let x = 1`")
    XCTAssertEqual(rendered.string, "正文 hello 42\nlet x = 1\n")
    XCTAssertNil(rendered.attribute(.kern, at: 0, effectiveRange: nil))
    XCTAssertNil(rendered.attribute(.kern, at: 2, effectiveRange: nil))
    let code = (rendered.string as NSString).range(of: "let x").location
    XCTAssertNil(rendered.attribute(.kern, at: code, effectiveRange: nil))
    let style = try XCTUnwrap(
      rendered.attribute(.paragraphStyle, at: code, effectiveRange: nil) as? NSParagraphStyle)
    XCTAssertEqual(style.minimumLineHeight, 28)
    XCTAssertEqual(style.headIndent, 13.824, accuracy: 0.01)
    XCTAssertEqual(style.paragraphSpacingBefore, 16.1, accuracy: 0.01)
    let font = NSFont.systemFont(ofSize: 14)
    for prompt in ["a\nb\nc\nd", String(repeating: "🙂", count: 61)] {
      let style = PromptPreview.style(prompt, width: 800, font: font)
      let block = try XCTUnwrap(style.textBlocks.first)
      XCTAssertGreaterThan(block.width(for: .margin, edge: .minX), 100)
    }
  }

  func testSystemColorsAdaptToWindowAppearance() throws {
    XCTAssertEqual(MessageInput.font, NSFont.preferredFont(forTextStyle: .body))
    for name in [
      NSAppearance.Name.aqua, .darkAqua, .accessibilityHighContrastAqua,
      .accessibilityHighContrastDarkAqua,
    ] {
      let appearance = try XCTUnwrap(NSAppearance(named: name))
      appearance.performAsCurrentDrawingAppearance {
        XCTAssertEqual(
          WorkChatColor.canvas.usingColorSpace(.sRGB),
          NSColor.textBackgroundColor.usingColorSpace(.sRGB))
        XCTAssertEqual(
          WorkChatColor.body.usingColorSpace(.sRGB), NSColor.textColor.usingColorSpace(.sRGB))
        XCTAssertEqual(
          WorkChatColor.muted.usingColorSpace(.sRGB),
          NSColor.secondaryLabelColor.usingColorSpace(.sRGB))
      }
    }
  }
  func testBudgetMatchesDisplayedModelCapability() {
    let options = ContextBudget.options([8192, 65536, 1_048_576, 1_200_000, 65536, 16384])
    XCTAssertEqual(options, [16384, 65536, 1_048_576])
    XCTAssertEqual(ContextBudget.match(1_200_000, in: options), 1_048_576)
    XCTAssertNil(ContextBudget.match(131072, in: options))
    let usage: JSON = .object([
      "used": 100, "budget": 1000, "report": .object(["beforeTokens": 920, "afterTokens": 100]),
      "breakdown": .object(["history": 100]),
    ])
    XCTAssertEqual(ContextReading(usage).percent, "92%")
    XCTAssertEqual(ContextReading(usage).parts.last?.count, 820)
    var compact = usage.object
    compact["compaction"] = .object(["count": 1])
    XCTAssertEqual(ContextReading(.object(compact)).percent, "10%")
    XCTAssertEqual(ContextReading(.object(["used": 1, "budget": 200])).percent, "<1%")
    XCTAssertEqual(ContextReading(.null).summary, "暂无上下文用量")
  }
  func testClearPreservesDraftAndPausedQueueAcrossRestart() async throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let store = Workspace()
    await store.open(at: directory)
    let entry = QueuedMessage(text: "下一条", policyKey: "saved")
    let row = ExtremeWorkspace(
      title: "本地", serverId: "isolation", turns: [Turn(prompt: "旧消息", status: "running")],
      draft: "未发送",
      draftContext: RequestContext(
        scope: .only, references: [TextReference(kind: "引用文本", text: "旧消息")]), outbox: [entry])
    store.chats = [row]
    store.selected = row.id
    store.clearConversation(row.id)
    XCTAssertEqual(store.chat?.turns.count, 1)
    store.chats[0].turns[0].status = "success"
    store.autoQueue.insert(row.id)
    store.clearConversation(row.id)
    XCTAssertFalse(store.autoQueue.contains(row.id))
    await store.shutdown()
    let reopened = Workspace()
    await reopened.open(at: directory)
    XCTAssertEqual(reopened.chat?.turns.count, 0)
    XCTAssertEqual(reopened.draft, "未发送")
    XCTAssertEqual(reopened.chat?.context.scope, .only)
    XCTAssertEqual(reopened.chat?.context.references.count, 0)
    XCTAssertEqual(reopened.chat?.queue.first?.text, "下一条")
    XCTAssertFalse(reopened.autoQueue.contains(row.id))
    await reopened.shutdown()
  }

  func testPromptBubbleWidthsFollowContentAndViewport() throws {
    let font = NSFont.systemFont(ofSize: 14)
    for width: CGFloat in [280, 520, 864] {
      func bubble(_ text: String) throws -> CGFloat {
        let style = PromptPreview.style(text, width: width, font: font)
        let block = try XCTUnwrap(style.textBlocks.first)
        XCTAssertNotNil(block.backgroundColor)
        return width - block.width(for: .margin, edge: .minX)
      }
      let short = try bubble("你好")
      XCTAssertLessThan(short, width / 2)
      XCTAssertEqual(try bubble("你好\n你好\n你好\n你好"), short, accuracy: 1)
      let long = try bubble(String(repeating: "查看任务执行结果", count: 50))
      XCTAssertLessThan(long, width)
      XCTAssertLessThanOrEqual(long, 640)
      XCTAssertGreaterThan(long, width * 0.65)
    }
  }

  func testNativeRadioAndCheckboxDraftRules() throws {
    var draft = QuestionDraft(questionID: "q")
    draft.choose("prod", multiple: false)
    draft.choose("test", multiple: false)
    XCTAssertEqual(draft.selected, ["test"])
    draft.choose(nil, multiple: false)
    XCTAssertFalse(draft.complete)
    XCTAssertTrue(draft.selected.isEmpty)
    draft.custom = "  预发布  "
    XCTAssertEqual(draft.answer, "预发布")
    draft.choose("test", multiple: true)
    draft.choose("prod", multiple: true)
    XCTAssertEqual(draft.selected, ["test", "prod"])
    let restored = try JSONDecoder().decode(QuestionDraft.self, from: JSONEncoder().encode(draft))
    XCTAssertEqual(restored, draft)
    draft.choose(nil, multiple: true)
    XCTAssertEqual(draft.answer, "")
    XCTAssertTrue(draft.complete)
    draft.choose("prod", multiple: true)
    XCTAssertEqual(draft.selected, ["test"])
  }

  func testImmediateReturnUsesLatestTextAndRejectsStaleEditor() throws {
    let store = Workspace()
    let row = ExtremeWorkspace(
      title: "测试",
      serverId: "srv",
      turns: [Turn(prompt: "检查", status: "running")]
    )
    store.sessions["srv"] = "test-session"
    store.providers = [
      Provider(id: "test", name: "测试", model: "sample", base_url: "https://example.invalid",
               enabled: true, is_default: true, model_ids: ["sample"], catalog_fetched_at: nil)
    ]
    store.chats = [row]
    store.chats[0].queueWhileBusy = true
    store.selected = row.id
    defer {
      store.chats = []
      store.selected = ""
    }
    let editor = Composer(
      store: store, row: row, metrics: WorkChatMetrics(width: 1440, height: 820, welcome: false))
    store.draft = "补充内容"
    editor.send()
    XCTAssertEqual(store.chat?.queue.last?.text, "补充内容")
    XCTAssertTrue(store.draft.isEmpty)
    store.selected = "different"
    store.initialDraft = "另一份草稿"
    editor.send()
    XCTAssertEqual(store.draft, "另一份草稿")
  }
}
