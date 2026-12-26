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
      VStack(alignment: .leading, spacing: 9) {
        HStack(alignment: .top, spacing: 9) {
          Image(systemName: "shield.lefthalf.filled").foregroundStyle(
            dangerous ? Color.red : Color.orange
          )
          .padding(5).background(.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 6)).help(
            risk)
          VStack(alignment: .leading, spacing: 7) {
            HStack {
              Text(item["summary"].text.isEmpty ? item["tool"].text : item["summary"].text)
                .fontWeight(.medium).lineLimit(3).textSelection(.enabled)
              Spacer(minLength: 2)
              ViewThatFits {
                Text(store.displayServer).lineLimit(1).fixedSize()
                EmptyView()
              }.font(.caption).foregroundStyle(.secondary)
              if busy {
                ProgressView().controlSize(.small)
              } else if deadline > 0 {
                let left = max(
                  0, Int(ceil(Double(deadline) / 1000 - time.date.timeIntervalSince1970)))
                Text(left == 0 ? "已过期" : String(format: "剩余 %d:%02d", left / 60, left % 60))
                  .font(.caption.monospacedDigit()).foregroundStyle(
                    left < 60 ? Color.red : .secondary
                  ).fixedSize()
              }
            }
            if !item["impact"].text.isEmpty {
              Text(item["impact"].text).font(.callout).foregroundStyle(.secondary).lineLimit(
                details ? nil : 2)
            }
            if details || dangerous || item["tool"] == "database" {
              ScrollView {
                VStack(alignment: .leading, spacing: 5) {
                  Text(item["command"].text)
                  if details {
                    ForEach(["target", "cwd", "backupPath", "rollback", "script"], id: \.self) {
                      key in
                      if !item[key].text.isEmpty {
                        Text(
                          ([
                            "target": "目标", "cwd": "目录", "backupPath": "备份", "rollback": "回滚",
                            "script": "执行脚本",
                          ][key] ?? key) + "   " + item[key].text)
                      }
                    }
                  }
                }.font(.callout.monospaced()).frame(maxWidth: .infinity, alignment: .leading)
                  .textSelection(.enabled)
              }.padding(7).frame(height: details ? 110 : 64).background(
                Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
            } else {
              let path = item["path"].text
              Text(path.isEmpty ? item["command"].text : path).font(.callout.monospaced())
                .lineLimit(1)
                .truncationMode(.middle).textSelection(.enabled)
                .padding(6).frame(maxWidth: .infinity, alignment: .leading)
                .background(
                  Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 6))
            }
          }
        }.padding(.horizontal, 12).padding(.top, 14)
        if databaseDelete {
          TextField("输入连接名称「" + item["target"].text + "」确认删除", text: $confirmation)
            .textFieldStyle(.roundedBorder)
        }
        if item["canContinue"].flag {
          Toggle("将列名和最多 10 行结果发给模型继续分析", isOn: $analyze).font(.callout)
        }
        Divider()
        ViewThatFits(in: .horizontal) {
          HStack(spacing: 16) {
            detailButtons
            Spacer(minLength: 4)
            answers
          }
          VStack(spacing: 8) {
            HStack {
              detailButtons
              Spacer()
            }
            HStack {
              Spacer()
              answers
            }
          }
        }.font(.callout).buttonStyle(.plain).padding(.horizontal, 15).padding(.bottom, 10)
          .background {
            HStack {
              ForEach(0..<2, id: \.self) { i in
                Button(i == 0 ? "选择拒绝" : "选择允许") { select(i == 1) }
                  .keyboardShortcut(
                    !store.inputFocused && !databaseDelete
                      ? KeyboardShortcut(i == 0 ? "1" : "2", modifiers: []) : nil)
              }
            }.opacity(0).accessibilityHidden(true).allowsHitTesting(false)
          }
          .disabled(busy || (deadline > 0 && item.expired(at: time.date)))
      }.background(Color.primary.opacity(0.026), in: RoundedRectangle(cornerRadius: 13))
        .overlay(
          RoundedRectangle(cornerRadius: 13).strokeBorder(
            Color(nsColor: .separatorColor).opacity(0.55), lineWidth: 0.75))
    }.padding(.leading, 38).padding(.trailing, 26)
      .onChange(of: store.inputFocused) { _, editing in if editing { keyboardChoice = nil } }
      .onChange(of: focused) { _, value in if let value { keyboardChoice = value } }
  }
  @ViewBuilder var detailButtons: some View {
    Button(details ? "收起命令与影响" : "查看命令与影响", systemImage: details ? "chevron.down" : "chevron.right")
    { details.toggle() }
    .foregroundStyle(.secondary).fixedSize()
    if !item["changeId"].text.isEmpty {
      Button("查看变更", systemImage: "doc.text") {
        store.focusedHistory = nil
        store.inspect(.changes)
      }.foregroundStyle(.primary).fixedSize()
    }
    if details {
      Button(copied ? "已复制" : "复制命令", systemImage: copied ? "checkmark" : "doc.on.doc") {
        copyText(item["command"].text)
        copied = true
      }
      .labelStyle(.iconOnly).help("复制命令")
    }
  }
  var answers: some View {
    HStack(spacing: 15) {
      action(false).foregroundStyle(keyboardChoice == false ? Color.accentColor : .primary).help(
        "1 选择拒绝，⌘↩ 提交")
      action(true).foregroundStyle(
        dangerous ? Color.red : keyboardChoice == true ? .accentColor : .primary
      ).help("2 选择允许，⌘↩ 提交")
    }.fontWeight(.medium).fixedSize()
  }
}

