import SwiftUI

struct ChatView: View {
  @Bindable var store: Workspace
  @State private var transcriptHeight: CGFloat = 180
  var body: some View {
    VStack(spacing: 0) {
      if let row = store.chat {
        if !row.turns.isEmpty {
          HStack(spacing: 7) {
            Text(store.displayServer).foregroundStyle(.secondary).lineLimit(1)
            Text("/").foregroundStyle(.tertiary)
            Text(row.title).fontWeight(.medium).lineLimit(1)
            Spacer(minLength: 0)
            if row.isDemo {
              Menu("本地演示", systemImage: "play.circle") {
                Button("重新演示") { store.startDemo() }
                Button("退出演示") { store.exitDemo() }
              }.fixedSize().menuStyle(.borderlessButton).help("演示不会连接服务器")
            }
            Button("查找消息", systemImage: "text.magnifyingglass") { store.history = true }
              .labelStyle(.iconOnly).keyboardShortcut("f").help("历史与产物 ⌘F")
            Button("任务工具", systemImage: "list.bullet.rectangle") { store.taskTools = true }
              .labelStyle(.iconOnly).help("任务工具")
          }.buttonStyle(.plain).padding(.horizontal, 17).frame(height: 41)
        }
        VStack(spacing: 0) {
          if let id = store.focusedHistory, id != row.current?.id, let turn = store.inspectedTurn {
            HStack {
              Text("正在查看历史 · " + turn.prompt).lineLimit(1)
              Spacer()
              Button("回到最新") {
                store.focusedHistory = nil
                store.turnFocus = row.current?.id
              }
            }.font(.caption).controlSize(.small).padding(.horizontal, 22).padding(.bottom, 5)
          }
          if row.turns.isEmpty {
            Welcome(store: store)
          } else {
            GeometryReader { area in
              Transcript(
                turns: row.turns, store: store, focus: store.turnFocus, width: area.size.width,
                measured: { h in if abs(transcriptHeight - h) > 1 { transcriptHeight = h } }
              ).id(row.id)
            }.frame(
              minHeight: 44, idealHeight: store.pending ? transcriptHeight : nil,
              maxHeight: store.pending ? max(56, transcriptHeight) : .infinity)

          }
          if let id = row.current?.id, row.current?.active != true, let result = store.dbReplies[id]
          {
            QueryResultCard(store: store, result: result).padding(.horizontal, 18)
          }
          if let current = row.current, current.active {
            if let problem = store.cardFailures[current.id] {
              Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
                .textSelection(.enabled)
            }
            if let approval = store.snapshot?.pendingApproval {
              AgentApprovalCard(store: store, item: approval).id(
                current.id + "/" + approval["callId"].text)
            } else if let question = store.snapshot?.pendingQuestion {
              QuestionCard(store: store, item: question, taskID: current.id).id(
                current.id + "/" + question["questionId"].text)
            }
          } else if let current = row.current,
            ["failed", "cancelled", "interrupted"].contains(current.status)
          {
            HStack {
              Label(current.status == "failed" ? "任务失败" : "任务已停止", systemImage: "pause.circle")
                .foregroundStyle(.secondary)
              Spacer()
              Button("编辑") { store.draft = current.prompt }
              if current.deployment != true && current.filenames?.isEmpty != false {
                Button("重新发送") { store.submit(override: current.prompt) }
              }
              if (row.database == nil && current.deployment != true && current.archived != true
                && !current.steps.isEmpty)
                || row.isDemo
              {
                Button("从上一步继续", systemImage: "play") { store.submit(resume: true) }
              }
            }.padding(.horizontal, 22).disabled(store.loading.contains(row.id))
          }
          if store.pending { Spacer(minLength: 4).layoutPriority(-1) }
        }.frame(maxWidth: 852, maxHeight: .infinity, alignment: .top)
        ComposerTray(store: store, row: row).id(row.id).frame(maxWidth: 836)
        Composer(store: store, row: row).id(row.id).frame(maxWidth: 836)
      } else {
        Welcome(store: store)
        Composer(
          store: store,
          row: ExtremeWorkspace(id: "welcome", title: "", serverId: "", draft: store.initialDraft)
        ).frame(maxWidth: 836)
      }
    }
    .onChange(of: store.selected) { _, _ in transcriptHeight = 180 }
    .sheet(item: $store.composeReview) { ComposeReviewSheet(store: store, review: $0) }
    .sheet(isPresented: $store.history) { HistoryPanel(store: store) }
    .sheet(item: $store.review) { turn in
      VStack(alignment: .leading) {
        HStack {
          Text("执行回执").font(.title2.bold())
          Spacer()
          Button("完成") { store.review = nil }.keyboardShortcut(.cancelAction)
        }
        ScrollView {
          if let result = store.dbReplies[turn.id] { QueryResultCard(store: store, result: result) }
          let active = store.chat?.turns.first(where: { $0.id == turn.id }) ?? turn
          ForEach(active.steps.indices, id: \.self) { i in
            if active.steps[i]["childRun"] != .null {
              ChildRunCard(store: store, taskID: active.id, step: active.steps[i])
            }
          }
          OperationHistory(store: store, turn: active)
          TurnDetails(turn: active).frame(maxWidth: .infinity, alignment: .leading).padding(
            .vertical, 10)
        }
      }.padding(22).frame(width: 540, height: 490)
    }
  }
}

