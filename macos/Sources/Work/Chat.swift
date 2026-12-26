import SwiftUI

struct ChatView: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(spacing: 0) {
      if let row = store.chat {
        HStack(spacing: 9) {
          Image(systemName: "server.rack")
          Text(store.server?.name ?? "服务器已删除").foregroundStyle(.secondary)
          Text("/").foregroundStyle(.tertiary)
          Text(row.title).fontWeight(.medium).lineLimit(1)
          Spacer()
          Menu("任务工具", systemImage: "wrench.and.screwdriver") {
            ForEach(InspectorTab.allCases) { t in
              Button(t.rawValue) {
                store.inspector = true
                store.selectedTab = t
              }
            }
          }.labelsHidden().menuStyle(.borderlessButton).frame(width: 32)
        }.padding(.horizontal, 23).frame(height: 45)
        if row.turns.isEmpty {
          VStack(alignment: .leading, spacing: 18) {
            Text("今天要处理什么？").font(.system(size: 27, weight: .medium))
            ForEach(["检查服务器健康状况", "查看所有服务", "分析最近的错误日志"], id: \.self) { prompt in
              Button(prompt, systemImage: "arrow.up.left") { store.draft = prompt }.buttonStyle(
                .link)
            }
          }.frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
          Transcript(turns: row.turns).id(row.id)
        }
        if let approval = store.snapshot?.pendingApproval {
          AgentApprovalCard(store: store, item: approval).id(approval["callId"].text)
        } else if let question = store.snapshot?.pendingQuestion {
          QuestionCard(store: store, item: question).id(question["questionId"].text)
        } else if ["failed", "cancelled", "interrupted"].contains(row.current?.status ?? "") {
          HStack {
            Text("任务已停止").foregroundStyle(.secondary)
            Spacer()
            if let current = row.current, current.steps.isEmpty {
              Button("重新发送", systemImage: "arrow.clockwise") {
                store.submit(override: current.prompt)
              }
            } else {
              Button("从上一步继续", systemImage: "play") { store.submit(resume: true) }
            }
          }.padding(.horizontal, 22)
        }
        Composer(store: store, row: row).id(row.id)
      } else {
        ContentUnavailableView {
          Label("开始一次运维对话", systemImage: "bubble.left.and.text.bubble.right")
        } description: {
          Text("选择服务器，查看运行状态或安排一次巡检。")
        } actions: {
          Button("新聊天", systemImage: "plus") { store.creating = true }.buttonStyle(
            .borderedProminent)
          SettingsLink { Text("配置模型") }
        }
      }
    }
  }
}
struct AgentApprovalCard: View {
  @Bindable var store: Workspace
  let item: JSON
  @State private var allow = false
  var body: some View {
    GroupBox {
      VStack(alignment: .leading, spacing: 9) {
        Label("需要审批 · " + item["risk"].text, systemImage: "hand.raised").font(.headline)
        Text(item["summary"].text)
        ScrollView {
          Text(item["command"].text).font(.body.monospaced()).textSelection(.enabled).frame(
            maxWidth: .infinity, alignment: .leading)
        }.frame(maxHeight: 88)
        if !item["impact"].text.isEmpty { Text(item["impact"].text).foregroundStyle(.secondary) }
        HStack {
          Button("1  拒绝") { allow = false }.keyboardShortcut("1", modifiers: []).tint(
            allow ? .secondary : .accentColor)
          Button("2  允许本次") { allow = true }.keyboardShortcut("2", modifiers: []).tint(
            allow ? .accentColor : .secondary)
          Spacer()
          Button(allow ? "确认允许" : "确认拒绝") {
            store.decide("approve", ["callId": item["callId"], "allow": .bool(allow)])
          }
          .keyboardShortcut(.return, modifiers: .command).buttonStyle(.borderedProminent)
        }
      }.padding(7)
    }.padding(.horizontal, 20)
  }
}
struct QuestionCard: View {
  @Bindable var store: Workspace
  let item: JSON
  @State var selection = Set<String>()
  @State var custom = ""
  var body: some View {
    GroupBox {
      VStack(alignment: .leading, spacing: 8) {
        Text(item["question"].text).font(.headline)
        ScrollView {
          VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(item["options"].list.enumerated()), id: \.offset) { i, opt in
              let key = opt["id"].text
              let chosen = selection.contains(key)
              Button {
                if item["kind"] == "multi" {
                  if chosen { selection.remove(key) } else { selection.insert(key) }
                } else {
                  selection = [key]
                  custom = ""
                }
              } label: {
                Label(
                  "\(i+1)   " + opt["label"].text,
                  systemImage: chosen ? "checkmark.circle.fill" : "circle")
              }
              .buttonStyle(.plain).foregroundStyle(chosen ? Color.accentColor : Color.primary)
              .keyboardShortcut(
                i < 9
                  ? KeyboardShortcut(KeyEquivalent(Character(String(i + 1))), modifiers: []) : nil)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }.frame(maxHeight: 148)
        HStack {
          if item["allowCustom"].flag {
            TextField("其他回答", text: $custom).onChange(of: custom) { _, v in
              if !v.isEmpty && item["kind"] != "multi" { selection = [] }
            }
          }
          Spacer()
          Button("提交") {
            store.decide(
              "answer",
              [
                "questionId": item["questionId"], "selected": .array(selection.map(JSON.string)),
                "custom": custom.isEmpty ? .null : .string(custom),
              ])
          }
          .keyboardShortcut(.return, modifiers: .command).buttonStyle(.borderedProminent).disabled(
            selection.isEmpty && custom.isEmpty)
        }
      }.padding(7)
    }.padding(.horizontal, 20)
  }
}
struct Composer: View {
  @Bindable var store: Workspace
  let row: ExtremeWorkspace
  var active: Bool { row.current?.active == true }
  var pending: Bool {
    store.snapshot?.pendingApproval != nil || store.snapshot?.pendingQuestion != nil
  }
  var body: some View {
    VStack(spacing: 7) {
      ZStack(alignment: .topLeading) {
        if row.draft.isEmpty {
          Text(pending ? "请先处理上方的审批或提问" : active ? "追加要求…" : "输入任务，@ 引用服务器，/ 选择操作").foregroundStyle(
            .tertiary
          ).padding(
            .leading, 5
          ).allowsHitTesting(false)
        }
        MessageInput(text: $store.draft, servers: store.servers.map(\.name)) {
          if !pending { store.submit() }
        }
        .frame(height: 60).disabled(pending)
      }
      HStack {
        Menu {
          ForEach(store.providers.filter(\.enabled)) { p in
            ForEach(p.model_ids?.isEmpty == false ? p.model_ids! : [p.model], id: \.self) { m in
              Button(p.name + " · " + m) {
                store.provider = p.id
                store.model = m
              }
            }
          }
          Divider()
          SettingsLink { Text("管理模型…") }
        } label: {
          Label(store.model.isEmpty ? "选择模型" : store.model, systemImage: "cpu").lineLimit(1)
        }.fixedSize(horizontal: false, vertical: true)
        Picker("权限", selection: $store.permission) {
          Text("只读").tag("readonly")
          Text("按需确认").tag("ask")
          Text("完全访问").tag("full")
        }.labelsHidden().frame(width: 106)
        Spacer()
        if let usage = store.snapshot?.context {
          Text("\(usage["used"].text) / \(usage["budget"].text)").font(.caption.monospacedDigit())
            .foregroundStyle(.secondary).help("已用上下文 / 预算")
        }
        if active {
          Button("停止", systemImage: "stop.fill") { store.decide("cancel") }.labelStyle(.iconOnly)
        }
        Button(active ? "追加要求" : "发送", systemImage: "arrow.up") { store.submit() }
          .buttonStyle(.borderedProminent).labelStyle(.iconOnly).buttonBorderShape(.circle)
          .disabled(
            row.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
              || pending || store.loading.contains(row.id))
      }.controlSize(.small)
    }.padding(13).background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 16))
      .padding(18)
  }
}
