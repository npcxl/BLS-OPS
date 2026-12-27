import SwiftUI

extension Destination {
  var sections: [(String, String)] {
    switch self {
    case .settings:
      [
        ("模型与供应商", "cpu"), ("Git 密钥", "key"), ("对话与上下文", "text.quote"), ("执行与计划", "checklist"),
        ("通知", "tray"), ("恢复与备份", "clock.arrow.circlepath"), ("界面与动效", "display"),
      ]
    case .memory: [("已保存的记忆", "book.closed"), ("记忆设置", "gearshape")]
    case .permissions:
      [
        ("执行权限", "lock"), ("外部工具", "wrench"), ("备份与恢复", "externaldrive"),
        ("应用范围", "square.stack.3d.up"),
      ]
    case .mcp: [("市场", "square.grid.2x2"), ("本地连接", "cable.connector")]
    default: []
    }
  }
}

struct ManagementSections: View {
  @Bindable var store: Workspace
  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(store.page.rawValue).font(.headline).padding(.leading, 12).frame(minHeight: 32)
      let items = store.page.sections
      List(
        selection: Binding<Int?>(
          get: { store.section }, set: { if let n = $0 { store.section = n } })
      ) {
        ForEach(items.indices, id: \.self) { n in
          Label(items[n].0, systemImage: items[n].1).tag(n)
        }
      }.listStyle(.sidebar).scrollContentBackground(.hidden)
      WorkSettingsMenu(store: store)
    }.padding(.horizontal, 8).padding(.top, 42).padding(.bottom, 10)
  }
}