struct ApprovalDiff: View {
  let store: Workspace
  let item: JSON
  @State private var lines = [JSON]()
  @State private var issue = ""
  var body: some View {
    VStack(alignment: .leading) {
      HStack {
        Text(item["path"].text).font(.callout.monospaced()).lineLimit(2).truncationMode(.middle)
          .textSelection(.enabled)
        Spacer()
        Button("复制路径", systemImage: "doc.on.doc") { copyText(item["path"].text) }.labelStyle(
          .iconOnly
        ).help("复制路径")
        Button("复制差异", systemImage: "doc.text") {
          copyText(
            lines.map {
              ($0["kind"] == "add" ? "+" : $0["kind"] == "del" ? "-" : " ") + $0["text"].text
            }.joined(separator: "\n"))
        }.labelStyle(.iconOnly).help("复制差异").disabled(lines.isEmpty)
      }
      Divider()
      HStack {
        Text("拟修改").padding(.horizontal, 6).padding(.vertical, 3).background(
          .quaternary, in: Capsule())
        Text("+\(lines.filter{$0["kind"]=="add"}.count)").foregroundStyle(.green)
        Text("−\(lines.filter{$0["kind"]=="del"}.count)").foregroundStyle(.red)
        Spacer()
        Label("待确认", systemImage: "shield").foregroundStyle(.orange)
      }.font(.caption)
      if !item["backupPath"].text.isEmpty {
        Text("计划备份  " + item["backupPath"].text).font(.caption.monospaced()).foregroundStyle(
          .secondary
        ).textSelection(.enabled)
      }
      if !issue.isEmpty { Text(issue).foregroundStyle(.secondary).textSelection(.enabled) }
      FileDiffLines(lines: lines)
    }.padding(12).task(id: item["changeId"].text) {
      issue = ""
      lines = []
      if store.isDemo {
        lines =
          [
            .object(["kind": "del", "oldNo": 1, "text": "weekly"]),
            .object(["kind": "del", "oldNo": 2, "text": "rotate 4"]),
          ]
          + item["command"].text.components(separatedBy: "\n").enumerated().map { i, line in
            .object(["kind": "add", "newNo": .int(Int64(i + 1)), "text": .string(line)])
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
