import SwiftUI

struct QuestionDraft: Codable, Equatable, Sendable {
  let questionID: String
  var selected = [String]()
  var custom = ""
  var customActive = false
  var remember = false
  var answer: String { customActive ? custom.trimmingCharacters(in: .whitespacesAndNewlines) : "" }
  var complete: Bool { customActive ? !answer.isEmpty : !selected.isEmpty }
  mutating func choose(_ id: String?, multiple: Bool) {
    guard let id else {
      if !multiple { selected = [] }
      customActive = !multiple || !customActive
      return
    }
    if multiple {
      if let i = selected.firstIndex(of: id) { selected.remove(at: i) } else { selected.append(id) }
    } else {
      selected = [id]
      customActive = false
    }
  }
}

/// Use AppKit controls so VoiceOver, focus, accent color and click behavior
/// follow the user's current system settings.
struct QuestionOption: NSViewRepresentable {
  let title: String
  let multiple: Bool
  let selected: Bool
  let index: Int
  let choose: () -> Void
  @MainActor final class Target: NSObject {
    var activate: () -> Void = {}
    @objc func pressed(_ button: NSButton) { activate() }
  }
  func makeCoordinator() -> Target { Target() }
  func makeNSView(context: Context) -> NSButton {
    let target = context.coordinator
    let action = #selector(Target.pressed(_:))
    let button =
      multiple
      ? NSButton(checkboxWithTitle: title, target: target, action: action)
      : NSButton(radioButtonWithTitle: title, target: target, action: action)
    button.controlSize = .large
    button.setAccessibilityLabel(title)
    button.alignment = .left
    button.cell?.wraps = true
    button.cell?.lineBreakMode = .byWordWrapping
    button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    button.identifier = NSUserInterfaceItemIdentifier("work.answer.\(index)")
    return button
  }
  func updateNSView(_ button: NSButton, context: Context) {
    context.coordinator.activate = choose
    if button.title != title {
      button.title = title
      button.setAccessibilityLabel(title)
    }
    button.state = selected ? .on : .off
    button.isEnabled = context.environment.isEnabled
  }
  func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSButton, context: Context) -> CGSize? {
    guard let w = proposal.width, w.isFinite, w > 30 else { return nil }
    let text = (title as NSString).boundingRect(
      with: NSSize(width: w - 30, height: CGFloat.greatestFiniteMagnitude),
      options: [.usesLineFragmentOrigin, .usesFontLeading],
      attributes: [.font: nsView.font ?? NSFont.preferredFont(forTextStyle: .body)])
    return CGSize(width: w, height: max(30, ceil(text.height) + 6))
  }
}

