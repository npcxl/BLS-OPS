import SwiftUI

struct ChatView: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(spacing: 0) {
      if let row = store.chat {
        HStack(spacing: 9) {
          Image(systemName: row.database == nil ? "server.rack" : "cylinder").foregroundStyle(
            .secondary)
          Text(store.displayServer).foregroundStyle(.secondary).lineLimit(1)
          Text("/").foregroundStyle(.tertiary)
          Text(row.title).fontWeight(.medium).lineLimit(1)
          Spacer()
          Button("查找消息", systemImage: "text.magnifyingglass") { store.history = true }
            .buttonStyle(.plain).labelStyle(.iconOnly).keyboardShortcut("f").help("历史与产物 ⌘F")
          Menu("任务工具", systemImage: "ellipsis.circle") {
            Button("查看历史与产物") { store.history = true }
            Menu("输出偏好") {
              ForEach(["自动", "简洁", "详细", "结构化"], id: \.self) { option in
                Button((row.preference ?? "自动") == option ? "✓  " + option : option) {
                  store.edit(row.id) { $0.preference = option }
                }
              }
            }
            if !row.isDemo {
              Divider()
              ForEach(
                row.database == nil ? InspectorTab.allCases : [.database, .sidechat, .browser]
              ) { t in
                Button(t.rawValue) { store.inspect(t) }
              }
            }
          }.labelsHidden().menuStyle(.borderlessButton).frame(width: 30)
        }.padding(.horizontal, 22).frame(height: 43)
        if row.isDemo {
          HStack {
            Label("本地演示 · 不连接服务器", systemImage: "play.rectangle").foregroundStyle(.secondary)
            Spacer()
            Button("重新演示") { store.startDemo() }
            Button("退出演示") { store.exitDemo() }
          }.controlSize(.small).font(.callout).padding(.vertical, 6).padding(.horizontal, 11)
            .background(Color.accentColor.opacity(0.06), in: RoundedRectangle(cornerRadius: 9))
            .padding(.horizontal, 18)
        }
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
              turns: row.turns, store: store, focus: store.turnFocus, width: area.size.width
            ).id(row.id)
          }
        }
        if let id = row.current?.id, row.current?.active != true, let result = store.dbReplies[id] {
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
        ComposerTray(store: store, row: row).id(row.id)
        Composer(store: store, row: row).id(row.id)
      } else {
        Welcome(store: store)
      }
    }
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
    VStack(spacing: 18) {
      Image(systemName: "sparkles").font(.system(size: 32, weight: .medium)).foregroundStyle(.tint)
      Text("下一步，交给超能。").font(.system(size: 28, weight: .semibold))
      Text(
        store.chat?.database != nil
          ? "描述查询目标，核对语句后执行。"
          : store.chat == nil ? "选择服务器或数据库，开始你的第一个超能任务。" : "上传项目文件，或描述你想在这台服务器上完成的任务。"
      )
      .foregroundStyle(.secondary).multilineTextAlignment(.center)
      if store.chat == nil {
        Button("新建任务", systemImage: "plus") { store.creating = true }.buttonStyle(
          .borderedProminent
        ).controlSize(.large)
        HStack(spacing: 18) {
          Button("体验对话演示", systemImage: "play.circle") { store.startDemo() }
          SettingsLink { Label("配置模型", systemImage: "gearshape") }
          Button("导入历史", systemImage: "square.and.arrow.down") { store.importingHistory = true }
        }.buttonStyle(.link)
      } else if let target = store.chat?.database {
        Button(target.engine == "redis" ? "列出 Redis 键" : "查看数据库列表") {
          store.draft = target.engine == "redis" ? "扫描 Redis 键，匹配模式 *" : "查看数据库列表"
        }
        Button("打开查询编辑器") { store.inspect(.database) }
      } else {
        Button("选择本机文件夹（可选）", systemImage: "folder.badge.plus") { store.pickUpload(folder: true) }
        HStack {
          ForEach(["检查服务器状态", "查看所有服务", "生成部署计划"], id: \.self) { prompt in
            Button(prompt) {
              if prompt == "生成部署计划" {
                if let path = store.uploads[store.selected]?.compose.first {
                  store.prepareCompose(path)
                } else {
                  store.pickUpload(folder: true, plan: true)
                }
              } else {
                store.draft = prompt
              }
            }.buttonBorderShape(.capsule)
          }
        }.controlSize(.small)
      }
    }.padding(18).frame(maxWidth: .infinity, maxHeight: .infinity)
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
