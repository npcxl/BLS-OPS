import SwiftUI

struct CardHeader: View {
  let label: String
  let symbol: String
  let deadline: Int64
  let busy: Bool
  var body: some View {
    HStack {
      Label(label, systemImage: symbol).font(.headline)
      Spacer()
      if busy {
        ProgressView().controlSize(.small)
      } else if deadline <= 0 {
        Text("不超时").font(.caption).foregroundStyle(.secondary)
      } else {
        let left = max(0, Int(ceil(Double(deadline) / 1000 - Date.now.timeIntervalSince1970)))
        Text(left == 0 ? "已过期" : String(format: "剩余 %02d:%02d", left / 60, left % 60))
          .font(.caption.monospacedDigit()).foregroundStyle(
            left < 60 ? Color.red : Color.secondary)
      }
    }
  }
}
extension JSON {
  var deadline: Int64 { Int64(self["deadline"].text) ?? 0 }
  func expired(at date: Date) -> Bool {
    deadline > 0 && date.timeIntervalSince1970 * 1000 >= Double(deadline)
  }
}
struct AgentApprovalCard: View {
  let store: Workspace
  let item: JSON
  @FocusState private var focused: Bool?
  // With full keyboard access turned off, macOS may leave an action
  // button unfocused. Keep the user's explicit choice independent of focus.
  @State private var keyboardChoice: Bool?
  @State private var fallback = Int64(Date().timeIntervalSince1970 * 1000) + 300000
  var deadline: Int64 { item["deadline"] == .null ? fallback : item.deadline }
  var dangerous: Bool {
    ["danger", "dangerous", "destructive", "delete"].contains(item["risk"].text)
  }
  @State private var confirmation = ""
  @State private var analyze = false
  var databaseDelete: Bool { item["tool"] == "database" && item["risk"] == "delete" }
  var missingConfirmation: Bool {
    databaseDelete && (confirmation.isEmpty || confirmation != item["target"].text)
  }
  func select(_ value: Bool) {
    keyboardChoice = value
    focused = value
  }
  func submit(_ value: Bool) {
    guard !busy, deadline == 0 || Double(deadline) > Date.now.timeIntervalSince1970 * 1000 else {
      return
    }
    guard !value || !missingConfirmation else { return }
    var args: Args = ["callId": item["callId"], "allow": .bool(value)]
    if databaseDelete { args["deleteConfirmation"] = .string(confirmation) }
    if item["canContinue"].flag { args["analyze"] = .bool(analyze) }
    store.decide("approve", args)
  }
  func action(_ value: Bool) -> some View {
    Button(value ? "允许本次" : "拒绝执行") { submit(value) }
      .disabled(value && missingConfirmation)
      .focused($focused, equals: value)
      .keyboardShortcut(
        keyboardChoice == value && !store.inputFocused
          ? KeyboardShortcut(.return, modifiers: .command) : nil
      )
      .onKeyPress(.leftArrow) {
        select(false)
        return .handled
      }
      .onKeyPress(.rightArrow) {
        select(true)
        return .handled
      }
      .onKeyPress(.escape) {
        focused = nil
        keyboardChoice = nil
        store.focusInput()
        return .handled
      }
  }
  @State private var details = false
  @State private var diff = false
  @State private var copied = false
  var busy: Bool { store.deciding.contains(store.chat?.current?.id ?? "") }
  var risk: String {
    [
      "write": "写入", "danger": "高风险", "dangerous": "高风险", "destructive": "危险操作", "read": "读取",
      "delete": "删除",
    ][item["risk"].text] ?? item["risk"].text
  }
  var body: some View {
    TimelineView(.periodic(from: .now, by: 1)) { time in
      GroupBox {
        VStack(alignment: .leading, spacing: 9) {
          CardHeader(
            label: "需要审批 · " + risk, symbol: "hand.raised.fill", deadline: deadline, busy: busy
          ).foregroundStyle(dangerous ? Color.red : Color.orange)
          Text(item["summary"].text.isEmpty ? item["tool"].text : item["summary"].text).fontWeight(
            .medium
          ).lineLimit(2)
          if !item["impact"].text.isEmpty {
            Text(item["impact"].text).font(.callout).foregroundStyle(.secondary).lineLimit(2)
          }
          HStack {
            Text(item["path"].text.isEmpty ? item["cwd"].text : item["path"].text).lineLimit(1)
              .truncationMode(.middle).textSelection(.enabled)
            Spacer()
            Button(copied ? "已复制" : "复制命令") {
              copyText(item["command"].text)
              copied = true
            }
            if !item["changeId"].text.isEmpty { Button("查看变更") { diff = true } }
            Button(details ? "收起" : "完整命令与备份") { details.toggle() }
          }.font(.caption).buttonStyle(.link)
          ScrollView {
            VStack(alignment: .leading, spacing: 6) {
              Text(item["command"].text).font(.body.monospaced()).lineLimit(
                details || dangerous || item["tool"] == "database" ? nil : 3)
              if details {
                ForEach(
                  ["target", "cwd", "backupPath", "rollback", "script", "impact"], id: \.self
                ) {
                  key in
                  if !item[key].text.isEmpty {
                    Text(
                      ([
                        "target": "目标", "cwd": "目录", "backupPath": "备份", "rollback": "回滚",
                        "script": "执行脚本", "impact": "影响",
                      ][key] ?? key) + "   " + item[key].text
                    ).font(.caption.monospaced())
                  }
                }
              }
            }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled).padding(7)
          }.frame(height: details ? 121 : 58).background(
            .quaternary.opacity(0.55), in: RoundedRectangle(cornerRadius: 6))
          if databaseDelete {
            TextField("输入连接名称「" + item["target"].text + "」确认删除", text: $confirmation)
              .textFieldStyle(.roundedBorder)
          }
          if item["canContinue"].flag {
            Toggle("将列名和最多 10 行结果发给模型继续分析", isOn: $analyze).font(.callout)
          }
          HStack(spacing: 9) {
            ForEach(0..<2, id: \.self) { i in
              Button {
                select(i == 1)
              } label: {
                Text(i == 0 ? "1 拒绝" : "2 允许").font(.caption.monospacedDigit())
              }.buttonStyle(.bordered).controlSize(.small)
                .help(i == 0 ? "选择拒绝，⌘↩ 提交" : "选择允许，⌘↩ 提交")
                .keyboardShortcut(
                  !store.inputFocused && !databaseDelete
                    ? KeyboardShortcut(i == 0 ? "1" : "2", modifiers: []) : nil)
            }
            if let choice = keyboardChoice {
              Text(choice ? "⌘ ↩ 允许本次" : "⌘ ↩ 拒绝执行").font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            action(false)
            action(true).buttonStyle(.borderedProminent).tint(dangerous ? .red : .accentColor)
          }.disabled(
            busy || (deadline > 0 && Double(deadline) <= time.date.timeIntervalSince1970 * 1000))
        }.padding(8)
      }
    }.padding(.horizontal, 18)
      .onChange(of: store.inputFocused) { _, editing in if editing { keyboardChoice = nil } }
      .onChange(of: focused) { _, value in if let value { keyboardChoice = value } }
      .sheet(isPresented: $diff) { ApprovalDiff(store: store, item: item) }
  }
}