struct QuestionCard: View {
  let store: Workspace
  let item: JSON
  let taskID: String
  @State private var draft: QuestionDraft
  @FocusState private var editing: Bool
  @FocusState private var focusedOption: Int?
  init(store: Workspace, item: JSON, taskID: String) {
    self.store = store
    self.item = item
    self.taskID = taskID
    let id = item["questionId"].text
    let current = store.chat?.current
    if current?.id == taskID, var saved = current?.questionDraft, saved.questionID == id {
      let valid = Set(item["options"].list.map { $0["id"].text })
      saved.selected.removeAll { !valid.contains($0) }
      if !item["allowCustom"].flag { saved.customActive = false }
      _draft = State(initialValue: saved)
    } else {
      _draft = State(initialValue: QuestionDraft(questionID: id))
    }
  }
  var busy: Bool { store.deciding.contains(taskID) }
  var personal: Bool {
    item["question"].text.range(
      of: "回复语言|回复风格|个人偏好|个人习惯|表达风格|response language|personal preference|response style",
      options: [.regularExpression, .caseInsensitive]) != nil
  }
  var multiple: Bool { item["kind"] == "multi" }
  var options: [JSON] { item["options"].list }
  var count: Int { options.count + (item["allowCustom"].flag ? 1 : 0) }
  var canSubmit: Bool {
    !busy && !item.expired(at: .now) && draft.complete && store.chat?.current?.id == taskID
      && store.snapshot?.pendingQuestion?["questionId"] == item["questionId"]
  }
  func submit() {
    guard canSubmit else { return }
    store.decide(
      "answer",
      [
        "questionId": item["questionId"], "selected": .array(draft.selected.map(JSON.string)),
        "custom": draft.answer.isEmpty ? .null : .string(draft.answer),
      ], remember: draft.remember && personal && !draft.customActive)
  }
  func choose(_ i: Int) {
    guard !busy, !item.expired(at: .now), (0..<count).contains(i) else { return }
    let other = i == options.count
    draft.choose(other ? nil : options[i]["id"].text, multiple: multiple)
    if other && draft.customActive {
      focusedOption = nil
      editing = true
    } else {
      editing = false
      focusedOption = i
    }
  }
  var body: some View {
    TimelineView(.periodic(from: .now, by: 1)) { now in
      let expired = item.expired(at: now.date)
      GroupBox {
        VStack(alignment: .leading, spacing: 12) {
          HStack {
            Text(busy ? "提交中…" : expired ? "已过期" : multiple ? "多选 · 需要你决定" : "单选 · 需要你决定")
            Spacer()
            if !options.isEmpty && !busy && !expired { Text("按 1–\(min(9,options.count)) 快选") }
          }.font(.callout).foregroundStyle(.primary)
          Text(item["question"].text).font(.title3.weight(.semibold)).fixedSize(
            horizontal: false, vertical: true
          ).textSelection(.enabled)
          Group {
            if count > 6 {
              ScrollViewReader { proxy in
                ScrollView { rows }.onChange(of: focusedOption) { _, i in
                  if let i { proxy.scrollTo(i) }
                }
                .onChange(of: draft.customActive) { _, chosen in
                  if chosen { proxy.scrollTo(count - 1, anchor: .bottom) }
                }
              }.frame(height: 240)
            } else {
              rows
            }
          }.disabled(busy || expired)
          if !UserDefaults.standard.bool(forKey: "work.memoryOff") && personal
            && !draft.customActive
          {
            Toggle("保存为全局偏好", isOn: $draft.remember).toggleStyle(.checkbox).disabled(
              busy || expired)
          }
          Divider()
          HStack(spacing: 12) {
            Text("回答后 AI 会继续当前任务").foregroundStyle(.primary).font(.callout).fixedSize(
              horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button {
              submit()
            } label: {
              Text(busy ? "提交中…" : store.cardFailures[taskID] == nil ? "完成" : "重试").frame(
                minWidth: 48)
            }.controlSize(.large).buttonStyle(.borderedProminent).workActionCursor().disabled(!canSubmit || expired)
              .help("提交回答  ⌘↩").fixedSize()
          }
        }.padding(6).frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .onChange(of: draft) { _, new in
      guard let row = store.chat, row.current?.id == taskID,
        store.snapshot?.pendingQuestion?["questionId"] == item["questionId"]
      else { return }
      store.edit(row.id) { chat in
        guard let i = chat.turns.indices.last, chat.turns[i].id == taskID else { return }
        chat.turns[i].questionDraft = new
      }
    }
    .background(
      DecisionKeys { action in
        guard !busy, !editing, !store.inputFocused, !item.expired(at: .now) else { return false }
        switch action {
        case .choice(let n):
          guard n < options.count else { return false }
          choose(n)
        case .submit:
          guard canSubmit else { return false }
          submit()
        case .escape:
          focusedOption = nil
          store.focusInput()
        case .move(let delta):
          guard count > 0 else { return false }
          focusedOption = focusedOption.map { ($0 + count + delta) % count } ?? 0
        }
        return true
      })
  }
  var rows: some View {
    VStack(alignment: .leading, spacing: 4) {
      ForEach(0..<count, id: \.self) { i in
        let other = i == options.count
        let title = other ? "自定义回答" : options[i]["label"].text
        VStack(alignment: .leading, spacing: 6) {
          HStack(spacing: 12) {
            QuestionOption(
              title: title, multiple: multiple,
              selected: other ? draft.customActive : draft.selected.contains(options[i]["id"].text),
              index: i
            ) { choose(i) }
            .controlSize(.large).workActionCursor().focused($focusedOption, equals: i)
            if !other && i < 9 {
              Button {
                choose(i)
              } label: {
                Text("\(i+1)")
                  .font(.caption.monospacedDigit().weight(.medium))
                  .foregroundStyle(.secondary)
                  .frame(minWidth: 24, minHeight: 24)
              }
              .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 6, fillOpacity: 0.05, hoverFillOpacity: 0.10))
              .accessibilityHidden(true)
            }
          }
          if other && draft.customActive {
            TextField("请输入具体内容…", text: $draft.custom)
              .textFieldStyle(.roundedBorder).multilineTextAlignment(.leading).controlSize(.large).font(.body)
              .focused($editing).accessibilityLabel("自定义回答内容")
              .onAppear { editing = true }
              .onSubmit { submit() }
              .onExitCommand {
                editing = false
                store.focusInput()
              }
              .padding(.leading, 22).padding(.trailing, 4).padding(.bottom, 4)
            if !draft.custom.isEmpty && draft.answer.isEmpty {
              Text("请输入有效内容").font(.callout).foregroundStyle(.orange).padding(.leading, 22)
            }
          }
        }.id(i)
      }
    }
  }
}