struct Management: View {
  @Bindable var store: Workspace
  @State private var addMemory = false
  var body: some View {
    let sections = store.page.sections
    VStack(alignment: .leading, spacing: 0) {
      if !store.usesTaskSidebar {
        HStack {
          Text(
            sections.indices.contains(store.section)
              ? sections[store.section].0 : store.page.rawValue
          ).font(.title3.weight(.semibold))
          Spacer()
          if store.page == .memory && store.section == 0 {
            Button("添加记忆", systemImage: "plus") { addMemory = true }
          } else if store.page == .permissions {
            Button("管理 MCP", systemImage: "powerplug") { store.navigate(.mcp) }
          }
        }.padding(.horizontal, 24).frame(height: 56)
      } else if !store.sidebar {
        Spacer().frame(height: 36)
      }
      Group {
        switch store.page {
        case .memory: Memories(store: store, adding: $addMemory)
        case .permissions: Permissions(store: store, section: store.section)
        case .mcp: Connections(store: store)
        case .settings: WorkPreferences(store: store)
        case .security: SecurityView(store: store)
        case .automation: Automations(store: store)
        case .chat: EmptyView()
        }
      }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
    .background {
      Button("返回对话") { store.navigate(.chat) }.keyboardShortcut("[", modifiers: .command).hidden()
    }
  }
}

struct WorkPreferences: View {
  @Bindable var store: Workspace
  @AppStorage("work.sendWithCommand") var commandSend = false
  @AppStorage("sendQueue") var queue = true
  @AppStorage("replyLanguage") var language = "auto"
  @AppStorage("collapsePlans") var collapse = true
  @AppStorage("showInternal") var detailed = false
  @AppStorage("work.openPane") var newPane = false
  @AppStorage("commandTimeout") var commandTimeout = 600
  @AppStorage("approvalTimeout") var approvalTimeout = 300
  @AppStorage("appearance") var appearance = "system"
  @AppStorage("followLatest") var follow = true
  @AppStorage("replyFontSize") var size = 14
  @AppStorage("work.notifyOff") var muted = false
  @AppStorage("work.notifyOff.approval") var approval = false
  @AppStorage("work.notifyOff.success") var success = false
  @AppStorage("work.notifyOff.failed") var failed = false
  @AppStorage("work.mute") var silent = false
  var body: some View {
    switch store.section {
    case 0: ProviderLibrary(store: store)
    case 1: GitSettings(store: store)
    case 5: Permissions(store: store, section: 2)
    default:
      Form {
        switch store.section {
        case 2:
          Picker("发送快捷键", selection: $commandSend) {
            Text("Enter").tag(false)
            Text("⌘ Enter").tag(true)
          }
          Picker("运行中发送", selection: $queue) {
            Text("完成后发送").tag(true)
            Text("补充给当前任务").tag(false)
          }
          Picker("回复语言", selection: $language) {
            Text("跟随界面").tag("auto")
            Text("中文").tag("zh")
            Text("English").tag("en")
          }
          Toggle("跟随最新回复", isOn: $follow)
        case 3:
          Toggle("默认收起计划", isOn: $collapse)
          Toggle("显示内部纠错步骤", isOn: $detailed)
          Picker("审批超时", selection: $approvalTimeout) {
            Text("1 分钟").tag(60)
            Text("5 分钟").tag(300)
            Text("15 分钟").tag(900)
            Text("不超时").tag(0)
          }
          Stepper("命令超时 · \(commandTimeout/60) 分钟", value: $commandTimeout, in: 60...3600, step: 60)
        case 4:
          Toggle("启用通知", isOn: $muted.inverse)
          Section {
            Toggle("等待审批", isOn: $approval.inverse)
            Toggle("任务完成", isOn: $success.inverse)
            Toggle("任务失败", isOn: $failed.inverse)
            Toggle("通知声音", isOn: $silent.inverse)
          }.disabled(muted)
        default:
          Picker("外观", selection: $appearance) {
            Text("跟随系统").tag("system")
            Text("浅色").tag("light")
            Text("深色").tag("dark")
          }
          Stepper("正文字号 · \(size)", value: $size, in: 12...22)
          Toggle("新任务默认打开右栏", isOn: $newPane)
          Button("打开设置与 Touch ID", systemImage: "touchid") {
            store.openSettings(.appearance)
          }
        }
      }.formStyle(.grouped)
    }
  }
}
extension Binding where Value == Bool {
  var inverse: Binding<Bool> { Binding(get: { !wrappedValue }, set: { wrappedValue = !$0 }) }
}

struct Memories: View {
  let store: Workspace
  @Binding var adding: Bool
  var sectionOverride: Int? = nil
  @State private var memories = [ExtremeMemory]()
  @State private var draft = ExtremeMemory()
  @State private var deleting: ExtremeMemory?
  @State private var clear = false
  @State private var busy = false
  @State private var issue = ""
  @AppStorage("work.memoryOff") var disabled = false
  @AppStorage("work.recoveryOff") var skipRecovery = false
  var editing: Bool { memories.contains { $0.id == draft.id } }
  var body: some View {
    Group {
      if (sectionOverride ?? store.section) == 1 {
        Form {
          Toggle("在对话中使用长期记忆", isOn: $disabled.inverse)
          Toggle(
            "操作自动纠错",
            isOn: Binding(get: { !disabled && !skipRecovery }, set: { skipRecovery = !$0 })
          ).disabled(disabled)
          Text("操作经验仅在 30 天内同一服务器、相同任务下参考。执行前仍会核实权限。").foregroundStyle(.secondary)
          if disabled { Text("已关闭自动读取和保存。已有记忆仍可管理。") }
        }.formStyle(.grouped)
      } else {
        VStack {
          if !issue.isEmpty && !adding { WorkIssue(issue).textSelection(.enabled) }
          if disabled { Text("已关闭自动读取和保存。已有记忆仍可管理。").foregroundStyle(.secondary) }
          if memories.isEmpty {
            Text("暂无长期记忆").foregroundStyle(.secondary)
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            HStack {
              Text("已保存 \(memories.count) 条")
              Spacer()
              Button("清空长期记忆", role: .destructive) { clear = true }
            }.padding(.horizontal, 16)
            List(memories) { item in
              VStack(alignment: .leading, spacing: 7) {
                let observed = item.source.hasPrefix("observed:")
                Text(item.title.isEmpty ? "记忆" : item.title).font(.headline)
                Text(item.content).textSelection(.enabled)
                HStack {
                  if observed {
                    Text("操作经验").foregroundStyle(.tint)
                    Text(
                      Date.now.timeIntervalSince1970 - Double(item.updatedAt) / 1000 > 30 * 86400
                        ? "已过期，不再引用" : "30 天内可参考")
                  }
                  Text(
                    item.scope == "server"
                      ? "仅限服务器 "
                        + (store.servers.first { $0.id == item.serverId }?.name ?? item.serverId
                          ?? "") : "全局记忆")
                  Spacer()
                  if !observed {
                    Button("编辑") {
                      draft = item
                      adding = true
                    }
                  }
                  Button("删除", role: .destructive) { deleting = item }
                }.foregroundStyle(.secondary)
              }.padding(.vertical, 6)
            }.scrollContentBackground(.hidden)
          }
        }.disabled(busy)
      }
    }
    .onAppear {
      if case .memory(let text) = store.pendingSurface {
        store.pendingSurface = nil
        draft = ExtremeMemory(content: text)
        adding = true
      }
    }
    .task { do { try await load() } catch { issue = error.localizedDescription } }
    .sheet(
      isPresented: $adding,
      onDismiss: {
        draft = ExtremeMemory()
        issue = ""
      }
    ) {
      VStack(alignment: .leading, spacing: 12) {
        Text(editing ? "编辑记忆" : "添加记忆").font(.headline)
        TextField("记忆标题（留空时自动生成）", text: $draft.title)
          .textFieldStyle(.roundedBorder)
          .multilineTextAlignment(.leading)
        TextEditor(text: $draft.content).frame(height: 145)
        Picker(
          "范围",
          selection: Binding(
            get: { draft.serverId ?? "" }, set: { draft.serverId = $0.isEmpty ? nil : $0 })
        ) {
          Text("全局").tag("")
          ForEach(store.servers) { s in Text(s.name).tag(s.id) }
        }
        if !issue.isEmpty { WorkIssue(issue).textSelection(.enabled) }
        HStack {
          Spacer()
          Button("取消") { adding = false }.keyboardShortcut(.cancelAction)
          Button(editing ? "保存修改" : "添加记忆") { save() }.keyboardShortcut(.defaultAction).disabled(
            draft.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }.padding(20).frame(width: 440).disabled(busy).interactiveDismissDisabled(busy)
    }
    .alert(
      "删除长期记忆？", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
      presenting: deleting
    ) { item in
      Button("删除", role: .destructive) {
        execute("extreme_memory_delete", ["id": .string(item.id)])
      }
      Button("取消", role: .cancel) {}
    } message: { _ in
      Text("已有对话记录不受影响。")
    }
    .alert("清空所有长期记忆？", isPresented: $clear) {
      Button("清空", role: .destructive) { execute("extreme_memory_clear", [:]) }
      Button("取消", role: .cancel) {}
    } message: {
      Text("这会删除所有范围的长期记忆，已有对话历史不受影响。")
    }
  }
  func load() async throws {
    memories = try await store.runtime.invoke("extreme_memory_list", as: [ExtremeMemory].self)
  }
  func execute(_ method: String, _ args: Args) {
    guard !busy else { return }
    busy = true
    issue = ""
    Task {
      defer { busy = false }
      do {
        try await store.runtime.call(method, args)
        try await load()
        adding = false
      } catch { issue = error.localizedDescription }
    }
  }
  func save() {
    guard !draft.source.hasPrefix("observed:") else { return }
    var value = draft
    value.title = value.title.trimmingCharacters(in: .whitespacesAndNewlines)
    value.content = value.content.trimmingCharacters(in: .whitespacesAndNewlines)
    value.scope = value.serverId == nil ? "global" : "server"
    value.workspaceId = nil
    value.source = "user"
    value.updatedAt = Int64(Date.now.timeIntervalSince1970 * 1000)
    do { execute("extreme_memory_save", ["memory": try .encode(value)]) } catch {
      issue = error.localizedDescription
    }
  }
}