struct ApprovalDiff: View {
  let store: Workspace
  let item: JSON
  @Environment(\.dismiss) var dismiss
  @State private var lines = [JSON]()
  @State private var issue = ""
  var body: some View {
    VStack(alignment: .leading) {
      HStack {
        Text(item["path"].text).font(.headline)
        Spacer()
        Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
      }
      Divider()
      ScrollView([.horizontal, .vertical]) {
        VStack(alignment: .leading, spacing: 3) {
          if !issue.isEmpty { Text(issue) }
          ForEach(lines.indices, id: \.self) { i in
            let k = lines[i]["kind"].text
            Text((k == "add" ? "+ " : k == "del" ? "− " : "  ") + lines[i]["text"].text)
              .foregroundStyle(k == "add" ? Color.green : k == "del" ? Color.red : Color.primary)
          }
        }.font(.body.monospaced()).textSelection(.enabled)
      }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }.padding(18).frame(width: 570, height: 350).task {
      if store.isDemo {
        lines =
          [
            .object(["kind": "del", "text": "weekly"]),
            .object(["kind": "del", "text": "rotate 4"]),
          ]
          + item["command"].text.components(separatedBy: "\n").map {
            .object(["kind": "add", "text": .string($0)])
          }
        return
      }
      do {
        let detail = try await store.runtime.call(
          "agent_file_change_detail", ["changeId": item["changeId"]])
        lines = detail["diff"]["hunks"].list.flatMap { $0["lines"].list }
        issue = detail["limits"].list.map(\.text).joined(separator: "\n")
        if issue.isEmpty && lines.isEmpty { issue = "暂无可预览的变更" }
      } catch { issue = error.localizedDescription }
    }
  }
}

