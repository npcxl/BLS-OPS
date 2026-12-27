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
    Button(role: value && dangerous ? .destructive : nil) {
      submit(value)
    } label: {
      let title = value ? "允许本次" : "拒绝执行"
      if keyboardChoice == value { Label(title, systemImage: "checkmark") } else { Text(title) }
    }
    .accessibilityAddTraits(keyboardChoice == value ? .isSelected : [])
    .workActionCursor()
    .disabled(value && missingConfirmation)
    .focused($focused, equals: value)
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
  @State private var inlineDiff = false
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
        VStack(alignment: .leading, spacing: 12) {
          HStack(alignment: .top, spacing: 10) {
            Image(systemName: "shield.lefthalf.filled").foregroundStyle(
              dangerous ? Color.red : Color.orange
            )
            .font(.title3).help(risk).accessibilityLabel(risk)
            VStack(alignment: .leading, spacing: 7) {
              HStack {
                Text(item["summary"].text.isEmpty ? item["tool"].text : item["summary"].text)
                  .font(.title3.weight(.semibold)).fixedSize(
                    horizontal: false, vertical: true
                  ).textSelection(.enabled)
                Spacer(minLength: 2)
                ViewThatFits {
                  Text(store.displayServer).lineLimit(1).fixedSize()
                  EmptyView()
                }.font(.callout).foregroundStyle(.secondary)
                if busy {
                  ProgressView().controlSize(.small)
                } else if deadline > 0 {
                  let left = max(
                    0, Int(ceil(Double(deadline) / 1000 - time.date.timeIntervalSince1970)))
                  Text(left == 0 ? "已过期" : String(format: "剩余 %d:%02d", left / 60, left % 60))
                    .font(.callout.monospacedDigit()).foregroundStyle(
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
                  VStack(alignment: .leading, spacing: 6) {
                    if !item["command"].text.isEmpty {
                      Text(item["command"].text)
                        .font(.callout.monospaced())
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if details {
                      ForEach(["target", "cwd", "backupPath", "rollback", "script"], id: \.self) {
                        key in
                        if !item[key].text.isEmpty {
                          HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(
                              [
                                "target": "目标", "cwd": "目录", "backupPath": "备份", "rollback": "回滚",
                                "script": "脚本",
                              ][key] ?? key
                            )
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)
                            .frame(width: 34, alignment: .leading)
                            Text(item[key].text)
                              .font(.callout.monospaced())
                              .frame(maxWidth: .infinity, alignment: .leading)
                          }
                        }
                      }
                    }
                  }
                  .textSelection(.enabled)
                  .padding(8)
                }
                .frame(height: details ? 116 : 66)
                .background(Color(nsColor: WorkChatColor.codeFill), in: RoundedRectangle(cornerRadius: 8))
                .overlay(
                  RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.08), lineWidth: 1)
                )
              } else {
                let path = item["path"].text
                if !path.isEmpty && !item["command"].text.isEmpty {
                  Text(path).font(.caption.monospaced()).textSelection(.enabled).lineLimit(1)
                    .truncationMode(.middle)
                }
                Text(item["command"].text.isEmpty ? path : item["command"].text).font(
                  .callout.monospaced()
                )
                .lineLimit(1)
                .truncationMode(.middle).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
              }
            }
          }
          if databaseDelete {
            TextField("输入连接名称「" + item["target"].text + "」确认删除", text: $confirmation)
              .textFieldStyle(.roundedBorder).multilineTextAlignment(.leading).controlSize(.large)
          }
          if item["canContinue"].flag {
            Toggle("将列名和最多 10 行结果发给模型继续分析", isOn: $analyze).font(.callout)
          }
          if inlineDiff && !item["changeId"].text.isEmpty {
            ApprovalDiff(store: store, item: item)
              .frame(height: 196)
              .background(RoundedRectangle(cornerRadius: 8).fill(Color(nsColor: .textBackgroundColor)))
              .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.10), lineWidth: 1))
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
          }.font(.body).buttonStyle(.borderless)
            .background(
              DecisionKeys { action in
                guard !busy, !store.inputFocused, !item.expired(at: .now) else { return false }
                switch action {
                case .choice(let n):
                  guard n <= 1, !databaseDelete else { return false }
                  select(n == 1)
                case .submit:
                  guard let keyboardChoice else { return false }
                  submit(keyboardChoice)
                case .escape:
                  focused = nil
                  keyboardChoice = nil
                  store.focusInput()
                case .move: return false
                }
                return true
              }
            )
            .disabled(
              busy || (deadline > 0 && Double(deadline) <= time.date.timeIntervalSince1970 * 1000))
        }.padding(6).frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .onChange(of: store.inputFocused) { _, editing in if editing { keyboardChoice = nil } }
    .onChange(of: focused) { _, value in if let value { keyboardChoice = value } }
  }
  @ViewBuilder var detailButtons: some View {
    Button(details ? "收起命令与影响" : item["tool"] == "database" ? "核对操作影响" : "查看命令与影响") {
      details.toggle()
    }
    .foregroundStyle(.secondary).fixedSize().workActionCursor()
    if !item["changeId"].text.isEmpty {
      Button(inlineDiff ? "收起差异" : "预览差异", systemImage: "plus.forwardslash.minus") {
        inlineDiff.toggle()
      }
      .foregroundStyle(.primary)
      .fixedSize().workActionCursor()
      Button("右栏对比", systemImage: "sidebar.right") {
        store.focusedHistory = nil
        store.pendingChange[store.selected] = item["changeId"].text
        store.inspect(.changes)
      }
      .foregroundStyle(.secondary)
      .fixedSize().workActionCursor()
    }
    if details {
      Button(copied ? "已复制" : "复制命令", systemImage: copied ? "checkmark" : "doc.on.doc") {
        copyText(item["command"].text)
        copied = true
        Task { @MainActor in
          try? await Task.sleep(for: .seconds(2))
          copied = false
        }
      }
      .labelStyle(.iconOnly).workActionCursor().help(copied ? "已复制" : "复制命令")
    }
  }
  var answers: some View {
    HStack(spacing: 10) {
      action(false).help("1 选择拒绝，⌘↩ 提交")
      action(true).help("2 选择允许，⌘↩ 提交")
    }.buttonStyle(.bordered).controlSize(.large).fixedSize()
  }
}

struct ApprovalDiff: View {
  let store: Workspace
  let item: JSON
  @State private var lines = [JSON]()
  @State private var issue = ""
  @State private var loading = false
  var body: some View {
    VStack(alignment: .leading) {
      HStack {
        Text(item["path"].text).font(.callout.monospaced()).lineLimit(2).truncationMode(.middle)
          .textSelection(.enabled)
        Spacer()
        if loading { ProgressView().controlSize(.mini) }
        Button("复制路径", systemImage: "doc.on.doc") { store.copyInChat(item["path"].text) }.labelStyle(
          .iconOnly
        ).workActionCursor().help("复制路径")
        Button("复制差异", systemImage: "doc.text") {
          store.copyInChat(
            lines.map {
              ($0["kind"] == "add" ? "+" : $0["kind"] == "del" ? "-" : " ") + $0["text"].text
            }.joined(separator: "\n"))
        }.labelStyle(.iconOnly).workActionCursor().help("复制差异").disabled(lines.isEmpty)
      }
      Divider()
      HStack {
        Text("拟修改").font(.callout.weight(.medium))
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
      loading = true
      defer { loading = false }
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
