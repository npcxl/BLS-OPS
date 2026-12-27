import LocalAuthentication
import SwiftUI

enum SettingsSectionGroup: String, CaseIterable, Identifiable {
  case general = "通用"
  case security = "权限与安全"
  case tools = "记忆与工具"
  case app = "应用"
  var id: Self { self }
  var categories: [SettingsCategory] {
    switch self {
    case .general: [.appearance, .models, .conversation, .execution, .notifications, .shortcuts]
    case .security: [.permissions, .externalTools, .scope, .git, .recovery]
    case .tools: [.memories, .memoryOptions, .mcpMarket, .mcpConnections]
    case .app: [.about]
    }
  }
}

enum SettingsCategory: String, CaseIterable, Identifiable {
  case appearance = "外观与窗口"
  case models = "模型与供应商"
  case conversation = "对话与上下文"
  case execution = "执行与计划"
  case notifications = "通知"
  case shortcuts = "快捷键"
  case permissions = "执行权限"
  case externalTools = "外部工具"
  case scope = "应用范围"
  case git = "Git 密钥"
  case recovery = "恢复与备份"
  case memories = "已保存的记忆"
  case memoryOptions = "记忆设置"
  case mcpMarket = "MCP 市场"
  case mcpConnections = "MCP 连接"
  case about = "关于与更新"
  var id: Self { self }

  var symbol: String {
    switch self {
    case .appearance: "display"
    case .models: "cpu"
    case .conversation: "text.quote"
    case .execution: "checklist"
    case .notifications: "bell"
    case .shortcuts: "keyboard"
    case .permissions: "lock.shield"
    case .externalTools: "wrench.and.screwdriver"
    case .scope: "square.stack.3d.up"
    case .git: "key"
    case .recovery: "externaldrive"
    case .memories: "book.closed"
    case .memoryOptions: "brain"
    case .mcpMarket: "square.grid.2x2"
    case .mcpConnections: "cable.connector"
    case .about: "info.circle"
    }
  }

  var aliases: String {
    switch self {
    case .appearance: "主题 外观 字体 语言 浅色 深色 置顶 窗口 touchid theme light dark language pin"
    case .models: "api key gpt openai deepseek claude gemini 模型 供应商 免费 provider"
    case .conversation: "发送 快捷键 排队 计划 跟随 回车 历史 context send enter"
    case .execution: "超时 审批 命令 timeout approval command"
    case .notifications: "告警 提醒 声音 alert sound notification"
    case .shortcuts: "热键 键盘 shortcut keyboard"
    case .permissions: "安全 只读 按需确认 完全访问 提权 sudo 受保护路径 access readonly"
    case .externalTools: "外部工具 mcp 工具 停用 tools"
    case .scope: "主机 服务器 覆盖 server scope override"
    case .git: "ssh repository 仓库 令牌 token"
    case .recovery: "文件变更 备份 导出 导入 旧版 历史 backup export import legacy"
    case .memories: "长期记忆 添加 编辑 memory"
    case .memoryOptions: "自动纠错 长期记忆 recovery"
    case .mcpMarket: "运行环境 技能 registry skills uvx npx docker"
    case .mcpConnections: "stdio http 工具 tool"
    case .about: "版本 更新 数据目录 检查 update version data"
    }
  }

  func matches(_ query: String) -> Bool {
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty { return true }
    let words = trimmed.split(whereSeparator: \.isWhitespace).map(String.init)
    return words.allSatisfy { word in
      rawValue.localizedCaseInsensitiveContains(word)
        || aliases.localizedCaseInsensitiveContains(word)
    }
  }
}

struct SettingsModalView: View {
  @Bindable var store: Workspace
  var updates: Updates? = nil
  var inScene = false
  @Environment(\.dismiss) private var dismiss
  @AppStorage("appearance") private var appearance = "system"
  @State private var query = ""
  @State private var addMemory = false
  @State private var searchFocused = false

  private var visibleGroups: [(SettingsSectionGroup, [SettingsCategory])] {
    SettingsSectionGroup.allCases.compactMap { group in
      let items = group.categories.filter { $0.matches(query) }
      return items.isEmpty ? nil : (group, items)
    }
  }

  var body: some View {
    HStack(spacing: 0) {
      navigationSidebar
      Divider()
      detailPane
    }
    .frame(width: inScene ? 860 : 880, height: inScene ? 580 : 600)
    .preferredColorScheme(
      appearance == "system" ? nil : (appearance == "dark" ? .dark : .light)
    )
    .background(Color(nsColor: .windowBackgroundColor))
    .onChange(of: query) { _, value in
      guard !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
      if !store.settingsTab.matches(value), let first = visibleGroups.first?.1.first {
        store.settingsTab = first
      }
    }
  }