struct QuestionCard: View {
  let store: Workspace
  let item: JSON
  @State private var selection = Set<String>()
  @State private var custom = ""
  @State private var remember = false
  @FocusState private var editing: Bool
  @FocusState private var focusedOption: Int?
  var busy: Bool { store.deciding.contains(store.chat?.current?.id ?? "") }
  let taskID: String
  var key: String { taskID + "/" + item["questionId"].text }
  var personal: Bool {
    item["question"].text.range(
      of: "回复语言|回复风格|个人偏好|个人习惯|表达风格|response language|personal preference|response style",
      options: [.regularExpression, .caseInsensitive]) != nil
  }
  var multi: Bool { item["kind"] == "multi" }
  var clean: String { custom.trimmingCharacters(in: .whitespacesAndNewlines) }
  var body: some View {
    TimelineView(.periodic(from: .now, by: 1)) { time in
      GroupBox {
        VStack(alignment: .leading, spacing: 9) {
          CardHeader(
            label: multi ? "需要你选择 · 可多选" : "需要你确认", symbol: "questionmark.bubble",
            deadline: item.deadline, busy: busy)
          Text(item["question"].text).font(.system(size: 14, weight: .medium)).textSelection(
            .enabled)
          if !item["options"].list.isEmpty {
            ScrollView {
              VStack(spacing: 3) {
                ForEach(Array(item["options"].list.enumerated()), id: \.offset) { i, opt in
                  option(opt, i)
                }
              }
            }.frame(height: min(124, CGFloat(item["options"].list.count) * 31))
          }
          if item["allowCustom"].flag {
            TextField("其他回答…", text: $custom).focused($editing).onChange(of: custom) { _, v in
              if !v.isEmpty && !multi { selection = [] }
            }
          }
          HStack {
            if !store.isDemo && personal && clean.isEmpty {
              Toggle("保存为全局偏好", isOn: $remember).toggleStyle(.checkbox).font(.caption)
            }
            Spacer()
            Text("⌘ ↩").font(.caption).foregroundStyle(.secondary)
            Button("提交回答") {
              store.decide(
                "answer",
                [
                  "questionId": item["questionId"], "selected": .array(selection.map(JSON.string)),
                  "custom": clean.isEmpty ? .null : .string(clean),
                ], remember: remember && personal && clean.isEmpty)
            }.keyboardShortcut(
              store.inputFocused ? nil : KeyboardShortcut(.return, modifiers: .command)
            ).buttonStyle(.borderedProminent)
              .disabled((selection.isEmpty && clean.isEmpty) || busy || item.expired(at: time.date))
          }
        }.padding(8)
      }
    }.padding(.horizontal, 18)
      .onAppear {
        if let previous = store.answerDrafts[key] {
          selection = previous.0
          custom = previous.1
          remember = previous.2
        }
        if item["options"].list.isEmpty && item["allowCustom"].flag { editing = true }
      }
      .onDisappear {
        if store.snapshots[taskID]?.pendingQuestion?["questionId"] == item["questionId"] {
          store.answerDrafts[key] = (selection, custom, remember)
        } else {
          store.answerDrafts[key] = nil
        }
      }
  }
  func option(_ opt: JSON, _ i: Int) -> some View {
    let key = opt["id"].text
    let chosen = selection.contains(key)
    return Button {
      if multi {
        if chosen { selection.remove(key) } else { selection.insert(key) }
      } else {
        selection = [key]
        custom = ""
      }
      editing = false
    } label: {
      HStack {
        Text("\(i+1)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        Text(opt["label"].text).lineLimit(1)
        Spacer()
        Image(
          systemName: multi
            ? (chosen ? "checkmark.square.fill" : "square")
            : (chosen ? "checkmark.circle.fill" : "circle")
        )
        .foregroundStyle(chosen ? Color.accentColor : Color.secondary)
      }.padding(.horizontal, 9).frame(height: 28)
        .background(
          chosen ? Color.accentColor.opacity(0.11) : Color.primary.opacity(0.036),
          in: RoundedRectangle(cornerRadius: 6)
        )
        .contentShape(Rectangle())
    }.buttonStyle(.plain).help(opt["label"].text)
      .focusable().focused($focusedOption, equals: i)
      .accessibilityAddTraits(chosen ? .isSelected : [])
      .onKeyPress(.upArrow) {
        focusedOption = (i + item["options"].list.count - 1) % item["options"].list.count
        return .handled
      }
      .onKeyPress(.downArrow) {
        focusedOption = (i + 1) % item["options"].list.count
        return .handled
      }
      .onKeyPress(.escape) {
        focusedOption = nil
        store.focusInput()
        return .handled
      }
      .keyboardShortcut(
        i < 9 && !editing && !store.inputFocused
          ? KeyboardShortcut(KeyEquivalent(Character(String(i + 1))), modifiers: []) : nil)
  }
}