struct Welcome: View {
  let store: Workspace
  var body: some View {
    GeometryReader { area in
      VStack(spacing: 14) {
        Text("下一步，交给超能。").font(.system(size: area.size.width < 500 ? 28 : 38, weight: .semibold))
        Text(
          store.chat?.database != nil
            ? "描述查询目标，核对语句后执行。"
            : store.chat == nil ? "选择或添加一台服务器，开始你的第一个超能运维任务。" : "上传项目文件，或描述你想在这台服务器上完成的任务。"
        ).foregroundStyle(.secondary).font(.system(size: 14)).multilineTextAlignment(.center)
        if store.chat == nil {
          Button("新建任务", systemImage: "plus") { store.creating = true }
        } else if let db = store.chat?.database {
          Button(db.engine == "redis" ? "列出 Redis 键" : "查看数据库列表", systemImage: "cylinder") {
            store.draft = db.engine == "redis" ? "扫描 Redis 键，匹配模式 *" : "查看数据库列表"
          }
          Button("打开查询编辑器") { store.inspect(.database) }
        } else {
          Button("选择本机文件夹（可选）", systemImage: "folder.badge.plus") { store.pickUpload(folder: true) }
        }
      }.padding(.horizontal, 20).frame(maxWidth: .infinity).padding(
        .top, max(26, area.size.height * 0.18))
    }
  }
}

struct SendQueue: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @State private var expanded = true
  @State private var editing: QueuedMessage?
  @State private var text = ""
  var body: some View {
    DisclosureGroup(isExpanded: $expanded) {
      ScrollView {
        ForEach(Array(row.queue.enumerated()), id: \.element.id) { i, entry in
          HStack(spacing: 7) {
            Text("\(i+1)").monospacedDigit().foregroundStyle(.secondary)
            VStack(alignment: .leading) {
              Text(entry.text).lineLimit(1)
              if let names = entry.filenames, !names.isEmpty {
                Text("\(names.count) 个附件").font(.caption)
              }
              if let error = entry.error { Text(error).foregroundStyle(.red).lineLimit(2) }
            }
            Spacer()
            Button("上移", systemImage: "arrow.up") { move(entry, -1) }.disabled(i == 0).help("上移")
            Button("下移", systemImage: "arrow.down") { move(entry, 1) }.disabled(
              i == row.queue.count - 1
            ).help("下移")
            Button("编辑", systemImage: "pencil") {
              text = entry.text
              editing = entry
            }.help("编辑")
            Button("立即发送", systemImage: "paperplane") { store.sendQueued(entry) }.disabled(
              store.pending
                || (row.current?.active == true
                  && (entry.filenames?.isEmpty == false || row.database != nil))
            ).help(row.current?.active == true ? "补充给当前任务" : "重试发送")
            Button("恢复到输入框", systemImage: "arrow.uturn.down") {
              if let files = store.queuedMedia[entry.id] {
                store.media[row.id, default: []] += files
              }
              store.appendDraft(entry.text)
              store.updateQueue(row.id) { $0.removeAll { $0.id == entry.id } }
            }.help("恢复到输入框")
            Button("移除", systemImage: "xmark") {
              store.updateQueue(row.id) { $0.removeAll { $0.id == entry.id } }
            }.help("移除")
          }.buttonStyle(.borderless).labelStyle(.iconOnly).disabled(store.loading.contains(row.id))
            .padding(.vertical, 2)
        }
      }.frame(
        height: min(
          84,
          CGFloat(row.queue.count) * 33 + (row.queue.contains(where: { $0.error != nil }) ? 20 : 0))
      )
    } label: {
      Text("排队消息 · \(row.queue.count)" + (store.autoQueue.contains(row.id) ? "" : "   已暂停"))
        .fontWeight(.medium)
    }.font(.callout).padding(.horizontal, 22).onChange(of: row.queue.last?.id) { _, _ in
      expanded = true
    }
    .sheet(item: $editing) { entry in
      VStack(alignment: .leading) {
        Text("编辑排队消息").font(.headline)
        TextEditor(text: $text).frame(height: 90).border(Color.secondary.opacity(0.25))
        HStack {
          Spacer()
          Button("取消") { editing = nil }.keyboardShortcut(.cancelAction)
          Button("保存") {
            store.updateQueue(row.id) { items in
              if let i = items.firstIndex(where: { $0.id == entry.id }) { items[i].text = text }
            }
            editing = nil
          }.keyboardShortcut(.defaultAction).disabled(
            text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }.padding(18).frame(width: 420)
    }
  }
  func move(_ entry: QueuedMessage, _ delta: Int) {
    store.updateQueue(row.id) { list in
      if let i = list.firstIndex(where: { $0.id == entry.id }), list.indices.contains(i + delta) {
        list.swapAt(i, i + delta)
      }
    }
  }
}