  private var navigationSidebar: some View {
    VStack(alignment: .leading, spacing: 10) {
      WorkSearchField(
        "搜索设置", text: $query, focus: $searchFocused,
        cancel: {
          if query.isEmpty { close() } else { query = "" }
        }
      )
      .padding(.horizontal, 12)
      .padding(.top, 14)
      List(selection: Binding<SettingsCategory?>(
        get: { store.settingsTab },
        set: { if let next = $0 { store.settingsTab = next } }
      )) {
        ForEach(visibleGroups, id: \.0.id) { group, items in
          Section(group.rawValue) {
            ForEach(items) { item in
              Label(item.rawValue, systemImage: item.symbol)
                .tag(item)
            }
          }
        }
      }
      .listStyle(.sidebar)
      .scrollContentBackground(.hidden)
      .overlay {
        if visibleGroups.isEmpty {
          ContentUnavailableView.search(text: query)
        }
      }
    }
    .frame(width: 212)
    .background(.ultraThinMaterial)
  }

  private var detailPane: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 12) {
        Label(store.settingsTab.rawValue, systemImage: store.settingsTab.symbol)
          .font(.title3.weight(.semibold))
        Spacer()
        if store.settingsTab == .memories {
          Button("添加记忆", systemImage: "plus") { addMemory = true }
        }
        if !inScene {
          Button("关闭", systemImage: "xmark") { close() }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .keyboardShortcut(.cancelAction)
            .help("关闭设置  Esc")
        }
      }
      .padding(.horizontal, 22)
      .frame(height: 52)
      Divider()
      Group {
        if !store.ready && !inScene {
          ContentUnavailableView("请先解锁主窗口", systemImage: "lock")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
          content
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
    .background(Color(nsColor: .windowBackgroundColor))
  }

  @ViewBuilder private var content: some View {
    switch store.settingsTab {
    case .appearance:
      AppearanceSettingsPane(store: store)
    case .models:
      ProviderLibrary(store: store)
    case .conversation:
      ConversationSettingsPane()
    case .execution:
      ExecutionSettingsPane()
    case .notifications:
      NotificationSettingsPane()
    case .shortcuts:
      ShortcutsReferencePane()
    case .permissions:
      Permissions(store: store, section: 0)
    case .externalTools:
      Permissions(store: store, section: 1) {
        store.settingsTab = .mcpConnections
      }
    case .scope:
      Permissions(store: store, section: 3)
    case .git:
      GitSettings(store: store)
    case .recovery:
      RecoverySettingsPane(store: store, onClose: close)
    case .memories:
      Memories(store: store, adding: $addMemory, sectionOverride: 0)
    case .memoryOptions:
      Memories(store: store, adding: $addMemory, sectionOverride: 1)
    case .mcpMarket, .mcpConnections:
      Connections(store: store, sectionOverride: store.settingsTab == .mcpMarket ? 0 : 1) {
        store.settingsTab = store.settingsTab == .mcpMarket ? .mcpConnections : .mcpMarket
      }
    case .about:
      AboutSettingsPane(store: store, updates: updates)
    }
  }

  private func close() {
    if inScene {
      dismiss()
    } else {
      store.settingsOpen = false
    }
  }
}

private struct AppearanceSettingsPane: View {
  @Bindable var store: Workspace
  @AppStorage("appearance") private var appearance = "system"
  @AppStorage("replyLanguage") private var language = "auto"
  @AppStorage("replyFontSize") private var fontSize = 14
  @AppStorage("work.openPane") private var openPane = false
  @AppStorage("touchID") private var biometric = false
  @State private var issue = ""

  var body: some View {
    Form {
      Section("外观主题") {
        HStack(spacing: 12) {
          ThemePreviewCard(
            title: "跟随系统", mode: "system", selected: appearance == "system",
            previewDark: false, splitSystem: true
          ) { appearance = "system" }
          ThemePreviewCard(
            title: "浅色", mode: "light", selected: appearance == "light", previewDark: false
          ) { appearance = "light" }
          ThemePreviewCard(
            title: "深色", mode: "dark", selected: appearance == "dark", previewDark: true
          ) { appearance = "dark" }
        }
        .padding(.vertical, 4)
      }
      Section("语言与排版") {
        Picker("回复语言", selection: $language) {
          Text("跟随界面").tag("auto")
          Text("中文").tag("zh")
          Text("English").tag("en")
        }
        Stepper("对话正文字号 · \(fontSize) pt", value: $fontSize, in: 12...22)
      }
      Section("窗口与安全") {
        Toggle(
          "窗口置顶",
          isOn: Binding(
            get: { store.windowPinned },
            set: { store.windowPinned = $0 }))
        Toggle("新任务默认打开右栏", isOn: $openPane)
        Toggle(
          "启动时要求 Touch ID",
          isOn: Binding(
            get: { biometric },
            set: { wanted in
              Task {
                do {
                  if try await LAContext().evaluatePolicy(
                    .deviceOwnerAuthenticationWithBiometrics, localizedReason: "修改 BLS Work 解锁选项")
                  {
                    biometric = wanted
                    issue = ""
                  }
                } catch { issue = error.localizedDescription }
              }
            }))
        if !issue.isEmpty { WorkIssue(issue) }
      }
    }
    .formStyle(.grouped)
    .onChange(of: appearance) { _, value in
      applyWorkAppearance(value)
    }
  }
}

private struct ThemePreviewCard: View {
  let title: String
  let mode: String
  let selected: Bool
  let previewDark: Bool
  var splitSystem = false
  let action: () -> Void
  @State private var hovering = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    Button(action: action) {
      VStack(alignment: .leading, spacing: 8) {
        Group {
          if splitSystem {
            HStack(spacing: 0) {
              previewHalf(dark: false)
              previewHalf(dark: true)
            }
          } else {
            previewHalf(dark: previewDark)
          }
        }
        .frame(height: 62)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(
          RoundedRectangle(cornerRadius: 8)
            .stroke(
              selected
                ? Color.accentColor
                : Color.primary.opacity(hovering ? 0.24 : 0.12),
              lineWidth: selected ? 2 : 1)
        )
        HStack {
          Text(title).font(.callout.weight(selected ? .semibold : .regular))
          Spacer()
          if selected {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.tint).imageScale(.small)
          }
        }
      }
      .padding(8)
      .background(
        RoundedRectangle(cornerRadius: 10)
          .fill(
            selected
              ? Color.accentColor.opacity(0.09)
              : Color.primary.opacity(hovering ? 0.065 : 0.03))
      )
      .contentShape(Rectangle())
      .scaleEffect(!reduceMotion && !selected && hovering ? 1.01 : 1.0)
      .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovering)
    }
    .buttonStyle(.plain)
    .onHover { hovering = $0 }
    .frame(maxWidth: .infinity)
  }

  private func previewHalf(dark: Bool) -> some View {
    let canvas: Color = dark ? Color(red: 0.10, green: 0.11, blue: 0.14) : .white
    let rail: Color =
      dark ? Color(red: 0.14, green: 0.15, blue: 0.19) : Color(red: 0.96, green: 0.96, blue: 0.96)
    let ink: Color = dark ? .white : .black
    return HStack(spacing: 0) {
      VStack(alignment: .leading, spacing: 4) {
        RoundedRectangle(cornerRadius: 2).fill(ink.opacity(0.45)).frame(width: 14, height: 4)
        RoundedRectangle(cornerRadius: 2).fill(ink.opacity(0.18)).frame(width: 18, height: 3)
        RoundedRectangle(cornerRadius: 2).fill(ink.opacity(0.18)).frame(width: 12, height: 3)
        Spacer()
      }
      .padding(5)
      .frame(width: 28, alignment: .leading)
      .frame(maxHeight: .infinity)
      .background(rail)
      VStack(alignment: .trailing, spacing: 5) {
        RoundedRectangle(cornerRadius: 4).fill(Color.accentColor.opacity(0.28)).frame(
          width: 26, height: 7)
        RoundedRectangle(cornerRadius: 3).fill(ink.opacity(0.14)).frame(
          maxWidth: .infinity, minHeight: 5, maxHeight: 5)
        RoundedRectangle(cornerRadius: 3).fill(ink.opacity(0.10)).frame(width: 30, height: 5)
        Spacer()
      }
      .padding(6)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(canvas)
    }
  }
}

private struct ConversationSettingsPane: View {
  @AppStorage("work.sendWithCommand") private var commandSend = false
  @AppStorage("sendQueue") private var queue = true
  @AppStorage("followLatest") private var follow = true
  @AppStorage("collapsePlans") private var collapse = true
  @AppStorage("showInternal") private var detailed = false

  var body: some View {
    Form {
      Section("消息发送") {
        Picker("发送快捷键", selection: $commandSend) {
          Text("Enter 发送，⇧ Enter 换行").tag(false)
          Text("⌘ Enter 发送，Enter 换行").tag(true)
        }
        Picker("任务运行中发送新消息", selection: $queue) {
          Text("加入队列，完成后按顺序发送").tag(true)
          Text("尝试直接补充给当前任务").tag(false)
        }
      }
      Section("阅读与展开") {
        Toggle("流式回复时自动跟随到底部", isOn: $follow)
          .help("向上阅读时自动暂停跟随，点击「回到最新」恢复")
        Toggle("默认收起执行计划", isOn: $collapse)
        Toggle("显示内部纠错步骤", isOn: $detailed)
      }
    }
    .formStyle(.grouped)
  }
}

private struct ExecutionSettingsPane: View {
  @AppStorage("work.maxRounds") private var rounds = 0
  @AppStorage("approvalTimeout") private var approvalTimeout = 300
  @AppStorage("commandTimeout") private var commandTimeout = 600

  var body: some View {
    Form {
      Section("超时与保障") {
        Picker("最大执行轮数", selection: $rounds) {
          ForEach(WorkPreferenceEdit.limits, id: \.self) { n in
            Text(n == 0 ? "不限轮数" : "\(n) 轮").tag(n)
          }
        }
        Picker("操作审批等待上限", selection: $approvalTimeout) {
          Text("1 分钟").tag(60)
          Text("5 分钟").tag(300)
          Text("15 分钟").tag(900)
          Text("30 分钟").tag(1800)
          Text("不超时").tag(0)
        }
        Stepper(
          "单条命令超时 · \(commandTimeout / 60) 分钟", value: $commandTimeout, in: 60...3600, step: 60)
      }
    }
    .formStyle(.grouped)
  }
}

private struct NotificationSettingsPane: View {
  @AppStorage("work.notifyOff") private var muted = false
  @AppStorage("work.notifyOff.approval") private var approval = false
  @AppStorage("work.notifyOff.success") private var success = false
  @AppStorage("work.notifyOff.failed") private var failed = false
  @AppStorage("work.mute") private var silent = false

  var body: some View {
    Form {
      Section("系统通知") {
        Toggle("启用通知", isOn: $muted.inverse)
        Toggle("等待审批时提醒", isOn: $approval.inverse).disabled(muted)
        Toggle("任务完成时提醒", isOn: $success.inverse).disabled(muted)
        Toggle("任务失败时提醒", isOn: $failed.inverse).disabled(muted)
        Toggle("播放通知声音", isOn: $silent.inverse).disabled(muted)
      }
    }
    .formStyle(.grouped)
  }
}

private struct ShortcutsReferencePane: View {
  private let groups: [(String, [(String, String)])] = [
    (
      "常用",
      [
        ("新聊天", "⌘ N"),
        ("全局搜索", "⌘ K"),
        ("打开设置", "⌘ ,"),
        ("切换会话栏", "⌃ ⌘ S"),
        ("切换右栏", "⌥ ⌘ I"),
      ]
    ),
    (
      "对话与审批",
      [
        ("当前对话历史与产物", "⌘ F"),
        ("粘贴长文本为引用卡片", "⌘ V"),
        ("快选交互卡片选项", "1 – 9"),
        ("提交卡片决定", "⌘ ↩"),
        ("停止当前任务", "Esc"),
      ]
    ),
  ]

  var body: some View {
    Form {
      ForEach(groups, id: \.0) { title, rows in
        Section(title) {
          ForEach(rows, id: \.0) { label, shortcut in
            HStack {
              Text(label)
              Spacer()
              Text(shortcut)
                .font(.caption.monospaced())
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(
                  RoundedRectangle(cornerRadius: 5)
                    .fill(Color.primary.opacity(0.06))
                )
                .overlay(
                  RoundedRectangle(cornerRadius: 5)
                    .stroke(Color.primary.opacity(0.10), lineWidth: 1)
                )
            }
          }
        }
      }
    }
    .formStyle(.grouped)
  }
}

private struct RecoverySettingsPane: View {
  @Bindable var store: Workspace
  let onClose: () -> Void

  var body: some View {
    VStack(spacing: 0) {
      Permissions(store: store, section: 2)
      Divider()
      HStack {
        VStack(alignment: .leading, spacing: 3) {
          Text("迁移旧版 Work 对话").font(.headline)
          Text("从本机旧版数据库中只读复制历史消息、草稿与可用记录。").font(.caption).foregroundStyle(.secondary)
        }
        Spacer()
        Button("导入旧版对话…", systemImage: "square.and.arrow.down") {
          onClose()
          store.importingHistory = true
        }
      }
      .padding(18)
      .background(Color(nsColor: .controlBackgroundColor).opacity(0.5))
    }
  }
}

private struct AboutSettingsPane: View {
  let store: Workspace
  let updates: Updates?

  var version: String {
    Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.51"
  }

  var body: some View {
    let dir = URL.applicationSupportDirectory.appending(path: "ops-workbench")
    Form {
      Section("BLS Work") {
        LabeledContent("版本", value: version)
        LabeledContent("已接入模型", value: "\(store.providers.count) 个")
        LabeledContent("已保存服务器", value: "\(store.servers.count) 台")
        LabeledContent("数据目录", value: dir.path)
        HStack {
          Button("在 Finder 中显示数据目录") {
            NSWorkspace.shared.activateFileViewerSelecting([dir])
          }
          if let updates {
            Button("检查更新…") { updates.check() }.disabled(!updates.configured)
          }
        }
      }
    }
    .formStyle(.grouped)
  }
}
